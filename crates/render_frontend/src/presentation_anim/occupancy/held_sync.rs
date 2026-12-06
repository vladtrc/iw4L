use std::borrow::Cow;

use crate::presentation_anim::anim::fpv_prepared::FpvOwnerInputs;
use crate::presentation_anim::occupancy::fpv_present::{
    FpvHeldSettled, FpvPlacementRoot, FpvState, PendingFpvSpawn, PendingFpvSpawnRequest,
    SessionViewmodel,
};
use weapon_iw4::get_viewmodel_weapon_index;

pub fn sync_fpv_to_held_weapon(
    frame: &mut frame::FrameState,
    scene: &crate::scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let presented = &net.presented;
    let local = &net.local_present_client;
    let view = &frame.view_subject;
    let owners = FpvOwnerInputs::from_state(scene, assets);
    let prepared = &anim.prepared_fpv;
    let pending_fpv = &mut anim.pending_fpv_spawn;
    let session_vm = &mut anim.session_viewmodel;
    let settled = &mut anim.fpv_held_settled;
    let held_life = &mut anim.fpv_held_life;
    let status = &mut anim.fpv_status_gap;
    let fpv_root = &mut anim.fpv_placement_root;

    let clear_fpv = |pending: &mut PendingFpvSpawn,
                     session: &mut SessionViewmodel,
                     settled: &mut FpvHeldSettled,
                     root: &mut FpvPlacementRoot| {
        root.pose = None;
        pending.0 = None;
        session.0 = None;
        settled.weapon = None;
    };

    let mut ended_local = false;
    for ev in frame
        .life_ended
        .read(&mut anim.held_sync_life_ended_cursor)
    {
        if ev.client == local.0.0 {
            ended_local = true;
        }
    }
    let mut started_local = false;
    for ev in frame
        .life_started
        .read(&mut anim.held_sync_life_started_cursor)
    {
        if ev.client == local.0.0 {
            started_local = true;
            held_life.0 = Some(ev.life);
        }
    }
    if ended_local && !started_local {
        if session_vm.0.is_some() || pending_fpv.0.is_some() || settled.weapon.is_some() {
            clear_fpv(pending_fpv, session_vm, settled, fpv_root);
            status.get_mut().0 = Some(FpvState::ClearedNotAlive);
        }
        held_life.0 = None;
    }

    if presented
        .snapshot()
        .is_some_and(|s| s.meta.phase == sim::MatchPhase::Intermission)
        && !view.in_killcam()
    {
        if session_vm.0.is_some() || pending_fpv.0.is_some() || settled.weapon.is_some() {
            clear_fpv(pending_fpv, session_vm, settled, fpv_root);
            status.get_mut().0 = Some(FpvState::ClearedNotAlive);
        }
        return;
    }

    let Some(ps) = presented.viewweapon_player(local.0) else {
        if session_vm.0.is_some() || pending_fpv.0.is_some() || settled.weapon.is_some() {
            clear_fpv(pending_fpv, session_vm, settled, fpv_root);
            status.get_mut().0 = Some(FpvState::ClearedNotAlive);
        }
        held_life.0 = None;
        return;
    };
    if started_local
        && (session_vm.0.is_some() || pending_fpv.0.is_some() || settled.weapon.is_some())
    {
        clear_fpv(pending_fpv, session_vm, settled, fpv_root);
    }
    let selected_viewmodel = presented
        .snapshot()
        .and_then(|snap| snap.meta.for_client(local.0))
        .and_then(|meta| meta.viewmodel.clone());
    if settled.viewmodel != selected_viewmodel {
        clear_fpv(pending_fpv, session_vm, settled, fpv_root);
        settled.viewmodel = selected_viewmodel;
    }
    let held = prepared
        .table()
        .map_or(get_viewmodel_weapon_index(ps), |t| {
            crate::presentation_anim::occupancy::fpv_present::fpv_viewmodel_weapon(ps, t)
        });

    if let Some(table) = prepared.table() {
        let donor = table.scope_donor(held);
        if settled.visual_donor != Some(donor)
            || session_vm
                .0
                .as_ref()
                .is_some_and(|session| !std::sync::Arc::ptr_eq(&session.table, table))
        {
            clear_fpv(pending_fpv, session_vm, settled, fpv_root);
            settled.visual_donor = Some(donor);
        }
    }

    if held == 0 {
        if session_vm.0.is_some() || pending_fpv.0.is_some() || settled.weapon != Some(0) {
            clear_fpv(pending_fpv, session_vm, settled, fpv_root);
            settled.weapon = Some(0);
            let state = FpvState::ClearedNoWeapon;
            frame.launch_report.get_mut().sim_gap = state.label().to_owned();
            status.get_mut().0 = Some(state);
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
            status.get_mut().0 = Some(waiting);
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
            fpv_root.pose = None;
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
            fpv_root.pose = None;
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
    frame.launch_report.get_mut().sim_gap = state.label().to_owned();
    status.get_mut().0 = Some(state);
}

pub fn sync_fpv_status_to_probe(
    frame: &mut frame::FrameState,
    anim: &mut crate::presentation_anim::RenderAnimState,
) {
    let rev = anim.fpv_status_gap.rev();
    if rev == anim.fpv_status_last_rev {
        return;
    }
    anim.fpv_status_last_rev = rev;
    let Some(state) = anim.fpv_status_gap.0.as_ref() else {
        return;
    };
    frame.launch_report.get_mut().sim_gap = state.label().to_owned();
}
