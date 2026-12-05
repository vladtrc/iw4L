use frame::pose::LocalPose;
use asset_game::{WeaponFpvFacts, WeaponKickFacts};
use assets::PreparedWeapons;
use bevy_ecs::prelude::*;
use glam::prelude::*;
use frame::{LifeStarted, ViewSubject};
use hud_iw4::{
    CG_FOV_MIN_DEFAULT, CG_FOV_SCALE_DEFAULT, FovInputs, WeaponAdsOverlayFacts, calc_fov_from_ads,
    horizontal_to_vertical_fov_deg, zoom_sensitivity,
};
use math_iw4::{add_lean_to_position, angle_vectors};
use net::{
    AppliedEntityEventWalk, ClientActionInput, FrameClock, LocalPresentClient, PresentedSnapshot,
};
use playerstate_iw4::{ENTITYNUM_NONE, PlayerState, eflags, pm_flags};
use render_scene::camera_state::Projection;
use weapon_iw4::{
    VIEW_DAMAGE_UNDIRECTED, VIEW_ORG_BOB_Z_MIN_OFS, ViewAngleBobInputs, ViewOrgBobInputs,
    crash_land_fall_height, crash_land_view_dip, damage_feedback_kick, get_viewmodel_weapon_index,
    land_origin_z, lerp_sway_params, view_angle_bob, view_damage_angles, view_org_bob,
    viewweapon_land_origin_z,
};

use crate::anim::view_kick_state::{KickParams, ViewKickState, add_kick_to_viewangles};
use crate::anim::view_sway::ViewSwayState;
use crate::occupancy::remote_body::RemotePlayer;
use crate::occupancy::third_person::{
    RemoteMissileView, linked_weapon_camera, presented_is_third_person, third_person_camera,
};
use render_scene::{FlyCamera, FpvLens, SimCamera, transform_from_iw_view};
use render_scene::{WorldCameraPose, WorldScriptModelInstance};

const MISSILE_CAM_FOV: f32 = 15.0;
const MAX_VIEW_STEP: f32 = 18.0;
const STEP_VIEW_DECAY_SECS: f32 = 0.055;

#[derive(Clone, Copy)]
struct StepViewSample {
    origin: [f32; 3],
    vertical_speed: f32,
    ground: i32,
    command_time: i32,
    teleport: u32,
}

#[derive(Default)]
struct StepView {
    previous: Option<StepViewSample>,
    offset: f32,
}

impl StepView {
    fn update(&mut self, ps: &PlayerState, frame_secs: f32) -> f32 {
        if ps.pm_type != 0 || ps.pm_flags & (pm_flags::MANTLE | pm_flags::LADDER) != 0 {
            *self = Self::default();
            return 0.0;
        }
        let current = StepViewSample {
            origin: ps.origin,
            vertical_speed: ps.velocity[2],
            ground: ps.ground_entity_num,
            command_time: ps.command_time,
            teleport: ps.e_flags & eflags::TELEPORT,
        };
        let Some(previous) = self.previous.replace(current) else {
            return 0.0;
        };
        let delta: [f32; 3] = std::array::from_fn(|i| current.origin[i] - previous.origin[i]);
        let command_ms = current.command_time.wrapping_sub(previous.command_time);
        let horizontal = delta[0].hypot(delta[1]);
        if current.teleport != previous.teleport
            || !(0..=150).contains(&command_ms)
            || horizontal > 48.0
            || delta[2].abs() > MAX_VIEW_STEP
        {
            self.offset = 0.0;
            return 0.0;
        }

        self.offset *= (-frame_secs.max(0.0) / STEP_VIEW_DECAY_SECS).exp();
        if horizontal > 0.1 && current.ground != ENTITYNUM_NONE && current.ground == previous.ground
        {
            // Keep the rise already accounted for by motion along a ramp.
            let slope_rise =
                (previous.vertical_speed + current.vertical_speed) * (command_ms as f32 * 0.0005);
            let step = delta[2] - slope_rise;
            if step.abs() >= 2.0 && delta[2].signum() == step.signum() {
                self.offset = (self.offset - step.clamp(-delta[2].abs(), delta[2].abs()))
                    .clamp(-MAX_VIEW_STEP, MAX_VIEW_STEP);
            }
        }
        self.offset
    }
}

fn kick_params(k: &WeaponKickFacts) -> KickParams {
    *k
}

#[derive(Resource, Default)]
pub struct PendingViewHurt(pub u32);

#[derive(Resource, Default)]
pub struct SessionViewKick {
    pub state: ViewKickState,
    pub sway: ViewSwayState,

    pub placement_move_origin: [f32; 3],

    pub placement_move_angles: [f32; 3],

    pub weap_idle_time: i32,

    pub last_idle_factor: f32,

    pub view_last_idle_factor: f32,

    pub land_change: f32,

    pub land_time: i32,

    pub land_view_dip: i32,

    pub viewweapon_land_z: f32,

    pub viewweapon_land_view: [f32; 3],

    pub refdef_view_angles: [f32; 3],

    pub refdef_vieworg: [f32; 3],

    pub horiz_fov_deg: f32,

    pub killcam_focus_distance: Option<f32>,

    pub damage_time: i32,

    pub v_dmg_pitch: f32,

    pub v_dmg_roll: f32,
    step_view: StepView,
    last_weapon_id: u32,
    last_origin: [f32; 3],
    last_velocity: [f32; 3],
    last_ground_entity: i32,
    have_land_prev: bool,
    last_damage_event: u32,
    have_damage_prev: bool,

    pub seeded_this_frame: u32,

    pub(super) last_weapon_pos_frac: f32,

    pub b_position_to_ads: bool,
}

impl SessionViewKick {
    pub fn clear_for_new_life(&mut self) {
        self.state.reset();
        self.sway.reset();
        self.placement_move_origin = [0.0; 3];
        self.placement_move_angles = [0.0; 3];
        self.weap_idle_time = 0;
        self.last_idle_factor = 0.0;
        self.view_last_idle_factor = 0.0;
        self.land_change = 0.0;
        self.land_time = 0;
        self.land_view_dip = 0;
        self.viewweapon_land_z = 0.0;
        self.viewweapon_land_view = [0.0; 3];
        self.damage_time = 0;
        self.v_dmg_pitch = 0.0;
        self.v_dmg_roll = 0.0;
        self.step_view = StepView::default();
        self.last_origin = [0.0; 3];
        self.last_velocity = [0.0; 3];
        self.last_ground_entity = 0;
        self.have_land_prev = false;
        self.last_damage_event = 0;
        self.have_damage_prev = false;
        self.seeded_this_frame = 0;
        self.last_weapon_pos_frac = 0.0;
        self.b_position_to_ads = true;
    }
}

pub fn reset_view_kick_on_life_started(
    local: Res<LocalPresentClient>,
    mut started: MessageReader<LifeStarted>,
    mut kick: ResMut<SessionViewKick>,
    mut hurt: ResMut<PendingViewHurt>,
) {
    for ev in started.read() {
        if ev.client == local.0.0 {
            kick.clear_for_new_life();
            hurt.0 = 0;
        }
    }
}

pub fn tick_session_view_kick(
    clock: Res<FrameClock>,
    presented: Res<PresentedSnapshot>,
    local: Res<LocalPresentClient>,
    weapons: Option<Res<frame::FrameValue<PreparedWeapons>>>,
    walk: Option<Res<AppliedEntityEventWalk>>,
    mut kick: ResMut<SessionViewKick>,
) {
    let Some(ps) = presented.player(local.0) else {
        return;
    };
    let viewmodel = get_viewmodel_weapon_index(ps);
    if viewmodel != kick.last_weapon_id {
        kick.state.reset();
        kick.sway.reset();
        kick.placement_move_origin = [0.0; 3];
        kick.placement_move_angles = [0.0; 3];
        kick.weap_idle_time = 0;
        kick.last_idle_factor = 0.0;
        kick.view_last_idle_factor = 0.0;
        kick.seeded_this_frame = 0;
        kick.last_weapon_id = viewmodel;
        kick.last_weapon_pos_frac = 0.0;
        kick.b_position_to_ads = true;
    }

    let Some(reg) = weapons.as_ref() else {
        return;
    };
    let Some(facts) = reg
        .snapshot_weapon(viewmodel)
        .ok()
        .and_then(|weapon| weapon.fpv_facts())
    else {
        return;
    };
    if !facts.body_resolved {
        return;
    }

    let dt = clock.frametime_secs();
    kick.seeded_this_frame = 0;

    let n = walk.map(|w| w.local_fire).unwrap_or(0);
    if n > 0 {
        let reduce_window_active = ps.weapon_restrict_kick_time > 0;
        let params = kick_params(&facts.kick);
        for _ in 0..n {
            kick.state.seed_fire(
                &params,
                ps.f_weapon_pos_frac,
                ps.weap_flags,
                ps.recoil_scale,
                reduce_window_active,
            );
        }
        kick.seeded_this_frame = n;
    }

    let params = kick_params(&facts.kick);
    kick.state.advance(&params, ps.f_weapon_pos_frac, dt);

    let overlay_active = facts.overlay_reticle != 0;
    let sway_params = if facts.aim_down_sight {
        lerp_sway_params(
            facts.sway.hip_params(),
            facts.sway.ads_params(),
            ps.f_weapon_pos_frac,
        )
    } else {
        facts.sway.hip_params()
    };
    kick.sway.advance(
        sway_params,
        ps.viewangles,
        ps.f_weapon_pos_frac,
        overlay_active,
        1.0,
        dt,
    );
}

#[expect(
    clippy::type_complexity,
    clippy::too_many_arguments,
    reason = "Bevy system parameters keep scheduler resource access explicit."
)]
pub fn sync_camera_from_presented(
    camera_entities: (
        ResMut<super::killcam::KillcamCamera>,
        Res<net::CEntitySlots>,
        Query<&net::CEntity>,
    ),
    clock: Res<FrameClock>,
    presentation: net::LocalPresentation,
    sim_cam: Res<SimCamera>,
    level: Option<Res<net::ClientLevel>>,
    settings: Res<frame::GameSettings>,
    mut kick: ResMut<SessionViewKick>,
    mut hurt: ResMut<PendingViewHurt>,
    weapons: Option<Res<frame::FrameValue<PreparedWeapons>>>,
    mut actions: Option<ResMut<ClientActionInput>>,
    mut q: Query<
        (&mut LocalPose, &mut render_scene::CameraWorld),
        (
            With<FlyCamera>,
            Without<RemotePlayer>,
            Without<WorldScriptModelInstance>,
        ),
    >,
    mut lenses: Query<&mut Projection, With<FpvLens>>,
    view: Res<ViewSubject>,
    (death_cam_clip, atlas_clips): (
        Res<crate::occupancy::dyn_ent::DynEntPhysClip>,
        Option<Res<crate::occupancy::killcam::AtlasClips>>,
    ),
    mut missile_view: ResMut<RemoteMissileView>,
) {
    let space = level
        .as_deref()
        .and_then(|level| level.content.atlas())
        .map(|atlas| &atlas.space);
    let (mut killcam, entity_slots, identities) = camera_entities;
    kick.killcam_focus_distance = None;
    if let Some(view) = sim_cam.view_override {
        kick.step_view = StepView::default();
        for (mut transform, mut camera_world) in &mut q {
            *transform = view.transform;
            camera_world.0 = view.world.unwrap_or_else(|| {
                asset_core::atlas::WorldLayout
                    .world_at(view.transform.translation.to_array())
                    .index()
            });
        }
        for mut projection in &mut lenses {
            if let Projection(render_scene::camera_state::ProjectionState::Perspective(perspective)) = &mut *projection {
                perspective.fov = horizontal_to_vertical_fov_deg(view.horizontal_fov).to_radians();
            }
        }
        kick.horiz_fov_deg = view.horizontal_fov;
        kick.refdef_vieworg = view.transform.translation.to_array();
        let forward = view.transform.forward();
        let right = view.transform.right();
        let up = view.transform.up();
        kick.refdef_view_angles = [
            -forward.z.clamp(-1.0, 1.0).asin().to_degrees(),
            forward.y.atan2(forward.x).to_degrees(),
            (-right.z).atan2(up.z).to_degrees(),
        ];
        return;
    }
    if !sim_cam.enabled {
        kick.step_view = StepView::default();
        return;
    }
    let mut place_camera = |pose: WorldCameraPose| {
        let eye = render_scene::place_simulation_transform(space, transform_from_iw_view(pose));
        let world = space.map_or(asset_core::atlas::WorldId(0), |space| {
            space.simulation_owner(pose.origin)
        });
        for (mut transform, mut camera_world) in &mut q {
            camera_world.0 = world.index();
            transform.translation = eye.translation;
            transform.rotation = eye.rotation;
        }
    };
    let Some(ps) = presentation.presented.player(presentation.client_id()) else {
        kick.step_view = StepView::default();
        return;
    };
    let viewmodel = presentation
        .snapshot()
        .and_then(|s| s.turret_weapon(ps.viewlocked_ent_num))
        .unwrap_or_else(|| get_viewmodel_weapon_index(ps));
    if let Some((pose, fov, focus_distance)) = killcam.update(
        &presentation,
        clock.time(),
        view.in_killcam(),
        weapons.as_ref().map(|w| &w.value),
        super::killcam::KillcamWorld::new(death_cam_clip.0.as_deref(), atlas_clips.as_deref()),
        u16::try_from(ps.kill_cam_entity)
            .ok()
            .and_then(|number| entity_slots.entity_for_number(number))
            .and_then(|entity| identities.get(entity).ok())
            .map(|identity| identity.generation()),
    ) {
        kick.step_view = StepView::default();
        let pose = earthquake_pose(pose, &presentation.presented, clock.time());
        place_camera(pose);
        for mut projection in &mut lenses {
            if let Projection(render_scene::camera_state::ProjectionState::Perspective(perspective)) = &mut *projection {
                perspective.fov = horizontal_to_vertical_fov_deg(fov).to_radians();
            }
        }
        kick.horiz_fov_deg = fov;
        kick.refdef_vieworg = pose.origin;
        kick.refdef_view_angles = pose.angles;
        kick.killcam_focus_distance = focus_distance;
        return;
    }
    if let Some(pose) = missile_view.camera(
        &presentation.presented,
        presentation.client_id(),
        clock.time(),
        death_cam_clip.0.as_deref(),
    ) {
        kick.step_view = StepView::default();
        let pose = earthquake_pose(pose, &presentation.presented, clock.time());
        place_camera(pose);
        let horiz = MISSILE_CAM_FOV;
        if let Some(actions) = actions.as_deref_mut() {
            actions.fov_scale = zoom_sensitivity(horiz) * actions.shellshock_look_scale;
        }
        let vertical = horizontal_to_vertical_fov_deg(horiz).to_radians();
        for mut projection in lenses.iter_mut() {
            if let Projection(render_scene::camera_state::ProjectionState::Perspective(perspective)) = &mut *projection {
                perspective.fov = vertical;
            }
        }
        kick.horiz_fov_deg = horiz;
        return;
    }
    if presented_is_third_person(
        &presentation.presented,
        presentation.client_id(),
        view.in_killcam(),
        settings.third_person,
    ) {
        kick.step_view = StepView::default();
        let Some(pose) = linked_weapon_camera(&presentation.presented, presentation.client_id())
            .or_else(|| {
                third_person_camera(
                    &presentation.presented,
                    presentation.client_id(),
                    death_cam_clip.0.as_deref(),
                )
            })
        else {
            return;
        };
        let pose = earthquake_pose(pose, &presentation.presented, clock.time());
        place_camera(pose);
        kick.refdef_vieworg = pose.origin;
        kick.refdef_view_angles = pose.angles;
        let horiz = fpv_horizontal_fov(
            script_fov(
                &presentation.presented,
                presentation.client_id(),
                settings.fov,
            ),
            script_fov_scale(&presentation.presented),
            ps,
            0.0,
            false,
            viewmodel,
            weapons.as_ref().and_then(|w| {
                w.snapshot_weapon(viewmodel)
                    .ok()
                    .and_then(|weapon| weapon.fpv_facts())
            }),
        );
        apply_fpv_lens_fov(&mut lenses, horiz, actions.as_deref_mut());
        kick.horiz_fov_deg = horiz;
        return;
    }
    let offset = presentation.presented.view_offset();
    let xyspeed = {
        let vx = ps.velocity[0];
        let vy = ps.velocity[1];
        math_iw4::vec3_length([vx, vy, 0.0])
    };
    let org = ViewOrgBobInputs {
        bob_cycle: (ps.bob_cycle as u32 & 0xff) as u8,
        xyspeed,
        view_height_target: ps.view_height_target,
        pm_flags: ps.pm_flags,
        weapon_pos_frac: ps.f_weapon_pos_frac,
        perks0: ps.perks[0],
    };
    kick.stamp_damage_feedback(&mut hurt, ps, clock.time());
    let bob_angles = match weapons.as_ref().and_then(|w| {
        w.snapshot_weapon(viewmodel)
            .ok()
            .and_then(|weapon| weapon.fpv_facts())
    }) {
        Some(facts) if facts.body_resolved => view_angle_bob(ViewAngleBobInputs {
            org,
            e_flags: ps.e_flags,
            overlay_reticle: facts.overlay_reticle,
            ads_bob_factor: facts.ads_bob_factor,
            ads_view_bob_mult: facts.ads_view_bob_mult,
            time: clock.time(),
            damage_time: kick.damage_time,
            v_dmg_pitch: kick.v_dmg_pitch,
            v_dmg_roll: kick.v_dmg_roll,
            aim_down_sight: facts.aim_down_sight,
            idle: facts.idle,
            frametime: clock.frametime_secs(),
            hold_breath_scale: ps.hold_breath_scale,
            weap_idle_time: kick.weap_idle_time,
            view_last_idle_factor: kick.view_last_idle_factor,
        }),
        _ => view_damage_angles(ViewAngleBobInputs {
            org,
            time: clock.time(),
            damage_time: kick.damage_time,
            v_dmg_pitch: kick.v_dmg_pitch,
            v_dmg_roll: kick.v_dmg_roll,
            ..ViewAngleBobInputs::default()
        }),
    };
    kick.weap_idle_time = bob_angles.weap_idle_time;
    kick.view_last_idle_factor = bob_angles.view_last_idle_factor;
    let kick_angles = add_kick_to_viewangles(ps.viewangles, kick.state.kick_angles);
    let angles = [
        kick_angles[0] + bob_angles.pitch,
        kick_angles[1] + bob_angles.yaw,
        kick_angles[2] + bob_angles.roll,
    ];
    kick.refdef_view_angles = angles;
    let mut origin = [
        ps.origin[0] + offset[0],
        ps.origin[1] + offset[1],
        ps.origin[2] + offset[2] + ps.view_height_current,
    ];
    let bob = view_org_bob(org);
    origin[2] += bob.vertical + kick.step_view.update(ps, clock.frametime_secs());

    let (fwd, right, up) = angle_vectors(angles);
    origin[0] += bob.horizontal * right[0];
    origin[1] += bob.horizontal * right[1];
    origin[2] += bob.horizontal * right[2];
    let land_ofs = stamp_and_land_origin_z(
        &mut kick,
        ps.gravity,
        ps.origin,
        ps.velocity,
        ps.ground_entity_num,
        clock.time(),
    );
    origin[2] += land_ofs;
    let delta_ms = clock.time().wrapping_sub(kick.land_time);
    kick.viewweapon_land_z = viewweapon_land_origin_z(delta_ms, kick.land_change);
    kick.viewweapon_land_view = [
        kick.viewweapon_land_z * fwd[2],
        kick.viewweapon_land_z * right[2],
        kick.viewweapon_land_z * up[2],
    ];
    origin = add_lean_to_position(origin, ps.viewangles[1], ps.leanf, 16.0, 20.0);
    let min_z = ps.origin[2] + offset[2] + VIEW_ORG_BOB_Z_MIN_OFS;
    if origin[2] < min_z {
        origin[2] = min_z;
    }
    let pose = earthquake_pose(
        WorldCameraPose { origin, angles },
        &presentation.presented,
        clock.time(),
    );
    kick.refdef_vieworg = pose.origin;
    kick.refdef_view_angles = pose.angles;
    place_camera(pose);

    if ps.f_weapon_pos_frac > kick.last_weapon_pos_frac {
        kick.b_position_to_ads = true;
    } else if ps.f_weapon_pos_frac < kick.last_weapon_pos_frac {
        kick.b_position_to_ads = false;
    }
    kick.last_weapon_pos_frac = ps.f_weapon_pos_frac;
    let horiz = fpv_horizontal_fov(
        script_fov(
            &presentation.presented,
            presentation.client_id(),
            settings.fov,
        ),
        script_fov_scale(&presentation.presented),
        ps,
        ps.f_weapon_pos_frac,
        kick.b_position_to_ads,
        viewmodel,
        weapons.as_ref().and_then(|w| {
            w.snapshot_weapon(viewmodel)
                .ok()
                .and_then(|weapon| weapon.fpv_facts())
        }),
    );
    apply_fpv_lens_fov(&mut lenses, horiz, actions.as_deref_mut());
    kick.horiz_fov_deg = horiz;
}

fn script_fov(presented: &PresentedSnapshot, client: sim::ClientId, fallback: f32) -> f32 {
    presented
        .snapshot()
        .and_then(|snapshot| snapshot.meta.script_dvars(client).float("cg_fov"))
        .filter(|value| value.is_finite() && (1.0..=160.0).contains(value))
        .unwrap_or(fallback)
}

fn script_fov_scale(presented: &PresentedSnapshot) -> f32 {
    presented
        .snapshot()
        .and_then(|snapshot| {
            snapshot
                .meta
                .objectives
                .server_info
                .iter()
                .find(|(name, _)| name == "cg_fovscale")
        })
        .and_then(|(_, value)| value.parse::<f32>().ok())
        .filter(|value| value.is_finite() && (0.2..=2.0).contains(value))
        .unwrap_or(CG_FOV_SCALE_DEFAULT)
}

fn fpv_horizontal_fov(
    base_fov: f32,
    fov_scale: f32,
    ps: &playerstate_iw4::PlayerState,
    f_weapon_pos_frac: f32,
    b_position_to_ads: bool,
    viewmodel: u32,
    facts: Option<WeaponFpvFacts>,
) -> f32 {
    let facts = facts
        .filter(|f| f.body_resolved)
        .unwrap_or_else(WeaponFpvFacts::default);
    let overlay = WeaponAdsOverlayFacts {
        ads_zoom_in_frac: facts.ads_zoom_in_frac,
        ads_zoom_out_frac: facts.ads_zoom_out_frac,
        overlay_reticle: facts.overlay_reticle,
        ..WeaponAdsOverlayFacts::default()
    };
    let ads_target = facts
        .scope_zoom
        .fov(ps.scope_zoom_level)
        .unwrap_or(facts.ads_zoom_fov);
    let ads_target = if ads_target.is_finite() && ads_target > 0.0 {
        ads_target
    } else {
        base_fov
    };
    let inputs = FovInputs {
        cg_fov: base_fov,
        pm_type: ps.pm_type,
        link_flags: ps.link_flags,
        e_flags: ps.e_flags,
        weapon_index_nonzero: viewmodel != 0,
        aim_down_sight: facts.aim_down_sight && facts.ads_zoom_fov > 0.0,
        ads_zoom_fov: ads_target,
        overlay_zoom: 0.0,
        fov_scale,
        fov_min: CG_FOV_MIN_DEFAULT.min(ads_target),
    };
    let (horiz, _) = calc_fov_from_ads(&inputs, f_weapon_pos_frac, b_position_to_ads, &overlay);
    horiz
}

fn apply_fpv_lens_fov(
    lenses: &mut Query<&mut Projection, With<FpvLens>>,
    horiz: f32,
    actions: Option<&mut ClientActionInput>,
) {
    let zoom_sensitivity = zoom_sensitivity(horiz);
    if let Some(actions) = actions {
        actions.fov_scale = zoom_sensitivity * actions.shellshock_look_scale;
    }
    let vertical = horizontal_to_vertical_fov_deg(horiz).to_radians();
    for mut projection in lenses.iter_mut() {
        if let Projection(render_scene::camera_state::ProjectionState::Perspective(perspective)) = &mut *projection {
            perspective.fov = vertical;
        }
    }
}

fn stamp_and_land_origin_z(
    kick: &mut SessionViewKick,
    gravity: i32,
    origin: [f32; 3],
    velocity: [f32; 3],
    ground_entity: i32,
    cg_time: i32,
) -> f32 {
    if kick.have_land_prev
        && kick.last_ground_entity == ENTITYNUM_NONE
        && ground_entity != ENTITYNUM_NONE
        && let Some(fall) = crash_land_fall_height(
            gravity,
            kick.last_origin[2],
            origin[2],
            kick.last_velocity[2],
        )
    {
        let dip = crash_land_view_dip(fall);
        if dip > 0 {
            kick.land_change = -(dip as f32);
            kick.land_time = cg_time;
            kick.land_view_dip = dip;
        }
    }
    kick.last_origin = origin;
    kick.last_velocity = velocity;
    kick.last_ground_entity = ground_entity;
    kick.have_land_prev = true;
    let delta = cg_time.wrapping_sub(kick.land_time) as f32;
    land_origin_z(delta, kick.land_change)
}

impl SessionViewKick {
    fn stamp_damage_feedback(
        &mut self,
        hurt: &mut PendingViewHurt,
        ps: &playerstate_iw4::PlayerState,
        cg_time: i32,
    ) {
        let mut stamped = false;
        if self.have_damage_prev
            && ps.damage_event != self.last_damage_event
            && ps.damage_count != 0
        {
            let punch = damage_feedback_kick(
                ps.damage_yaw,
                ps.damage_pitch,
                ps.damage_count,
                ps.viewangles,
            );
            self.v_dmg_pitch = punch.v_dmg_pitch;
            self.v_dmg_roll = punch.v_dmg_roll;
            self.damage_time = cg_time.max(1);
            stamped = true;
        }
        if !stamped && hurt.0 > 0 {
            hurt.0 -= 1;
            let punch = damage_feedback_kick(
                VIEW_DAMAGE_UNDIRECTED,
                VIEW_DAMAGE_UNDIRECTED,
                1,
                ps.viewangles,
            );
            self.v_dmg_pitch = punch.v_dmg_pitch;
            self.v_dmg_roll = punch.v_dmg_roll;
            self.damage_time = cg_time.max(1);
        }
        self.last_damage_event = ps.damage_event;
        self.have_damage_prev = true;
    }
}

#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct GunOffset {
    pub x: f32,

    pub y: f32,

    pub z: f32,
}

impl GunOffset {
    pub fn xyz(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }
}

pub(crate) fn apply_cg_gun_offset_view(origin: [f32; 3], gun: [f32; 3]) -> [f32; 3] {
    [origin[0] + gun[0], origin[1] + gun[1], origin[2] + gun[2]]
}

pub(crate) fn apply_viewweapon_land_view(origin: [f32; 3], land_view: [f32; 3]) -> [f32; 3] {
    [
        origin[0] + land_view[0],
        origin[1] + land_view[1],
        origin[2] + land_view[2],
    ]
}

pub(crate) fn iw_view_placement_to_bevy_camera_local(
    origin: [f32; 3],
    angles_deg: [f32; 3],
) -> LocalPose {
    let [fwd, right, up] = origin;
    let translation = Vec3::new(right, up, -fwd);
    LocalPose(frame::pose::LocalPoseValue {
        translation,
        rotation: crate::anim::fpv_pose::placement_angles_to_bevy_camera_quat(angles_deg),
        ..Default::default()
    })
}

fn earthquake_pose(
    mut pose: WorldCameraPose,
    presented: &PresentedSnapshot,
    now_ms: i32,
) -> WorldCameraPose {
    if let Some(snapshot) = presented.snapshot() {
        let eye = pose.origin;
        for quake in &snapshot.meta.objectives.earthquakes {
            let offset = quake.angle_offset(eye, now_ms);
            for (angle, delta) in pose.angles.iter_mut().zip(offset) {
                *angle += delta;
            }
        }
    }
    pose
}
