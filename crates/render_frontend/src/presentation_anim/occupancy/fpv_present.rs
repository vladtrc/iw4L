use frame::pose::LocalPose;
use std::borrow::Cow;
use std::sync::Arc;

use anim_iw4::{DOBJ_RADIUS_PARENT_ROOT, compute_bounds_radius};
use glam::prelude::*;
use math_iw4::vec3_length;
use net::ViewweaponAim;
use crate::scene::{SCENE_VIEWMODEL_ENTNUM, SCENE_VIEWMODEL_FX_FLAGS, SCENE_VIEWMODEL_LEFT_ENTNUM};

use crate::presentation_anim::anim::fpv::{
    AuthorityFpvCues, EquippedFpv, FpvAuthoritySample, is_predicted_fire_weap_anim,
    local_shot_identity,
};
use crate::presentation_anim::anim::fpv_host::{FpvPoseGenerator, FpvPoseKind};
use crate::presentation_anim::anim::fpv_prepared::{FpvOwnerInputs, FpvWeaponSlot, FpvWeaponTable, FpvWeaponView};
use crate::presentation_anim::anim::fpv_rig::{BorrowedAnimation, PreparedFpvRig};
use crate::presentation_anim::anim::scene_submission::AnimDObjSceneSubmission;
use crate::presentation_anim::anim::viewmodel_controller::ViewmodelController;
use crate::presentation_anim::occupancy::third_person::presented_is_third_person;
use crate::presentation_anim::occupancy::view_kick::{
    apply_cg_gun_offset_view, apply_viewweapon_land_view, iw_view_placement_to_bevy_camera_local,
    reset_view_kick_on_life_started, sync_camera_from_presented, tick_session_view_kick,
};
use crate::presentation_anim::{fpv_dobj_skel_radii, viewmodel_lighting_origin};
use hud_iw4::{
    WeaponAdsOverlayFacts, calc_crosshair_position, get_weap_reticle_zoom, tan_half_fov,
    viewweapon_drawgun, viewweapon_drawgun_skip,
};
use math_iw4::angle_vectors;
use playerstate_iw4::PlayerState;
use render_material::RuntimeMaterialCatalog;
use crate::scene::scene_quat_from_viewmodel_axes;
use weapon_iw4::{
    GunRecoilResponse, PLACEMENT_ASSEMBLE_STEP_COUNT, StanceTransitionFadeGlobals, WeaponBobInputs,
    WeaponBobWaveformInputs, WeaponMovementKinematics, WeaponPlacementAssembleStep,
    WeaponPlacementPsInputs, WeaponPlacementState, WeaponStanceStaticOfsInputs,
    calculate_weapon_movement_bob_waveform, clip_table_key, dual_wield_view_model_origin_add,
    get_clip_for_hand, get_viewmodel_weapon_index, viewmodel_rocket_should_be_attached,
    viewweapon_iron_ads_saves_composed_axis, viewweapon_save_gun_pitch_yaw,
    viewweapon_view_to_world_delta, weapon_placement_assemble,
};

#[derive(Default)]
pub struct FpvPlacementRoot {
    pub pose: Option<LocalPose>,
}

pub use crate::presentation_anim::anim::fpv_host::{
    FpvBoltTargets, FpvHeldLife, FpvHeldSettled, FpvPoseProduct, FpvPresentCursor,
    PendingFpvNotetracks, PendingFpvSpawn, PendingFpvSpawnRequest,
};

#[derive(Default)]
pub struct SessionViewmodel(pub Option<SessionFpvMeshesHandles>);

impl SessionViewmodel {
    pub fn play_animation(
        &mut self,
        slot: usize,
        clip: Arc<asset_anim::AnimClip>,
    ) -> Result<(), &'static str> {
        let session = self.0.as_mut().ok_or("no held viewmodel")?;
        let rig = session
            .active_rig
            .as_ref()
            .ok_or("held viewmodel is not ready")?;
        BorrowedAnimation::start(&mut session.borrowed_animation, rig, slot, clip)
    }
}

pub struct SessionFpvMeshesHandles {
    pub weapon_id: u32,
    pub parent_weapon: u32,
    pub catalog_id: u64,
    pub axis: bool,
    pub script_viewmodel: Option<String>,
    pub view: Arc<FpvWeaponView>,
    pub(crate) table: Arc<FpvWeaponTable>,
    pub fpv: EquippedFpv,
    borrowed_animation: Option<BorrowedAnimation>,
    pub(crate) active_rig: Option<Arc<PreparedFpvRig>>,
    pub(crate) material_catalog: Arc<RuntimeMaterialCatalog>,
}

fn same_clips(a: &asset_game::WeaponAnimations, b: &asset_game::WeaponAnimations) -> bool {
    (0..asset_game::WEAPON_ANIM_SLOTS).all(|slot| match (a.clip_at(slot), b.clip_at(slot)) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    })
}

fn same_compositions(a: &asset_game::FpvSideAssemblies, b: &asset_game::FpvSideAssemblies) -> bool {
    Arc::ptr_eq(&a.bare, &b.bare)
        && match (&a.melee, &b.melee) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
        && match (&a.rocket, &b.rocket) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
        && match (&a.jammed, &b.jammed) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
}

fn same_material_catalog(
    owned: &Arc<RuntimeMaterialCatalog>,
    current: Option<&crate::scene::TessMaterials>,
) -> bool {
    current.is_some_and(|current| Arc::ptr_eq(owned, current.catalog()))
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct FpvStatusGap(pub Option<FpvState>);

#[derive(Clone, Debug, PartialEq)]
pub enum FpvState {
    ClearedNotAlive,

    ClearedNoWeapon,

    Queued,

    Drawn { idle_sampled: bool },

    Blocked(Cow<'static, str>),
}

impl FpvState {
    pub fn label(&self) -> &str {
        match self {
            FpvState::ClearedNotAlive => "not Alive — FPV cleared",
            FpvState::ClearedNoWeapon => "held weapon 0 — FPV cleared",
            FpvState::Queued => "held weapon changed; FPV queued (linked gunXModel)",
            FpvState::Drawn { idle_sampled: true } => {
                "spawned after Equip; idle-sampled eye-posed hands+gun; retained FPV + ModelLightingCache"
            }
            FpvState::Drawn {
                idle_sampled: false,
            } => {
                "spawned after Equip; bind-pose eye-posed hands+gun; idle sample gap; retained FPV"
            }
            FpvState::Blocked(cause) => cause.as_ref(),
        }
    }

    pub fn cause(&self) -> Option<&Cow<'static, str>> {
        match self {
            FpvState::Blocked(cause) => Some(cause),
            _ => None,
        }
    }
}

impl core::fmt::Display for FpvState {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            FpvState::Blocked(cause) => write!(f, "{cause}"),
            other => f.write_str(other.label()),
        }
    }
}

pub(crate) fn fpv_viewmodel_weapon(ps: &PlayerState, weapons: &FpvWeaponTable) -> u32 {
    let viewmodel = get_viewmodel_weapon_index(ps);
    let stabbing = matches!(
        weapon_iw4::WeaponState::from_i32(ps.weaponstate_primary),
        Ok(weapon_iw4::WeaponState::MeleeInit | weapon_iw4::WeaponState::MeleeFire)
    );
    if stabbing && viewmodel == ps.weapon {
        weapons.melee_weapon_of(viewmodel)
    } else {
        viewmodel
    }
}

fn fpv_rocket_should_attach(
    weapons: &FpvWeaponTable,
    weapon_id: u32,
    ps: Option<&PlayerState>,
) -> bool {
    let Some(ps) = ps else {
        return true;
    };
    let Some(facts) = weapons.facts_of(weapon_id) else {
        return false;
    };
    let viewmodel = fpv_viewmodel_weapon(ps, weapons);
    let clip_key = clip_table_key(facts.clip_index, viewmodel);
    let clip = get_clip_for_hand(&ps.ammoclip, clip_key, 0);
    viewmodel_rocket_should_be_attached(
        clip,
        ps.weaponstate_primary,
        ps.weapon_time,
        facts.reload_time_ms,
        facts.reload_show_rocket_time_ms,
    )
}

pub fn spawn_pending_fpv(
    scene: &crate::scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let owners = FpvOwnerInputs::from_state(scene, assets);
    let tess = &*scene.tess_materials;
    let presented = &net.presented;
    let local = &net.local_present_client;
    let cameras = &scene.active_camera;
    let prepared = &anim.prepared_fpv;
    let pending = &mut anim.pending_fpv_spawn;
    let session_vm = &mut anim.session_viewmodel;
    let cursor = &mut anim.fpv_present_cursor;
    let fpv_plan = &mut anim.fpv_draw_plan;
    let fpv_root = &mut anim.fpv_placement_root;
    let status = &mut anim.fpv_status_gap;
    let Some(request) = pending.0.take() else {
        return;
    };
    let Some(table) = prepared
        .table()
        .filter(|table| same_material_catalog(table.material_catalog(), Some(tess)))
    else {
        pending.0 = Some(request);
        return;
    };
    let Some(bound_table) = owners.bind(table) else {
        return;
    };
    if owners.handles(request.weapon_id, request.parent_weapon)
        != Some((request.weapon_handle, request.parent_handle))
    {
        return;
    }
    let instance_started = std::time::Instant::now();
    cursor.0.forget_weap_anim();
    fpv_root.pose = None;
    session_vm.0 = None;

    if table.catalog_id() != request.catalog_id
        || table.gun_index(request.weapon_id) != Some(request.gun_index)
    {
        let cause = Cow::<'static, str>::Owned(format!(
            "gunXModel[0] unresolved for weapon {weapon_id}",
            weapon_id = request.weapon_id
        ));
        diag::warn_once!(World, "{}", cause.clone());
        status.get_mut().0 = Some(FpvState::Blocked(cause));
        return;
    }
    let meta = presented
        .snapshot()
        .and_then(|snap| snap.meta.for_client(local.0));
    let ffa_team = meta.and_then(|m| m.ffa_team);
    let client_state_team = meta.map(|m| m.client_state_team).unwrap_or(0);
    let axis = asset_model::kit_assignment_is_axis(client_state_team, ffa_team);
    let view = match bound_table.slot(
        request.weapon_handle,
        request.parent_handle,
        axis,
        meta.and_then(|m| m.viewmodel.as_deref()),
    ) {
        Ok(FpvWeaponSlot::Ready(view)) => Arc::clone(view),
        Ok(FpvWeaponSlot::Refused(cause)) => {
            diag::warn_once!(World, "{}", cause.clone());
            status.get_mut().0 = Some(FpvState::Blocked(cause.clone()));
            return;
        }
        Ok(FpvWeaponSlot::Absent) | Err(_) => {
            let cause = Cow::<'static, str>::Owned(format!(
                "gunXModel[0] unresolved for weapon {weapon_id}",
                weapon_id = request.weapon_id
            ));
            diag::warn_once!(World, "{}", cause.clone());
            status.get_mut().0 = Some(FpvState::Blocked(cause));
            return;
        }
    };
    if cameras.get().is_none() {
        diag::info!(
            Fpv,
            "fpv: no FlyCamera to parent viewmodel under — re-queue"
        );
        pending.0 = Some(request);
        diag::warn_once!(World, "FPV waiting for camera");
        status.get_mut().0 = Some(FpvState::Blocked(Cow::Borrowed("FPV waiting for camera")));
        return;
    }

    fpv_root.pose = Some(LocalPose::IDENTITY);

    crate::presentation_anim::clear_fpv_draw_plan(fpv_plan, 0);
    let controller = ViewmodelController::new(view.right.clone());
    let left = view.left.clone().map(ViewmodelController::new);
    diag::info!(
        Fpv,
        "fpv: viewmodel controller `{}` — {} clips{}, fireTime={}ms raiseTime={}ms (action from weapAnim)",
        view.right.name,
        view.right.resolved_count(),
        view.left
            .as_ref()
            .map(|left| format!(" R, {} clips L (dual DObj)", left.resolved_count()))
            .unwrap_or_else(String::new),
        view.right.fire_time_ms,
        view.right.raise_time_ms,
    );
    let idle_kind = match view.idle_name.as_deref() {
        Some(name) => format!("idle `{name}` (szXAnims[IDLE])"),
        None => "no szXAnims[IDLE] — guess forbidden".to_owned(),
    };
    let idle_sampled = view.idle_name.is_some();
    diag::info!(
        Fpv,
        "fpv: equipped `{}` ({}; prepared before Ready) hands={:?} weapon_family={} — instance {:.2}ms",
        view.gun_name,
        idle_kind,
        view.hands,
        view.namespace.as_str(),
        instance_started.elapsed().as_secs_f64() * 1000.0,
    );
    session_vm.0 = Some(SessionFpvMeshesHandles {
        weapon_id: request.weapon_id,
        parent_weapon: request.parent_weapon,
        catalog_id: request.catalog_id,
        table: Arc::clone(table),
        axis,
        script_viewmodel: meta.and_then(|m| m.viewmodel.clone()),
        fpv: EquippedFpv::new(
            view.gun_name.clone(),
            view.gun_index,
            view.hands_index,
            view.namespace,
            view.hands.clone(),
            controller,
            left,
        ),
        view,
        active_rig: None,
        borrowed_animation: None,
        material_catalog: Arc::clone(table.material_catalog()),
    });

    status.get_mut().0 = Some(FpvState::Drawn { idle_sampled });
}

fn viewweapon_drawgun_admit(
    ps: &PlayerState,
    weapons: Option<&FpvWeaponTable>,
    b_position_to_ads: bool,
) -> Option<(bool, Option<&'static str>)> {
    let reg = weapons?;
    let viewmodel = fpv_viewmodel_weapon(ps, reg);
    let optical = reg.scope_donor(viewmodel);
    let facts = reg.facts_of(optical)?;

    let hud_iris = reg.overlay_is_hud_iris(optical);
    let weap = WeaponAdsOverlayFacts {
        ads_zoom_in_frac: facts.ads_zoom_in_frac,
        ads_zoom_out_frac: facts.ads_zoom_out_frac,
        overlay_material: u32::from(hud_iris),
        overlay_reticle: facts.overlay_reticle,
        ads_overlay_width: facts.ads_overlay_width,
        ads_overlay_height: facts.ads_overlay_height,
        ..WeaponAdsOverlayFacts::default()
    };
    let iris = get_weap_reticle_zoom(ps.f_weapon_pos_frac, b_position_to_ads, &weap);
    Some((
        viewweapon_drawgun(false, true, iris),
        viewweapon_drawgun_skip(false, true, iris),
    ))
}

fn viewweapon_drawgun_value(
    ps: &PlayerState,
    weapons: Option<&FpvWeaponTable>,
    b_position_to_ads: bool,
) -> Option<i32> {
    let (admit, _skip) = viewweapon_drawgun_admit(ps, weapons, b_position_to_ads)?;
    Some(i32::from(admit))
}

fn fpv_occupy_submission(
    lighting: [f32; 3],
    radius: Option<f32>,
    entnum: u32,
    model_n: u8,
) -> AnimDObjSceneSubmission {
    AnimDObjSceneSubmission {
        render_fx_flags: SCENE_VIEWMODEL_FX_FLAGS,
        has_tree: true,
        origin: lighting,
        lighting_origin: lighting,
        radius,
        entnum,
        quat: None,
        occupy_model_n: model_n,
        models: Vec::new(),
        hide_part_bits: [0; 6],
        store_skin: false,
    }
}

pub fn occupy_fpv_scene(
    frame: &frame::FrameState,
    scene: &crate::scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let presented = &net.presented;
    let local = &net.local_present_client;
    let view = &frame.view_subject;
    let settings = &frame.settings;
    let owners = FpvOwnerInputs::from_state(scene, assets);
    let tess = Some(&*scene.tess_materials);
    let prepared = &anim.prepared_fpv;
    let kick = Some(&anim.session_view_kick);
    let session_vm = Some(&anim.session_viewmodel);
    let submissions = &mut anim.scene_submissions;
    let fpv_meshes = owners.meshes();
    if presented.viewweapon_player(local.0).is_none()
        || presented_is_third_person(presented, local.0, view.in_killcam(), settings.third_person)
    {
        return;
    }
    let Some(ps) = presented.viewweapon_player(local.0) else {
        return;
    };
    if ps.viewlocked != 0 && ps.e_flags & playerstate_iw4::eflags::TURRET_ACTIVE_DUCK != 0 {
        return;
    }
    let admit = viewweapon_drawgun_admit(
        ps,
        prepared.table().map(|table| &**table),
        kick.map(|k| k.b_position_to_ads).unwrap_or(true),
    );
    if !admit.is_some_and(|(ok, _)| ok) {
        return;
    }
    let Some(session) = session_vm.and_then(|s| s.0.as_ref()) else {
        return;
    };
    if !same_material_catalog(&session.material_catalog, tess)
        || owners.bind(&session.table).is_none()
    {
        return;
    }
    let lighting = viewmodel_lighting_origin(
        ps.origin,
        ps.view_height_current,
        ps.viewangles[1],
        ps.leanf,
    );
    let radius = fpv_meshes.as_ref().and_then(|cat| {
        let (hands, gun) =
            fpv_dobj_skel_radii(&cat.0, session.fpv.hands_index, session.fpv.gun_index);
        match (hands, gun) {
            (Some(h), Some(g)) => Some(compute_bounds_radius(
                &[h, g],
                &[DOBJ_RADIUS_PARENT_ROOT, 0],
            )),
            (Some(r), None) | (None, Some(r)) => Some(r),
            (None, None) => None,
        }
    });
    let model_n: u8 = if session.fpv.gun_xmodel.is_empty() {
        1
    } else {
        2
    };
    submissions.push(fpv_occupy_submission(
        lighting,
        radius,
        SCENE_VIEWMODEL_ENTNUM,
        model_n,
    ));
    if ps.last_weapon_hand == 1 {
        submissions.push(fpv_occupy_submission(
            lighting,
            radius,
            SCENE_VIEWMODEL_LEFT_ENTNUM,
            model_n,
        ));
    }
}

pub fn tick_fpv_viewmodel(
    frame: &frame::FrameState,
    scene: &crate::scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let time = &frame.time;
    let presented = &net.presented;
    let local = &net.local_present_client;
    let view = &frame.view_subject;
    let settings = &frame.settings;
    let owners = FpvOwnerInputs::from_state(scene, assets);
    let tess = Some(&*scene.tess_materials);
    let cursor = &mut anim.fpv_present_cursor;
    let prepared = &anim.prepared_fpv;
    let session_vm = &mut anim.session_viewmodel;
    let settled = &mut anim.fpv_held_settled;
    let pending = &mut anim.pending_fpv_spawn;
    let product = &mut anim.fpv_pose_product;
    let pending_notes = &mut anim.pending_fpv_notetracks;
    let bolts = &mut anim.fpv_bolt_targets;
    let kick = Some(&anim.session_view_kick);
    let fpv_meshes = owners.meshes();
    let table = prepared.table().map(|table| &**table);
    pending_notes.batch = None;
    bolts.clear();
    *product = FpvPoseProduct::default();
    if let Some(ps) = presented.viewweapon_player(local.0)
        && !presented_is_third_person(presented, local.0, view.in_killcam(), settings.third_person)
    {
        product.drawgun =
            viewweapon_drawgun_value(ps, table, kick.map(|k| k.b_position_to_ads).unwrap_or(true));
    }
    let Some(session) = session_vm.0.as_mut() else {
        product.kind = FpvPoseKind::Hide;
        return;
    };
    if !same_material_catalog(&session.material_catalog, tess)
        || owners.bind(&session.table).is_none()
    {
        diag::warn!(
            Fpv,
            "fpv: material catalog changed; retiring stale rig and bindings"
        );
        session_vm.0 = None;
        settled.weapon = None;
        pending.0 = None;
        product.kind = FpvPoseKind::Hide;
        return;
    }
    if fpv_meshes
        .as_ref()
        .is_none_or(|fpv| fpv.0.identity() != session.catalog_id)
    {
        session_vm.0 = None;
        settled.weapon = None;
        pending.0 = None;
        product.kind = FpvPoseKind::Hide;
        return;
    }
    // Outside the killcam the hidden viewmodel keeps animating: its notetracks
    // are the player's reload and handling sounds.
    let hidden =
        presented_is_third_person(presented, local.0, view.in_killcam(), settings.third_person);
    if session.borrowed_animation.is_some()
        && (view.in_killcam() || presented.alive_player(local.0).is_none())
    {
        session.borrowed_animation = None;
    }
    if hidden && view.in_killcam() {
        product.kind = FpvPoseKind::Hide;
        return;
    }
    let Some(fpv) = fpv_meshes.as_ref() else {
        product.kind = FpvPoseKind::Refuse(std::borrow::Cow::Borrowed("FPV catalog missing"));
        return;
    };

    if let Some(ps) = presented.viewweapon_player(local.0) {
        let script_viewmodel = presented
            .snapshot()
            .and_then(|snap| snap.meta.for_client(local.0))
            .and_then(|meta| meta.viewmodel.as_deref());
        let weapon = table.map_or(get_viewmodel_weapon_index(ps), |t| {
            fpv_viewmodel_weapon(ps, t)
        });
        if weapon != 0
            && (weapon != session.weapon_id
                || ps.weapon_primary != session.parent_weapon
                || script_viewmodel != session.script_viewmodel.as_deref())
        {
            session.borrowed_animation = None;
            if let Some(table) = table {
                match table.gun_index(weapon) {
                    Some(gun_index) if gun_index == session.fpv.gun_index => {
                        let handles = owners.handles(weapon, ps.weapon_primary);
                        let next = owners.bind(table).and_then(|bound| {
                            handles.and_then(|(weapon, parent)| {
                                bound
                                    .slot(weapon, parent, session.axis, script_viewmodel)
                                    .ok()
                            })
                        });
                        let same = match next {
                            Some(FpvWeaponSlot::Ready(next)) => {
                                same_compositions(&next.assemblies, &session.view.assemblies)
                                    && same_clips(&next.right, &session.view.right)
                                    && match (&next.left, &session.view.left) {
                                        (None, None) => true,
                                        (Some(a), Some(b)) => same_clips(a, b),
                                        _ => false,
                                    }
                            }
                            _ => false,
                        };
                        if same {
                            if let Some(FpvWeaponSlot::Ready(next)) = next {
                                session.view = Arc::clone(next);
                            }
                            session.script_viewmodel = script_viewmodel.map(str::to_owned);
                            session.weapon_id = weapon;
                            session.parent_weapon = ps.weapon_primary;
                        } else {
                            let Some((weapon_handle, parent_handle)) = handles else {
                                product.kind = FpvPoseKind::Hide;
                                return;
                            };
                            pending.0 = Some(PendingFpvSpawnRequest {
                                weapon_handle,
                                parent_handle,
                                gun_index,
                                catalog_id: fpv.0.identity(),
                                weapon_id: weapon,
                                parent_weapon: ps.weapon_primary,
                            });
                            product.kind = FpvPoseKind::Hide;
                            return;
                        }
                    }
                    Some(gun_index) => {
                        let Some((weapon_handle, parent_handle)) =
                            owners.handles(weapon, ps.weapon_primary)
                        else {
                            product.kind = FpvPoseKind::Hide;
                            return;
                        };
                        pending.0 = Some(PendingFpvSpawnRequest {
                            weapon_handle,
                            parent_handle,
                            gun_index,
                            catalog_id: fpv.0.identity(),
                            weapon_id: weapon,
                            parent_weapon: ps.weapon_primary,
                        });
                        diag::info!(
                            Fpv,
                            "fpv: weapon id → {weapon}; re-queue FPV for new gunXModel"
                        );
                        product.kind = FpvPoseKind::Hide;
                        return;
                    }
                    None => {
                        product.kind = FpvPoseKind::Hide;
                        return;
                    }
                }
            } else {
                product.kind =
                    FpvPoseKind::Refuse(std::borrow::Cow::Borrowed("FPV catalog missing"));
                return;
            }
        }
    }

    let dt = time.delta_secs();
    let (sample, predicted_fire) = match presented.snapshot() {
        Some(snap) => {
            let ps = presented.player(local.0);
            let ws = ps.map(|p| p.weaponstate_primary).unwrap_or(0);
            let sprinting = ps
                .map(|p| (p.pm_flags & playerstate_iw4::pm_flags::SPRINTING) != 0)
                .unwrap_or(false);
            let ads_frac = ps.map(|p| p.f_weapon_pos_frac).unwrap_or(0.0);
            let weap_anim = ps.map(|p| p.weap_anim).unwrap_or(0);
            let clip_ammo = |hand| match (ps, table) {
                (Some(ps), Some(table)) => {
                    let viewmodel = fpv_viewmodel_weapon(ps, table);
                    table.facts_of(viewmodel).map(|facts| {
                        let key = clip_table_key(facts.clip_index, viewmodel);
                        get_clip_for_hand(&ps.ammoclip, key, hand)
                    })
                }
                _ => None,
            };
            let cues = presented.fpv_cues(local.0);
            let predicted_fire = if let Some(ps) = ps {
                let life = snap
                    .meta
                    .for_client(local.0)
                    .map(|m| m.life_sequence.0)
                    .unwrap_or(0);
                let id = local_shot_identity(life, 0, ps.weapon_shot_count, ps.weap_anim);
                let edged = cursor.0.local_shot.observe(id);
                let masked = ps.weap_anim as u32 & weapon_iw4::WEAP_ANIM_EVENT_MASK;
                edged && is_predicted_fire_weap_anim(masked)
            } else {
                false
            };
            (
                Some(FpvAuthoritySample {
                    tick: snap.tick.0,
                    weaponstate: ws,
                    cues: AuthorityFpvCues {
                        shot_accepted: false,
                        attack_released: cues.attack_released,
                        spawned: cues.spawned,
                    },
                    sprinting,
                    ads_frac,
                    weap_anim,
                    weap_anim_secondary: ps.map(|p| p.weap_anim_secondary).unwrap_or(0),
                    last_weapon_hand: ps
                        .map(|p| {
                            if table
                                .and_then(|t| t.facts_of(session.weapon_id))
                                .is_some_and(|f| f.dual_wield)
                            {
                                1
                            } else {
                                p.last_weapon_hand
                            }
                        })
                        .unwrap_or(0),
                    perks0: ps.map(|p| p.perks[0]).unwrap_or(0),
                    perks1: ps.map(|p| p.perks[1]).unwrap_or(0),
                    clip_ammo: clip_ammo(0),
                    left_clip_ammo: clip_ammo(1),
                }),
                predicted_fire,
            )
        }
        None => (None, false),
    };
    let rocket_visible = table.is_some_and(|table| {
        fpv_rocket_should_attach(table, session.weapon_id, presented.player(local.0))
    });
    let dual = presented.viewweapon_player(local.0).is_some_and(|ps| {
        ps.last_weapon_hand == 1
            || table
                .and_then(|t| t.facts_of(session.weapon_id))
                .is_some_and(|f| f.dual_wield)
    });
    let dual_offset = if dual {
        presented.viewweapon_player(local.0).and_then(|ps| {
            table?
                .facts_of(fpv_viewmodel_weapon(ps, table?))
                .map(|f| f.dual_wield_view_model_offset)
        })
    } else {
        None
    };
    let weapon_id = session.weapon_id;
    let held = if session.parent_weapon != 0
        && table
            .and_then(|table| table.facts_of(weapon_id))
            .is_some_and(|facts| facts.is_alternate())
    {
        session.parent_weapon
    } else {
        weapon_id
    };
    product.camo = presented.viewweapon_player(local.0).map_or(0, |ps| {
        weapon_iw4::weapon_model_for_held(&ps.weapons, &ps.weapon_data, held)
    });
    let SessionFpvMeshesHandles {
        fpv: equipped,
        active_rig,
        borrowed_animation,
        view: equipped_view,
        ..
    } = session;
    let (mut kind, notetracks) = FpvPoseGenerator {
        dt,
        equipped,
        rigs: &equipped_view.rigs,
        active: active_rig,
        cursor: &mut cursor.0,
        rocket: rocket_visible,
        melee: presented.viewweapon_player(local.0).is_some_and(|ps| {
            matches!(
                weapon_iw4::WeaponState::from_i32(ps.weaponstate_primary),
                Ok(weapon_iw4::WeaponState::MeleeInit | weapon_iw4::WeaponState::MeleeFire)
            )
        }),
        ads: presented
            .viewweapon_player(local.0)
            .is_some_and(|ps| ps.f_weapon_pos_frac >= 1.0),
        jammed: presented
            .player(local.0)
            .is_some_and(|ps| ps.other_flags & playerstate_iw4::other_flags::EMP_JAMMED != 0),
        sample,
        predicted_fire,
        dual,
        dual_offset,
    }
    .generate_with_animation(borrowed_animation);
    if weapon_id != 0
        && (!notetracks.records.is_empty() || notetracks.discarded != 0)
        && let Some(snapshot) = presented.snapshot()
        && let Some(meta) = snapshot.meta.for_client(local.0)
    {
        pending_notes.batch = Some(notetracks.into_audio_batch(
            local.0,
            meta.life_sequence,
            weapon_id,
            snapshot.view_tick(local.0),
        ));
    }
    if hidden {
        product.kind = FpvPoseKind::Hide;
        return;
    }
    if let FpvPoseKind::Posed(frame) = &mut kind {
        // Nothing downstream of the bones waits for a vertex.
        if let Some(bolt) = frame.secondary_bolt.take() {
            bolts.set_pose(1, bolt);
        }
        for (hand, pose) in frame.poses.iter_mut().enumerate() {
            if let Some(pose) = pose.as_mut() {
                bolts.set_pose(hand, core::mem::take(&mut pose.bolt));
            }
        }
    }
    product.kind = kind;
}

/// Write this frame's vertices into the buffer the rig published, and nothing
/// else: indices, surface ranges, materials and draws belong to the composition.
fn skin_fpv_geometry(
    scene: &mut crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let owners = FpvOwnerInputs::from_state(scene, assets);
    let tess = Some(&*scene.tess_materials);
    let product = &anim.fpv_pose_product;
    let session_vm = Some(&anim.session_viewmodel);
    let fpv_plan = &mut anim.fpv_draw_plan;
    let status = &mut anim.fpv_status_gap;
    let fpv_meshes = owners.meshes();
    fpv_plan.drawgun = product.drawgun;
    let handle = fpv_plan.lighting_handle;
    match &product.kind {
        FpvPoseKind::Hide => crate::presentation_anim::clear_fpv_draw_plan(fpv_plan, handle),
        FpvPoseKind::Refuse(refuse) => {
            let cause = refuse.clone();
            crate::presentation_anim::clear_fpv_draw_plan(fpv_plan, handle);
            diag::warn_once!(World, "{}", cause.clone());
            status.get_mut().0 = Some(FpvState::Blocked(cause));
        }
        FpvPoseKind::Posed(frame) => {
            let session = session_vm.and_then(|session| session.0.as_ref());
            if !session.is_some_and(|session| {
                same_material_catalog(&session.material_catalog, tess)
                    && owners.bind(&session.table).is_some()
            }) {
                crate::presentation_anim::clear_fpv_draw_plan(fpv_plan, handle);
                return;
            }
            let rig = session.and_then(|session| session.active_rig.as_ref());
            let (Some(rig), Some(catalog)) = (rig, fpv_meshes.as_ref()) else {
                crate::presentation_anim::clear_fpv_draw_plan(fpv_plan, handle);
                return;
            };
            if session.is_none_or(|session| session.catalog_id != catalog.0.identity()) {
                crate::presentation_anim::clear_fpv_draw_plan(fpv_plan, handle);
                return;
            }
            if fpv_plan.rig_generation != rig.generation() || fpv_plan.camo != product.camo {
                let camo = match session.map(|session| session.view.camo(product.camo)) {
                    Some(Ok(camo)) => camo,
                    Some(Err(reason)) => {
                        let cause = Cow::<'static, str>::Owned(format!(
                            "FPV dependency unresolved for weapon {weapon_id}: {role} `{name}`",
                            weapon_id = session.map_or(0, |session| session.weapon_id),
                            role = "camouflage",
                            name = reason.to_owned()
                        ));
                        crate::presentation_anim::clear_fpv_draw_plan(fpv_plan, handle);
                        diag::warn_once!(World, "{}", cause.clone());
                        status.get_mut().0 = Some(FpvState::Blocked(cause));
                        return;
                    }
                    None => {
                        crate::presentation_anim::clear_fpv_draw_plan(fpv_plan, handle);
                        return;
                    }
                };
                crate::presentation_anim::install_prepared_fpv_plan(
                    fpv_plan,
                    &rig.geometry,
                    camo.map(|swaps| &**swaps),
                    handle,
                );
                fpv_plan.rig_generation = rig.generation();
                fpv_plan.camo = product.camo;
            }
            let Some(jobs) = rig.gpu_skin_jobs(&frame.poses) else {
                let cause = Cow::<'static, str>::Owned(format!(
                    "FPV dependency unresolved for weapon {weapon_id}: {role} `{name}`",
                    weapon_id = session.map_or(0, |session| session.weapon_id),
                    role = "skinning",
                    name = String::from("packed geometry or bone range unavailable")
                ));
                crate::presentation_anim::clear_fpv_draw_plan(fpv_plan, handle);
                diag::warn_once!(World, "{}", cause.clone());
                status.get_mut().0 = Some(FpvState::Blocked(cause));
                return;
            };
            fpv_plan.skin_jobs = jobs;
            fpv_plan.geometry_ok = !fpv_plan.draws().is_empty();
            fpv_plan.settle_visible();

            status.get_mut().0 = Some(FpvState::Drawn {
                idle_sampled: frame.idle_sampled,
            });
            if let Some(cam) = scene.active_camera.get_mut() {
                cam.lens_pose = LocalPose::from_matrix(frame.lens);
                cam.recompute_world_pose();
            }
        }
    }
}

/// Where the viewmodel sits this frame. It reads the placement the camera and
/// the root carry and nothing the rig produced, so it does not wait behind the
/// geometry.
pub fn stamp_fpv_placement_matrix(
    scene: &crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
) {
    let fpv_plan = &mut anim.fpv_draw_plan;
    let cameras = &scene.active_camera;
    let root = &anim.fpv_placement_root;
    let (Some(cam), Some(local)) = (cameras.host_pose(), root.pose) else {
        fpv_plan.placement_ok = false;
        fpv_plan.settle_visible();
        return;
    };
    fpv_plan.world_from_local = cam.to_matrix() * local.to_matrix();
    fpv_plan.placement_ok = true;
    fpv_plan.settle_visible();
}

pub fn publish_fpv_dobj_pose(anim: &mut crate::presentation_anim::RenderAnimState) {
    let fpv_plan = &anim.fpv_draw_plan;
    let root = &anim.fpv_placement_root;
    let bolts = &mut anim.fpv_bolt_targets;
    let dobj_poses = &mut anim.host_dobj_pose_frame;
    if root.pose.is_none() {
        bolts.clear();
        return;
    }
    bolts.tracker_screen = None;
    bolts.tracker_light = None;
    for hand in 0..2usize {
        let Some(frame) = bolts.pose[hand].take() else {
            continue;
        };
        let dobj = fx_iw4::FX_BOLT_VIEWMODEL_DOBJ_BASE + hand as u32;

        if dobj_poses
            .publish(dobj, true, 0, fpv_plan.world_from_local, &frame.bones)
            .is_err()
        {
            continue;
        }
        let target = |bone: Option<u16>| -> Option<fx::FxBoltTarget> {
            let bone = bone?;
            let orientation = dobj_poses.resolve(dobj, i32::from(bone)).ok()?;
            Some(fx::FxBoltTarget {
                dobj,
                bone,
                centity_teleport: false,
                orientation,
            })
        };

        if hand == 0 && fpv_plan.placement_ok {
            bolts.tracker_light = target(frame.tags.tracker_light);
            bolts.tracker_screen = (|| {
                let mut points = [Vec3::ZERO; 3];
                for (point, bone) in points.iter_mut().zip(frame.tags.tracker_screen) {
                    *point = fpv_plan
                        .world_from_local
                        .transform_point3(frame.bones.get(usize::from(bone?))?.w_axis.truncate());
                }
                Some(points)
            })();
        }
        bolts.flash[hand] = target(frame.tags.flash);
        bolts.brass[hand] = target(frame.tags.brass);
        bolts.knife[hand] = target(frame.tags.knife);
        bolts.laser[hand] = target(frame.tags.laser);
    }
}

pub fn apply_fpv_placement(
    frame: &frame::FrameState,
    scene: &mut crate::scene::RenderSceneState,
    net: &mut net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
) {
    let view = &frame.view_subject;
    let settings = &frame.settings;
    let windows = frame.window.as_ref();
    let aim = &mut net.viewweapon_aim;
    let clock = &net.frame_clock;
    let level = Some(&net.client_level);
    let presented = &net.presented;
    let local_id = net.local_present_client.0;
    let kick = &mut anim.session_view_kick;
    let cg_gun = &anim.gun_offset;
    let prepared = &anim.prepared_fpv;
    let root = &mut anim.fpv_placement_root;
    let gfx_scene = &mut scene.host_gfx_scene;

    *aim = ViewweaponAim::default();
    let Some(transform) = root.pose.as_mut() else {
        return;
    };
    let Some(ps) = presented.player(local_id) else {
        return;
    };
    if presented_is_third_person(
        presented,
        local_id,
        view.in_killcam(),
        settings.third_person,
    ) {
        return;
    }
    let Some(table) = prepared.table() else {
        return;
    };
    let viewmodel = fpv_viewmodel_weapon(ps, table);
    let Some(facts) = table.facts_of(viewmodel) else {
        return;
    };

    let mut state = WeaponPlacementState {
        sway_springs: kick.sway.springs(),
        gun_recoil: kick.state.gun,
        movement_origin: kick.placement_move_origin,
        movement_angles: kick.placement_move_angles,
        weap_idle_time: kick.weap_idle_time,
        last_idle_factor: kick.last_idle_factor,
        damage_kick_time: clock.time(),
        damage_time: kick.damage_time,
        v_dmg_pitch: kick.v_dmg_pitch,
        v_dmg_roll: kick.v_dmg_roll,
        ..Default::default()
    };

    let overlay_reticle = if facts.overlay_reticle != 0 {
        facts.overlay_reticle
    } else if table.overlay_is_hud_iris(viewmodel) {
        1
    } else {
        0
    };
    let ps_in = WeaponPlacementPsInputs {
        e_flags: ps.e_flags,
        weapon_pos_frac: ps.f_weapon_pos_frac,
        weapon_time: ps.weapon_time,
        aim_down_sight: facts.aim_down_sight,
        overlay_reticle,
        weapon_transition_active: false,

        lean_fraction: 0.0,
    };
    let stance = WeaponStanceStaticOfsInputs {
        ducked_ofs: facts.ducked_ofs,
        prone_ofs: facts.prone_ofs,
        ads_aim_pitch: facts.ads_aim_pitch,
        night_vision_wear_time: facts.night_vision_wear_time,
    };
    let bob_inputs = WeaponBobInputs {
        ads_bob_factor: facts.ads_bob_factor,
    };
    let xyspeed = {
        let vx = ps.velocity[0];
        let vy = ps.velocity[1];
        vec3_length([vx, vy, 0.0])
    };
    let kinematics = WeaponMovementKinematics {
        xyspeed,
        speed: ps.speed as f32,
        velocity: ps.velocity,
        viewangles: ps.viewangles,
        weaponstate: ps.weaponstate_primary,
        weaponstate_secondary: ps.weaponstate_secondary,
        pm_flags: ps.pm_flags,
        frametime: clock.frametime_secs(),
    };
    let waveform = calculate_weapon_movement_bob_waveform(WeaponBobWaveformInputs {
        bob_cycle: (ps.bob_cycle as u32 & 0xff) as u8,
        xyspeed,
        view_height_target: ps.view_height_target,
        pm_flags: ps.pm_flags,
        weapon_pos_frac: ps.f_weapon_pos_frac,
    });
    let hip = GunRecoilResponse::default();
    let ads = GunRecoilResponse::default();
    let mut steps = [WeaponPlacementAssembleStep::Sway; PLACEMENT_ASSEMBLE_STEP_COUNT];

    let mut idle = facts.idle;
    if facts.can_hold_breath {
        idle.ads_idle_amount *= ps.hold_breath_scale;
    }
    let mut contrib = weapon_placement_assemble(
        &mut state,
        &weapon_iw4::WeaponPlacementFrame {
            ps: ps_in,
            kinematics,
            bob_waveform: Some(waveform),
            dt_secs: 0.0,
        },
        &weapon_iw4::WeaponPlacementSettings {
            stance,
            fade_globals: StanceTransitionFadeGlobals::default(),
            movement: facts.movement,
            bob: bob_inputs,
            idle,
            gun_spring_hip: hip,
            gun_spring_ads: ads,
            gun_max_pitch: facts.kick.gun_max_pitch,
            gun_max_yaw: facts.kick.gun_max_yaw,
        },
        &mut steps,
    );
    kick.placement_move_origin = state.movement_origin;
    kick.placement_move_angles = state.movement_angles;
    kick.weap_idle_time = state.weap_idle_time;
    kick.last_idle_factor = state.last_idle_factor;
    let mut origin = apply_viewweapon_land_view(
        apply_cg_gun_offset_view(contrib.origin, cg_gun.xyz()),
        kick.viewweapon_land_view,
    );
    if ps.last_weapon_hand == 1 {
        let add = dual_wield_view_model_origin_add(
            0,
            [0.0, 1.0, 0.0],
            facts.dual_wield_view_model_offset,
        );
        origin[0] += add[0];
        origin[1] += add[1];
        origin[2] += add[2];
    }
    static ROLL_WEAPON: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    let roll_weapon = ROLL_WEAPON.get_or_init(|| {
        std::env::var("IW4L_FPV_ROLL_WEAPON")
            .ok()
            .and_then(|id| id.parse().ok())
    });
    if *roll_weapon == Some(viewmodel) {
        contrib.angles[2] += ps.viewangles[2];
    }
    let from_axis = viewweapon_iron_ads_saves_composed_axis(
        facts.aim_down_sight,
        ps.f_weapon_pos_frac,
        overlay_reticle,
    );
    let [gun_pitch, gun_yaw] = viewweapon_save_gun_pitch_yaw(
        contrib.angles,
        kick.refdef_view_angles,
        facts.aim_down_sight,
        ps.f_weapon_pos_frac,
        overlay_reticle,
    );
    let xhair = if kick.horiz_fov_deg > 0.0 {
        if let Some(window) = windows.map(|runtime| &runtime.window) {
            let height = window.height().max(1.0);
            let aspect = window.width() / height;
            let (tan_x, tan_y) = tan_half_fov(kick.horiz_fov_deg, aspect);
            let (vf, vr, vu) = angle_vectors(kick.refdef_view_angles);
            calc_crosshair_position(gun_pitch, gun_yaw, vf, vr, vu, tan_x, tan_y)
        } else {
            [0.0, 0.0]
        }
    } else {
        [0.0, 0.0]
    };
    *aim = ViewweaponAim {
        live: true,
        weapon: viewmodel,
        angle_offset: [
            math_iw4::angle_subtract(gun_pitch, ps.viewangles[0]),
            math_iw4::angle_subtract(gun_yaw, ps.viewangles[1]),
        ],
        gun_pitch,
        gun_yaw,
        xhair_x: xhair[0],
        xhair_y: xhair[1],
        from_composed_axis: from_axis,
    };
    let placed = iw_view_placement_to_bevy_camera_local(origin, contrib.angles);
    let world_delta = viewweapon_view_to_world_delta(origin, kick.refdef_view_angles);
    let pose_origin = [
        kick.refdef_vieworg[0] + world_delta[0],
        kick.refdef_vieworg[1] + world_delta[1],
        kick.refdef_vieworg[2] + world_delta[2],
    ];
    let pose_quat = scene_quat_from_viewmodel_axes(contrib.angles, kick.refdef_view_angles);
    let space = level
        .and_then(|level| level.content.atlas())
        .map(|atlas| &atlas.space);
    let scene_pose = crate::scene::place_simulation_transform(
        space,
        frame::pose::LocalPose {
            translation: Vec3::from_array(pose_origin),
            rotation: Quat::from_array(pose_quat),
            ..Default::default()
        },
    );
    let pose_origin = scene_pose.translation.to_array();
    let pose_quat = scene_pose.rotation.to_array();
    gfx_scene
        .scene
        .store_pose_origin_quat(SCENE_VIEWMODEL_ENTNUM, pose_origin, Some(pose_quat));
    if ps.last_weapon_hand == 1 {
        gfx_scene.scene.store_pose_origin_quat(
            SCENE_VIEWMODEL_LEFT_ENTNUM,
            pose_origin,
            Some(pose_quat),
        );
    }
    *transform = placed;
}

fn publish_fpv_notetracks(anim: &crate::presentation_anim::RenderAnimState, audio: &mut audio::AudioState) {
    if let Some(batch) = &anim.pending_fpv_notetracks.batch {
        audio.viewmodel_notetracks.push(batch.clone());
    }
}

pub fn run_view_kick_and_screen_effects(
    frame: &mut frame::FrameState,
    net: &net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    reset_view_kick_on_life_started(frame, net, anim);
    super::screen_effects::update(frame, net, anim, assets);
    tick_session_view_kick(net, anim, assets);
}

pub fn run_sync_camera_from_presented(
    frame: &mut frame::FrameState,
    scene: &mut crate::scene::RenderSceneState,
    net: &mut net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    sync_camera_from_presented(frame, scene, net, anim, assets);
}

pub fn run_fpv_spawn_tick_place(
    frame: &frame::FrameState,
    scene: &mut crate::scene::RenderSceneState,
    net: &mut net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    if anim.pending_fpv_spawn.0.is_some() {
        spawn_pending_fpv(scene, net, anim, assets);
    }
    tick_fpv_viewmodel(frame, scene, net, anim, assets);
    apply_fpv_placement(frame, scene, net, anim);
}

pub fn run_fpv_stamp_and_skin(
    scene: &mut crate::scene::RenderSceneState,
    audio: &mut audio::AudioState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    stamp_fpv_placement_matrix(scene, anim);
    publish_fpv_notetracks(anim, audio);
    skin_fpv_geometry(scene, anim, assets);
}

pub fn run_fpv_dobj_pose(anim: &mut crate::presentation_anim::RenderAnimState) {
    crate::presentation_anim::anim::dobj_pose::begin_dobj_pose_frame(
        &mut anim.host_dobj_pose_frame,
        &mut anim.posed_player_frame,
    );
    publish_fpv_dobj_pose(anim);
}

pub fn run_occupy_fpv_scene(
    frame: &frame::FrameState,
    scene: &crate::scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    occupy_fpv_scene(frame, scene, net, anim, assets);
}
