use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use frame::ScopeApp;
use frame::{LaunchReport, LifeEnded, LifeFrontPublished, LifeStarted, ViewSubject};
use net::{ClientSet, LocalPresentClient, PresentedSnapshot};
use std::borrow::Cow;

use crate::anim::fpv_prepared::{FpvOwnerInputs, PreparedFpv};
use crate::occupancy::fpv_present::{
    FpvHeldLife, FpvHeldSettled, FpvPlacementRoot, FpvState, FpvStatusGap, PendingFpvSpawn,
    PendingFpvSpawnRequest, SessionViewmodel,
};
use weapon_iw4::get_viewmodel_weapon_index;

#[expect(
    clippy::too_many_arguments,
    reason = "Bevy system parameters keep scheduler resource access explicit."
)]
pub fn sync_fpv_to_held_weapon(
    mut commands: Commands,
    presented: Res<PresentedSnapshot>,
    local: Res<LocalPresentClient>,
    view: Res<ViewSubject>,
    prepared: Res<PreparedFpv>,
    owners: FpvOwnerInputs,
    mut pending_fpv: ResMut<PendingFpvSpawn>,
    mut session_vm: ResMut<SessionViewmodel>,
    mut settled: ResMut<FpvHeldSettled>,
    mut held_life: ResMut<FpvHeldLife>,
    mut status: ResMut<FpvStatusGap>,
    mut report: Option<ResMut<LaunchReport>>,
    existing_fpv: Query<Entity, With<FpvPlacementRoot>>,
    mut started: MessageReader<LifeStarted>,
    mut ended: MessageReader<LifeEnded>,
) {
    let clear_fpv = |commands: &mut Commands,
                     pending: &mut PendingFpvSpawn,
                     session: &mut SessionViewmodel,
                     settled: &mut FpvHeldSettled,
                     existing: &Query<Entity, With<FpvPlacementRoot>>| {
        for entity in existing {
            commands.entity(entity).try_despawn();
        }
        pending.0 = None;
        session.0 = None;
        settled.weapon = None;
    };

    let mut ended_local = false;
    for ev in ended.read() {
        if ev.client == local.0.0 {
            ended_local = true;
        }
    }
    let mut started_local = false;
    for ev in started.read() {
        if ev.client == local.0.0 {
            started_local = true;
            held_life.0 = Some(ev.life);
        }
    }
    if ended_local && !started_local {
        if session_vm.0.is_some() || pending_fpv.0.is_some() || settled.weapon.is_some() {
            clear_fpv(
                &mut commands,
                &mut pending_fpv,
                &mut session_vm,
                &mut settled,
                &existing_fpv,
            );
            status.0 = Some(FpvState::ClearedNotAlive);
        }
        held_life.0 = None;
    }

    if presented
        .snapshot()
        .is_some_and(|s| s.meta.phase == sim::MatchPhase::Intermission)
        && !view.in_killcam()
    {
        if session_vm.0.is_some() || pending_fpv.0.is_some() || settled.weapon.is_some() {
            clear_fpv(
                &mut commands,
                &mut pending_fpv,
                &mut session_vm,
                &mut settled,
                &existing_fpv,
            );
            status.0 = Some(FpvState::ClearedNotAlive);
        }
        return;
    }

    let Some(ps) = presented.viewweapon_player(local.0) else {
        if session_vm.0.is_some() || pending_fpv.0.is_some() || settled.weapon.is_some() {
            clear_fpv(
                &mut commands,
                &mut pending_fpv,
                &mut session_vm,
                &mut settled,
                &existing_fpv,
            );
            status.0 = Some(FpvState::ClearedNotAlive);
        }
        held_life.0 = None;
        return;
    };
    if started_local
        && (session_vm.0.is_some() || pending_fpv.0.is_some() || settled.weapon.is_some())
    {
        clear_fpv(
            &mut commands,
            &mut pending_fpv,
            &mut session_vm,
            &mut settled,
            &existing_fpv,
        );
    }
    let selected_viewmodel = presented
        .snapshot()
        .and_then(|snap| snap.meta.for_client(local.0))
        .and_then(|meta| meta.viewmodel.clone());
    if settled.viewmodel != selected_viewmodel {
        clear_fpv(
            &mut commands,
            &mut pending_fpv,
            &mut session_vm,
            &mut settled,
            &existing_fpv,
        );
        settled.viewmodel = selected_viewmodel;
    }
    let held = prepared
        .table()
        .map_or(get_viewmodel_weapon_index(ps), |t| {
            crate::occupancy::fpv_present::fpv_viewmodel_weapon(ps, t)
        });

    if let Some(table) = prepared.table() {
        let donor = table.scope_donor(held);
        if settled.visual_donor != Some(donor)
            || session_vm
                .0
                .as_ref()
                .is_some_and(|session| !std::sync::Arc::ptr_eq(&session.table, table))
        {
            clear_fpv(
                &mut commands,
                &mut pending_fpv,
                &mut session_vm,
                &mut settled,
                &existing_fpv,
            );
            settled.visual_donor = Some(donor);
        }
    }

    if held == 0 {
        if session_vm.0.is_some() || pending_fpv.0.is_some() || settled.weapon != Some(0) {
            clear_fpv(
                &mut commands,
                &mut pending_fpv,
                &mut session_vm,
                &mut settled,
                &existing_fpv,
            );
            settled.weapon = Some(0);
            let state = FpvState::ClearedNoWeapon;
            if let Some(report) = report.as_deref_mut() {
                report.sim_gap = state.label().to_owned();
            }
            status.0 = Some(state);
        }
        return;
    }

    if pending_fpv
        .0
        .as_ref()
        .is_some_and(|req| req.weapon_id == held && req.parent_weapon == ps.weapon_primary)
    {
        return;
    }
    if session_vm.0.as_ref().is_some_and(|session| {
        session.weapon_id == held && session.parent_weapon == ps.weapon_primary
    }) {
        settled.weapon = Some(held);
        return;
    }

    if settled.weapon == Some(held) && session_vm.0.is_none() && pending_fpv.0.is_none() {
        return;
    }

    let Some(table) = prepared.table() else {
        let waiting = FpvState::Blocked(Cow::Borrowed("FPV catalog missing"));
        if status.0.as_ref() != Some(&waiting) {
            status.0 = Some(waiting);
        }
        return;
    };
    let Some((weapon_handle, parent_handle)) = owners.handles(held, ps.weapon_primary) else {
        return;
    };
    if owners.bind(table).is_none() {
        return;
    }
    let state = match table.gun_index(held) {
        Some(gun_index) => {
            for entity in &existing_fpv {
                commands.entity(entity).try_despawn();
            }
            session_vm.0 = None;
            pending_fpv.0 = Some(PendingFpvSpawnRequest {
                weapon_handle,
                parent_handle,
                gun_index,
                catalog_id: table.catalog_id(),
                weapon_id: held,
                parent_weapon: ps.weapon_primary,
            });
            settled.weapon = None;
            FpvState::Queued
        }
        None => {
            for entity in &existing_fpv {
                commands.entity(entity).try_despawn();
            }
            session_vm.0 = None;
            pending_fpv.0 = None;
            settled.weapon = Some(held);
            FpvState::Blocked(Cow::<'static, str>::Owned(format!(
                "gunXModel[0] unresolved for weapon {weapon_id}",
                weapon_id = held
            )))
        }
    };

    if let Some(cause) = state.cause() {
        diag::warn_once!(World, "{}", cause.clone());
    }
    diag::info!(Fpv, "fpv held sync: weapon={held} — {state}");
    if let Some(report) = report.as_deref_mut() {
        report.sim_gap = state.label().to_owned();
    }
    status.0 = Some(state);
}

pub fn sync_fpv_status_to_probe(
    status: Res<FpvStatusGap>,
    mut report: Option<ResMut<LaunchReport>>,
) {
    if !status.is_changed() {
        return;
    }
    let Some(state) = status.0.as_ref() else {
        return;
    };
    if let Some(report) = report.as_deref_mut() {
        report.sim_gap = state.label().to_owned();
    }
}

pub(crate) fn register_held_sync_systems(app: &mut App) {
    app.scoped_message::<LifeStarted>(frame::MatchScope::Live)
        .scoped_message::<LifeEnded>(frame::MatchScope::Live)
        .add_systems(
            Update,
            (sync_fpv_to_held_weapon
                .in_set(frame::InMatch)
                .in_set(LifeFrontPublished))
            .in_set(frame::InMatch),
        )
        .add_systems(
            Update,
            (sync_fpv_status_to_probe
                .in_set(frame::InMatch)
                .in_set(ClientSet::Diag))
            .in_set(frame::InMatch),
        );
}
