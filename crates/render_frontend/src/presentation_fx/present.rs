use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use asset_audio::CreateFxOneshot;
use asset_game::{FxDefinitions, FxName, OwnedFxEffectDef, OwnedFxElemDef};
use fx::{
    FX_CATALOG_INDEX_NONE, FxBoltTarget, FxChildKind, FxCloudInstance, FxDrawElemContext,
    FxDrawTrailContext, FxDrawTrailSampleContext, FxEffectDefInfo, FxElemCollision, FxElemDefInfo,
    FxElemLightInstance, FxElemMotion, FxElemMotionQuery, FxElemMotionResult, FxElemTraceHit,
    FxGenerateVertsOut, FxModelInstance, FxPackedLightingSrc, FxPlayPose, FxPlayRequest,
    FxSparkDrawQuery, FxSparkFillQuery, FxSparkFillVisual, FxSpriteInstance, FxSystemHost,
    FxTrailCollideHit, FxTrailDrawDef, FxTrailSampleVisual, PendingCollide, PlayResult,
    axis_from_hit_normal, evaluate_elem_physics_motion, generate_verts_with_trails_into,
    play_bolted, play_oriented, spawn_impact_or_death_effect, spawn_looping_partial,
    spawn_oriented, update as fx_update,
};
use fx_iw4::{
    FX_ELEM_AT_REST_NONE, FX_ELEM_ATLAS_OFF, FX_ELEM_ATLAS_SIZE, FxElemType, FxRandomChannel,
    apply_lighting_frac_bgra, build_cloud, clamp_elem_rotation_time, cull_elem_sphere,
    effect_def_needs_lighting_sample, elem_light_color_rgb, elem_uses_lighting_frac,
    evaluate_rotation_total, evaluate_scale, evaluate_size0, evaluate_size1, get_elem_angles_axis,
    msec_for_sampling_axis, sample_f32, sprite_atlas_uv, vec3_normalize,
};
use math_iw4::angle_vectors;
use sim::CollisionScene;

pub type VisibilityBlockerAdds = Vec<(i32, [f32; 3], f32, u8, fx_iw4::FxDistanceFade)>;

pub trait FxScene {
    fn sample_atpoint_rgb(&self, origin: [f32; 3]) -> Option<[u8; 3]>;
    fn finish_impact_marks(
        &self,
        host: &mut FxSystemHost,
        def_index: u8,
        against_world: bool,
        against_models: bool,
    );
    fn box_surfaces_prelude_ran(&self, host: &FxSystemHost) -> bool;
}

#[derive(Clone, Copy)]
pub struct FxDrawCull<'a> {
    pub elem_draw: bool,
    pub planes: &'a [[f32; 4]],
}

#[derive(Debug, Default, Clone)]
pub struct FxCreateFxBoot {
    pub named: u32,
    pub held: u32,
    pub miss_def: u32,
    pub failed: Vec<String>,
}

#[derive(Debug, Default, Clone)]
pub struct FxVertsGaps {
    pub lighting_frac_def_indices: Vec<u8>,
    pub no_def: u32,
    pub no_elem: u32,
    pub no_material_visual: u32,
    pub no_size0_sample: u32,
    pub size0_not_positive: u32,
    pub no_size1_sample: u32,
    pub size1_not_positive: u32,
}

#[derive(Clone, Debug, Default)]
pub struct FxElemInfoCache {
    by_index: Vec<Arc<[FxElemDefInfo]>>,
    synced_len: usize,
    synced_first: Option<String>,
}

impl FxElemInfoCache {
    pub fn sync(&mut self, catalog: &FxDefinitions) {
        let first = catalog.names().next().map(str::to_owned);
        if self.synced_len == catalog.len() && self.synced_first == first {
            return;
        }
        self.by_index = catalog
            .effects()
            .map(|effect| Arc::<[FxElemDefInfo]>::from(owned_elem_infos(effect)))
            .collect();
        self.synced_len = catalog.len();
        self.synced_first = first;
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn arc_for(
        &self,
        catalog: &FxDefinitions,
        effect: &OwnedFxEffectDef,
    ) -> Arc<[FxElemDefInfo]> {
        catalog
            .index_of(effect)
            .and_then(|index| self.by_index.get(index).cloned())
            .unwrap_or_else(|| Arc::from(owned_elem_infos(effect)))
    }
}

fn def_info<'a>(effect: &OwnedFxEffectDef, elems: &'a [FxElemDefInfo]) -> FxEffectDefInfo<'a> {
    FxEffectDefInfo {
        msec_looping_life: effect.view.msec_looping_life,
        looping_count: effect.view.looping_count,
        one_shot_count: effect.view.one_shot_count,
        emission_count: effect.view.emission_count,
        elems,
    }
}

fn make_play_request<'a>(
    catalog: &FxDefinitions,
    effect: &'a OwnedFxEffectDef,
    elems: &'a [FxElemDefInfo],
    pose: FxPlayPose,
) -> FxPlayRequest<'a> {
    FxPlayRequest {
        def_name: effect.name.as_str(),
        pose,
        wants_spotlight: false,
        catalog_index: catalog_index_of(catalog, effect),
        def: Some(def_info(effect, elems)),
    }
}

fn stamp_packed_lighting(
    host: &mut FxSystemHost,
    handle: u16,
    catalog: &FxDefinitions,
    world: Option<&dyn FxScene>,
) {
    let Some(effect) = host.slot_for_handle(handle) else {
        return;
    };
    let (index, origin) = (effect.catalog_index, effect.origin);
    if !catalog_lookup(catalog, index)
        .is_some_and(|d| effect_def_needs_lighting_sample(d.view.flags))
    {
        return;
    }
    let rgb = world.and_then(|world| world.sample_atpoint_rgb(origin));
    let Some(slot) = host.slot_for_handle_mut(handle) else {
        return;
    };
    match rgb {
        Some(rgb) => {
            slot.packed_lighting = rgb;
            slot.packed_lighting_src = FxPackedLightingSrc::AtPointRgb;
        }
        None => slot.packed_lighting_src = FxPackedLightingSrc::Missing,
    }
}

fn stamp_play_lighting(
    host: &mut FxSystemHost,
    catalog: &FxDefinitions,
    world: Option<&dyn FxScene>,
    result: PlayResult,
) -> PlayResult {
    if let Some(handle) = result.handle() {
        stamp_packed_lighting(host, handle, catalog, world);
    }
    result
}

pub fn restamp_missing_packed_lighting(host: &mut FxSystemHost, world: Option<&dyn FxScene>) {
    let Some(world) = world else {
        return;
    };
    for slot in host.live_effects_mut() {
        if slot.packed_lighting_src == FxPackedLightingSrc::Missing
            && let Some(rgb) = world.sample_atpoint_rgb(slot.origin)
        {
            slot.packed_lighting = rgb;
            slot.packed_lighting_src = FxPackedLightingSrc::AtPointRgb;
        }
    }
}

fn evaluate_color_rgba(samples: &[u8], intervals: u8, time: f32, random: f32) -> Option<[u8; 4]> {
    fx_iw4::evaluate_color_bgra(samples, intervals, time, random).map(|[b, g, r, a]| [r, g, b, a])
}

fn elem_size0(elem: &OwnedFxElemDef, time: f32, seed: u64) -> Option<f32> {
    evaluate_size0(
        elem.vis_samples.as_slice(),
        elem.view.vis_state_interval_count,
        time,
        sample_f32(seed, FxRandomChannel::Size),
    )
}

fn elem_size1(elem: &OwnedFxElemDef, time: f32, seed: u64) -> Option<f32> {
    evaluate_size1(
        elem.vis_samples.as_slice(),
        elem.view.vis_state_interval_count,
        time,
        sample_f32(seed, FxRandomChannel::Size),
    )
}

fn elem_scale(elem: &OwnedFxElemDef, time: f32, seed: u64) -> Option<f32> {
    evaluate_scale(
        elem.vis_samples.as_slice(),
        elem.view.vis_state_interval_count,
        time,
        sample_f32(seed, FxRandomChannel::Scale),
    )
}

fn elem_color(elem: &OwnedFxElemDef, time: f32, seed: u64) -> Option<[u8; 4]> {
    evaluate_color_rgba(
        elem.vis_samples.as_slice(),
        elem.view.vis_state_interval_count,
        time,
        sample_f32(seed, FxRandomChannel::Color),
    )
}

fn elem_rotation(elem: &OwnedFxElemDef, time: f32, seed: u64, life_msec: f32) -> f32 {
    evaluate_rotation_total(
        elem.vis_samples.as_slice(),
        elem.view.vis_state_interval_count,
        time,
        seed,
        elem.view.initial_rotation,
        life_msec,
    )
    .unwrap_or(0.0)
}

fn elem_velocity_at(elem: &OwnedFxElemDef, ctx: &FxDrawElemContext<'_>) -> [f32; 3] {
    fx_iw4::FxVelocityField {
        flags: ctx.flags,
        local_samples: elem.vel_graph_local.as_slice(),
        world_samples: elem.vel_graph_world.as_slice(),
    }
    .at_time(
        ctx.base_vel,
        ctx.age_msec as f32,
        ctx.life_msec.max(1) as f32,
        ctx.axis,
        ctx.elem_random_seed,
    )
}

fn elem_clamped_axis(elem: &OwnedFxElemDef, ctx: &FxDrawElemContext<'_>) -> [[f32; 3]; 3] {
    let rot_t = clamp_elem_rotation_time(
        ctx.age_msec as f32,
        ctx.life_msec as f32,
        ctx.at_rest_fraction,
    );
    get_elem_angles_axis(
        elem.view.spawn_angles,
        elem.view.angular_velocity,
        ctx.elem_random_seed,
        rot_t,
        ctx.axis,
    )
}

fn apply_elem_lighting(
    color: [u8; 4],
    lighting_frac: u8,
    packed: [u8; 3],
    src: FxPackedLightingSrc,
    def_index: u8,
    gaps: &mut FxVertsGaps,
) -> [u8; 4] {
    if !elem_uses_lighting_frac(lighting_frac) {
        return color;
    }
    if src == FxPackedLightingSrc::Missing {
        gaps.lighting_frac_def_indices.push(def_index);
        return color;
    }
    let [r, g, b, a] = color;
    let [b, g, r, a] = apply_lighting_frac_bgra([b, g, r, a], packed, lighting_frac);
    [r, g, b, a]
}

fn dispatch_named_play(
    host: &mut FxSystemHost,
    catalog: &FxDefinitions,
    cache: &FxElemInfoCache,
    name: FxName<'_>,
    pose: FxPlayPose,
    world: Option<&dyn FxScene>,
    run: impl FnOnce(&mut FxSystemHost, FxPlayRequest<'_>) -> PlayResult,
) -> Option<PlayResult> {
    let effect = name.resolve(catalog)?;
    let elem_infos = cache.arc_for(catalog, effect);
    let result = run(host, make_play_request(catalog, effect, &elem_infos, pose));
    let result = stamp_play_lighting(host, catalog, world, result);
    drain_spawn_side_effects(host, catalog, cache, world);
    Some(result)
}

pub fn boot_createfx_effects(
    host: &mut FxSystemHost,
    catalog: &FxDefinitions,
    cache: &FxElemInfoCache,
    emitters: &[CreateFxOneshot],
    msec_now: i32,
    world: Option<&dyn FxScene>,
) -> FxCreateFxBoot {
    host.set_msec_now(msec_now);
    let mut census = FxCreateFxBoot::default();
    for shot in emitters {
        let Some(effect) = catalog.resolve_createfx_id(&shot.fxid) else {
            census.miss_def = census.miss_def.saturating_add(1);
            continue;
        };
        census.named = census.named.saturating_add(1);
        let elem_infos = cache.arc_for(catalog, effect);
        let pose = FxPlayPose {
            origin: shot.origin_inches,
            axis: axis_from_angles_deg(shot.angles_deg),
            msec: msec_now.wrapping_add((shot.delay * 1000.0) as i32),
        };
        let result = spawn_oriented(host, make_play_request(catalog, effect, &elem_infos, pose));
        match stamp_play_lighting(host, catalog, world, result) {
            PlayResult::Held { .. } => census.held = census.held.saturating_add(1),
            PlayResult::Failed(e) => census.failed.push(format!("{}: {e:?}", effect.name)),
            PlayResult::PlayedReleased { .. } => {}
        }
    }
    drain_spawn_side_effects(host, catalog, cache, world);
    restamp_missing_packed_lighting(host, world);
    census
}

pub fn play_named_oriented_in_world(
    host: &mut FxSystemHost,
    catalog: &FxDefinitions,
    cache: &FxElemInfoCache,
    name: FxName<'_>,
    origin: [f32; 3],
    axis: [[f32; 3]; 3],
    world: Option<&dyn FxScene>,
) -> Option<PlayResult> {
    let pose = FxPlayPose {
        origin,
        axis,
        msec: host.msec_now,
    };
    dispatch_named_play(host, catalog, cache, name, pose, world, play_oriented)
}

pub fn spawn_named_oriented_in_world(
    host: &mut FxSystemHost,
    catalog: &FxDefinitions,
    cache: &FxElemInfoCache,
    name: FxName<'_>,
    pose: FxPlayPose,
    world: Option<&dyn FxScene>,
) -> Option<PlayResult> {
    dispatch_named_play(host, catalog, cache, name, pose, world, spawn_oriented)
}

pub fn play_named_oriented_at_msec(
    host: &mut FxSystemHost,
    catalog: &FxDefinitions,
    cache: &FxElemInfoCache,
    name: FxName<'_>,
    pose: FxPlayPose,
    world: Option<&dyn FxScene>,
) -> Option<PlayResult> {
    dispatch_named_play(host, catalog, cache, name, pose, world, play_oriented)
}

pub fn play_named_bolted_in_world(
    host: &mut FxSystemHost,
    catalog: &FxDefinitions,
    cache: &FxElemInfoCache,
    name: FxName<'_>,
    target: FxBoltTarget,
    world: Option<&dyn FxScene>,
) -> Option<PlayResult> {
    let pose = FxPlayPose {
        origin: target.orientation.origin,
        axis: target.orientation.axis,
        msec: host.msec_now,
    };
    dispatch_named_play(host, catalog, cache, name, pose, world, |host, req| {
        play_bolted(host, req, target)
    })
}

pub fn drain_spawn_runners(
    host: &mut FxSystemHost,
    catalog: &FxDefinitions,
    cache: &FxElemInfoCache,
    world: Option<&dyn FxScene>,
) {
    const MAX_DRAIN: usize = 256;
    let mut steps = 0;
    while !host.pending_runners.is_empty() && steps < MAX_DRAIN {
        steps += 1;
        for req in std::mem::take(&mut host.pending_runners) {
            let Some(edge) = catalog_lookup(catalog, req.catalog_index)
                .and_then(|parent| parent.elems.get(req.def_index as usize))
                .and_then(|elem| elem.runner_child_edge(req.random_seed))
            else {
                skip_runner(host, &req);
                continue;
            };
            if edge.is_absent() {
                continue;
            }
            let Some(child) = edge
                .bound_index()
                .and_then(|index| catalog.def_at(index))
                .filter(|d| !d.elems.is_empty())
            else {
                skip_runner(host, &req);
                continue;
            };
            let child_name = child.name.clone();
            let elem_infos = cache.arc_for(catalog, child);
            let prev = (host.spawn_mark_entity, host.spawn_products);
            host.spawn_mark_entity = req.mark_entity;
            host.spawn_products = req.products;
            let pose = FxPlayPose {
                origin: req.origin,
                axis: req.axis,
                msec: req.msec_begin,
            };
            let result = play_oriented(host, make_play_request(catalog, child, &elem_infos, pose));
            let _ = stamp_play_lighting(host, catalog, world, result);
            (host.spawn_mark_entity, host.spawn_products) = prev;
            host.last_runner_child = Some(child_name);
            host.last_runner_msec = Some(req.msec_begin);
            host.last_runner_rot_deg = req.rot_deg;
        }
    }
}

fn skip_runner(host: &mut FxSystemHost, req: &fx::PendingRunnerSpawn) {
    host.last_runner_parent = Some(req.parent_name.clone()).filter(|name| !name.is_empty());
    host.last_runner_elem = Some(req.def_index);
    diag::warn_once!(
        World,
        "elem {def_index} is Runner and the child FxEffectDef name is absent",
        def_index = req.def_index
    );
}

fn drain_spawn_side_effects(
    host: &mut FxSystemHost,
    catalog: &FxDefinitions,
    cache: &FxElemInfoCache,
    world: Option<&dyn FxScene>,
) {
    drain_spawn_runners(host, catalog, cache, world);
    drain_spawn_decals(host, catalog, world);
}

pub fn drain_spawn_decals(
    host: &mut FxSystemHost,
    catalog: &FxDefinitions,
    world: Option<&dyn FxScene>,
) {
    const MAX_DRAIN: usize = 256;
    let mut steps = 0;
    while !host.pending_decals.is_empty() && steps < MAX_DRAIN {
        steps += 1;
        for req in std::mem::take(&mut host.pending_decals) {
            record_spawn_decal(host, catalog, &req, world);
        }
    }
}

fn record_spawn_decal(
    host: &mut FxSystemHost,
    catalog: &FxDefinitions,
    req: &fx::PendingDecalSpawn,
    world: Option<&dyn FxScene>,
) {
    host.last_mark_alloc_slot = None;
    host.last_decal_parent = Some(req.parent_name.clone()).filter(|name| !name.is_empty());
    host.last_decal_elem = Some(req.def_index);
    host.last_decal_msec = Some(req.msec_begin);
    host.last_decal_origin = Some(req.origin);
    host.last_decal_axis = Some(req.axis);
    host.last_decal_bolt = Some(req.bolt);
    host.last_decal_mark_entity = req.mark_entity;
    host.last_decal_vis = None;
    host.last_decal_size0 = None;
    host.last_decal_rotation = None;
    host.last_decal_mat0_edge = None;
    host.last_decal_mat1_edge = None;
    host.last_decal_mat0 = None;
    host.last_decal_mat1 = None;
    host.last_decal_color = None;

    if let Some(elem) = catalog_lookup(catalog, req.catalog_index)
        .and_then(|parent| parent.elems.get(req.def_index as usize))
    {
        host.last_decal_vis =
            Some(fx_iw4::elem_visual_index(elem.view.visual_count, req.random_seed) as u8);
        host.last_decal_size0 = elem_size0(elem, 0.0, req.random_seed);
        host.last_decal_rotation = evaluate_rotation_total(
            elem.vis_samples.as_slice(),
            elem.view.vis_state_interval_count,
            0.0,
            req.random_seed,
            elem.view.initial_rotation,
            1.0,
        );
        host.last_decal_color = elem_color(elem, 0.0, req.random_seed)
            .map(|[r, g, b, a]| u32::from_le_bytes([b, g, r, a]));
        if let Some(visual) = elem.decal_mark_pair(req.random_seed) {
            host.last_decal_mat0_edge = visual.mark_edge_kind(0).map(str::to_owned);
            host.last_decal_mat1_edge = visual.mark_edge_kind(1).map(str::to_owned);
            host.last_decal_mat0 = visual.mark_bound_name(0).map(str::to_owned);
            host.last_decal_mat1 = visual.mark_bound_name(1).map(str::to_owned);
        }
    }

    let result = host.record_impact_mark_from_decal(req.bolt);
    if result.entered && world.is_none() {
        host.note_box_surfaces_skip();
    }
    if result.against_world || result.against_models {
        if let Some(scene) = world {
            scene.finish_impact_marks(
                host,
                req.def_index,
                result.against_world,
                result.against_models,
            );
        } else {
            if result.against_world {
                host.note_world_go_skip(req.def_index);
            }
            if result.against_models {
                host.note_models_go_skip(req.def_index);
            }
        }
    } else if result.entered
        && let Some(scene) = world
    {
        if scene.box_surfaces_prelude_ran(host) {
            host.note_box_surfaces_run();
        } else {
            host.note_box_surfaces_skip();
        }
    }
    if !result.entered {
        host.note_impact_mark_outer_skip(req.def_index);
    }
    host.push_mark_trace(&result);
}

pub fn catalog_lookup(catalog: &FxDefinitions, index: u16) -> Option<&OwnedFxEffectDef> {
    (index != FX_CATALOG_INDEX_NONE)
        .then(|| catalog.def_at(index as usize))
        .flatten()
}

fn catalog_index_of(catalog: &FxDefinitions, effect: &OwnedFxEffectDef) -> u16 {
    catalog
        .index_of(effect)
        .and_then(|i| u16::try_from(i).ok())
        .unwrap_or(FX_CATALOG_INDEX_NONE)
}

fn elem_motion(elem: &OwnedFxElemDef) -> FxElemMotion<'_> {
    FxElemMotion {
        velocity: fx_iw4::FxVelocityField {
            flags: elem.view.flags,
            local_samples: elem.vel_graph_local.as_slice(),
            world_samples: elem.vel_graph_world.as_slice(),
        },
        gravity_base: elem.view.gravity_base,
        gravity_amp: elem.view.gravity_amplitude,
    }
}

fn trace_world_hit(
    world: &CollisionScene,
    start: [f32; 3],
    end: [f32; 3],
    mins: [f32; 3],
    maxs: [f32; 3],
    mask: u32,
) -> FxElemTraceHit {
    let t = world.trace_world(start, end, mins, maxs, mask);
    FxElemTraceHit {
        complete: world.collision_complete(),
        fraction: t.fraction,
        normal: t.normal,
        startsolid: t.startsolid != 0,
        allsolid: t.allsolid != 0,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FxTraceQuery {
    vectors: [[u32; 3]; 4],
    mask: u32,
}

struct FxWorldTrace<'a> {
    world: &'a CollisionScene,
    last: Option<(FxTraceQuery, FxElemTraceHit)>,
}

impl<'a> FxWorldTrace<'a> {
    fn new(world: &'a CollisionScene) -> Self {
        Self { world, last: None }
    }

    fn trace(
        &mut self,
        start: [f32; 3],
        end: [f32; 3],
        mins: [f32; 3],
        maxs: [f32; 3],
        mask: u32,
    ) -> FxElemTraceHit {
        let query = FxTraceQuery {
            vectors: [start, end, mins, maxs].map(|v| v.map(f32::to_bits)),
            mask,
        };
        if let Some((cached, result)) = self.last
            && cached == query
        {
            return result;
        }
        let result = trace_world_hit(self.world, start, end, mins, maxs, mask);
        self.last = Some((query, result));
        result
    }
}

fn evaluate_elem_motion_with_trace(
    catalog: &FxDefinitions,
    q: FxElemMotionQuery<'_>,
    trace: Option<&mut dyn FnMut([f32; 3], [f32; 3], [f32; 3], [f32; 3], u32) -> FxElemTraceHit>,
) -> (Option<FxElemMotionResult>, Option<u8>) {
    let Some(elem) = catalog_lookup(catalog, q.catalog_index)
        .and_then(|effect| effect.elems.get(q.def_index as usize))
    else {
        return (None, None);
    };
    if fx_iw4::elem_skips_position_update(elem.view.elem_type, elem.view.flags) {
        let Some(trace) = trace else {
            return (None, Some(q.def_index));
        };
        let res = evaluate_elem_physics_motion(
            elem.view.flags,
            elem.view.use_item_clip != 0,
            elem.vel_graph_local.as_slice(),
            elem.vel_graph_world.as_slice(),
            q,
            trace,
        );
        return (Some(res), None);
    }
    if fx_iw4::elem_uses_collision(elem.view.flags) {
        let Some(trace) = trace else {
            return (None, Some(q.def_index));
        };
        let res = elem_motion(elem).collide(
            &FxElemCollision {
                reflection_base: elem.view.reflection_factor[0],
                reflection_amp: elem.view.reflection_factor[1],
                mins: elem.view.coll_mins,
                maxs: elem.view.coll_maxs,
                use_item_clip: elem.view.use_item_clip != 0,
                has_effect_on_impact: !elem.effect_on_impact.is_absent(),
                leaves_start_solid: elem.view.elem_type == FxElemType::Model as u8,
            },
            q,
            trace,
        );
        return (res, None);
    }
    (elem_motion(elem).evaluate(q), None)
}

struct CollideJobOut {
    handle: u16,
    result: Option<FxElemMotionResult>,
    gap: Option<u8>,
}

fn eval_pending_collide(
    catalog: &FxDefinitions,
    trace: Option<&mut FxWorldTrace<'_>>,
    job: &PendingCollide,
) -> CollideJobOut {
    let (result, gap) = match trace {
        Some(trace) => {
            let mut f = |s, e, mins, maxs, mask| trace.trace(s, e, mins, maxs, mask);
            evaluate_elem_motion_with_trace(catalog, job.query(), Some(&mut f))
        }
        None => evaluate_elem_motion_with_trace(catalog, job.query(), None),
    };
    CollideJobOut {
        handle: job.handle,
        result,
        gap,
    }
}

const COLLIDE_JOBS_PER_WORKER: usize = 16;

fn collide_worker_count(jobs: usize) -> usize {
    static THREADS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let threads = *THREADS.get_or_init(|| {
        std::thread::available_parallelism()
            .map(|n| n.get().saturating_sub(1).max(1))
            .unwrap_or(1)
    });
    threads.min(jobs / COLLIDE_JOBS_PER_WORKER).max(1)
}

fn run_collide_jobs(
    catalog: &FxDefinitions,
    clip_world: Option<&CollisionScene>,
    jobs: &[PendingCollide],
) -> (HashMap<u16, Option<FxElemMotionResult>>, Vec<u8>) {
    let workers = collide_worker_count(jobs.len());
    let eval_slice = |slice: &[PendingCollide]| {
        let mut trace = clip_world.map(FxWorldTrace::new);
        slice
            .iter()
            .map(|job| eval_pending_collide(catalog, trace.as_mut(), job))
            .collect::<Vec<_>>()
    };
    let outs = if workers <= 1 || jobs.len() == 1 {
        eval_slice(jobs)
    } else {
        let chunk_len = jobs.len().div_ceil(workers);
        frame::workers::compute_map(jobs.chunks(chunk_len).collect(), eval_slice)
            .into_iter()
            .flatten()
            .collect()
    };
    let mut map = HashMap::with_capacity(outs.len());
    let mut gaps = Vec::new();
    for out in outs {
        if let Some(def_index) = out.gap {
            gaps.push(def_index);
        }
        map.insert(out.handle, out.result);
    }
    (map, gaps)
}

pub fn tick_fx_non_dependent(
    host: &mut FxSystemHost,
    catalog: &FxDefinitions,
    cache: &FxElemInfoCache,
    msec: i32,
    camera_origin: [f32; 3],
    clip_world: Option<&CollisionScene>,
    world: Option<&dyn FxScene>,
) {
    host.set_msec_now(msec);
    host.advance_frame_stamp();
    tick_fx_pass(host, catalog, cache, camera_origin, clip_world, world, true)
}

pub fn tick_fx_remaining(
    host: &mut FxSystemHost,
    catalog: &FxDefinitions,
    cache: &FxElemInfoCache,
    msec: i32,
    camera_origin: [f32; 3],
    clip_world: Option<&CollisionScene>,
    world: Option<&dyn FxScene>,
) {
    host.set_msec_now(msec);
    tick_fx_pass(host, catalog, cache, camera_origin, clip_world, world, false)
}

struct CatalogUpdateHooks<'a> {
    catalog: &'a FxDefinitions,
    cache: &'a FxElemInfoCache,
    clip_world: Option<&'a CollisionScene>,
    collide_gap_indices: &'a RefCell<Vec<u8>>,
    emit_rand_gap_indices: &'a mut Vec<u8>,
}

impl fx::FxUpdateHooks for CatalogUpdateHooks<'_> {
    fn pending_loop(
        &mut self,
        sys: &mut FxSystemHost,
        slot: usize,
        prev: i32,
        now: i32,
        _def_name: &str,
    ) -> Option<i32> {
        let index = sys
            .effect_at(slot)
            .map_or(FX_CATALOG_INDEX_NONE, |e| e.catalog_index);
        let effect = catalog_lookup(self.catalog, index)?;
        let elems = self.cache.arc_for(self.catalog, effect);
        spawn_looping_partial(sys, slot, def_info(effect, &elems), prev, now);
        Some(effect.view.msec_looping_life)
    }

    fn motion(&mut self, q: FxElemMotionQuery<'_>) -> Option<FxElemMotionResult> {
        let (result, gap) = match self.clip_world {
            Some(world) => {
                let mut f = |s, e, mins, maxs, mask| trace_world_hit(world, s, e, mins, maxs, mask);
                evaluate_elem_motion_with_trace(self.catalog, q, Some(&mut f))
            }
            None => evaluate_elem_motion_with_trace(self.catalog, q, None),
        };
        if let Some(def_index) = gap {
            self.collide_gap_indices.borrow_mut().push(def_index);
        }
        result
    }

    fn emit(&mut self, q: fx::FxEmitQuery<'_>) -> Option<fx_iw4::FxEmitSchedule> {
        let elem = catalog_lookup(self.catalog, q.catalog_index)?
            .elems
            .get(q.def_index as usize)?;
        if elem.effect_emitted.is_absent() {
            return None;
        }
        let (base, max) = fx_iw4::emit_dist_range(
            elem.view.emit_dist[0],
            elem.view.emit_dist[1],
            elem.view.emit_dist_variance[0],
            elem.view.emit_dist_variance[1],
            q.elem_random_seed,
        );
        if elem.view.emit_dist_variance[1] != 0.0 {
            self.emit_rand_gap_indices.push(q.def_index);
        }
        Some(
            fx_iw4::FxEmitSegment {
                origin_begin: q.origin_begin,
                origin_end: q.origin_end,
                msec_begin: q.msec_update_begin,
                msec_end: q.msec_update_end,
            }
            .schedule(q.emit_residual, base, max, || 0.0),
        )
    }

    fn child(&mut self, sys: &mut FxSystemHost, req: fx::FxChildSpawnRequest<'_>) -> bool {
        let Some(elem) = catalog_lookup(self.catalog, req.catalog_index)
            .and_then(|parent| parent.elems.get(req.def_index as usize))
        else {
            return false;
        };
        let child_edge = match req.kind {
            FxChildKind::Impact => elem.effect_on_impact,
            FxChildKind::Death => elem.effect_on_death,
            FxChildKind::Emitted => elem.effect_emitted,
        };
        if child_edge.is_absent() {
            return true;
        }
        let Some(child) = child_edge
            .bound_index()
            .and_then(|index| self.catalog.def_at(index))
            .filter(|d| !d.elems.is_empty())
        else {
            return false;
        };
        let elems = self.cache.arc_for(self.catalog, child);
        let prev = (sys.spawn_products, sys.spawn_mark_entity);
        sys.spawn_products = req.products;
        sys.spawn_mark_entity = req.mark_entity;
        let pose = FxPlayPose {
            origin: req.origin,
            axis: req.axis,
            msec: req.msec,
        };
        let played = !matches!(
            spawn_impact_or_death_effect(
                sys,
                make_play_request(self.catalog, child, &elems, pose),
            ),
            PlayResult::Failed(_)
        );
        (sys.spawn_products, sys.spawn_mark_entity) = prev;
        played
    }

    fn spark_fill(&mut self, q: FxSparkFillQuery<'_>) -> Option<FxSparkFillVisual> {
        let elem = catalog_lookup(self.catalog, q.catalog_index)?
            .elems
            .get(q.def_index as usize)?;
        let size0 = elem_size0(elem, q.norm_time, q.elem_random_seed)?;
        Some(FxSparkFillVisual {
            size0,
            scale: elem_scale(elem, q.norm_time, q.elem_random_seed).unwrap_or(0.0),
            color_rgba: elem_color(elem, q.norm_time, q.elem_random_seed)
                .unwrap_or([255, 255, 255, 255]),
            spawn_angles: elem.view.spawn_angles,
            angular_velocity: elem.view.angular_velocity,
        })
    }

    fn fountain_trace(&mut self, start: [f32; 3], end: [f32; 3]) -> (f32, [f32; 3]) {
        let Some(world) = self.clip_world else {
            return (1.0, [0.0, 0.0, 1.0]);
        };
        let t = world.trace_world(
            start,
            end,
            fx_iw4::FX_SPARK_FOUNTAIN_TRACE_BOUNDS,
            fx_iw4::FX_SPARK_FOUNTAIN_TRACE_BOUNDS,
            fx_iw4::FX_SPARK_FOUNTAIN_TRACE_MASK,
        );
        (t.fraction, t.normal)
    }
}

impl fx::FxTrailUpdateHooks for CatalogUpdateHooks<'_> {
    fn trail_def(&mut self, index: u16, def_index: u8) -> Option<FxElemDefInfo> {
        let effect = catalog_lookup(self.catalog, index)?;
        self.cache
            .arc_for(self.catalog, effect)
            .get(def_index as usize)
            .copied()
    }

    fn trail_trace(
        &mut self,
        start: [f32; 3],
        end: [f32; 3],
        mins: [f32; 3],
        maxs: [f32; 3],
        mask: u32,
    ) -> Option<FxTrailCollideHit> {
        let t = self.clip_world?.trace_world(start, end, mins, maxs, mask);
        Some(FxTrailCollideHit {
            fraction: t.fraction,
            normal: t.normal,
            startsolid: t.startsolid != 0,
            allsolid: t.allsolid != 0,
        })
    }

    fn trail_vel_graphs(
        &mut self,
        index: u16,
        def_index: u8,
    ) -> (Vec<fx_iw4::FxElemVec3Range>, Vec<fx_iw4::FxElemVec3Range>) {
        catalog_lookup(self.catalog, index)
            .and_then(|effect| effect.elems.get(def_index as usize))
            .map(|elem| (elem.vel_graph_local.clone(), elem.vel_graph_world.clone()))
            .unwrap_or_default()
    }
}

fn tick_fx_pass(
    host: &mut FxSystemHost,
    catalog: &FxDefinitions,
    cache: &FxElemInfoCache,
    camera_origin: [f32; 3],
    clip_world: Option<&CollisionScene>,
    world: Option<&dyn FxScene>,
    non_bolted_only: bool,
) {
    let collide_gap_indices = RefCell::new(Vec::new());
    let mut emit_rand_gap_indices = Vec::new();
    {
        let mut hooks = CatalogUpdateHooks {
            catalog,
            cache,
            clip_world,
            collide_gap_indices: &collide_gap_indices,
            emit_rand_gap_indices: &mut emit_rand_gap_indices,
        };
        fx_update(host, non_bolted_only, camera_origin, &mut hooks, |jobs| {
            if jobs.is_empty() {
                return HashMap::new();
            }
            let (map, mut gaps) = run_collide_jobs(catalog, clip_world, jobs);
            collide_gap_indices.borrow_mut().append(&mut gaps);
            map
        });
    }
    for def_index in collide_gap_indices.into_inner() {
        diag::warn_once!(
            World,
            "elem {def_index} collides and no world clip was given"
        );
    }
    for def_index in emit_rand_gap_indices {
        diag::warn_once!(
            World,
            "elem {def_index} authored an unapplied spacing variance"
        );
    }
    drain_spawn_side_effects(host, catalog, cache, world);
}

struct CatalogDrawResolver<'a> {
    catalog: &'a FxDefinitions,
    cull: FxDrawCull<'a>,
    gaps: FxVertsGaps,
    vis_blocker_adds: RefCell<VisibilityBlockerAdds>,
    sprite_names: Option<(Arc<str>, Arc<str>)>,
}

impl<'a> CatalogDrawResolver<'a> {
    fn elem(&self, catalog_index: u16, def_index: u8) -> Option<&'a OwnedFxElemDef> {
        catalog_lookup(self.catalog, catalog_index)?.elems.get(def_index as usize)
    }

    fn culled(&self, flags: i32, origin: [f32; 3], radius: f32) -> bool {
        cull_elem_sphere(
            self.cull.elem_draw,
            self.cull.planes,
            self.cull.planes.len() as u32,
            flags,
            origin,
            radius,
        )
    }

    fn push_vis_blocker(&self, elem: &OwnedFxElemDef, origin: [f32; 3], size0: f32, alpha: u8) {
        self.vis_blocker_adds.borrow_mut().push((
            elem.view.flags,
            origin,
            size0,
            alpha,
            fx_iw4::FxDistanceFade {
                fade_in: elem.view.fade_in_range,
                fade_out: elem.view.fade_out_range,
            },
        ));
    }
}

impl fx::FxDrawResolver for CatalogDrawResolver<'_> {
    fn sprite(&mut self, ctx: FxDrawElemContext<'_>) -> Option<FxSpriteInstance> {
        let Some(effect) = catalog_lookup(self.catalog, ctx.catalog_index) else {
            self.gaps.no_def = self.gaps.no_def.saturating_add(1);
            return None;
        };
        let Some(elem) = effect.elems.get(ctx.def_index as usize) else {
            self.gaps.no_elem = self.gaps.no_elem.saturating_add(1);
            return None;
        };
        let Some((material_index, material_name)) = elem.primary_material() else {
            self.gaps.no_material_visual = self.gaps.no_material_visual.saturating_add(1);
            return None;
        };
        let Some(size0) = elem_size0(elem, ctx.norm_time, ctx.elem_random_seed) else {
            self.gaps.no_size0_sample = self.gaps.no_size0_sample.saturating_add(1);
            return None;
        };
        if size0 <= 0.0 {
            self.gaps.size0_not_positive = self.gaps.size0_not_positive.saturating_add(1);
            return None;
        }
        let size1 = if ctx.elem_type == 2 {
            let Some(s1) = elem_size1(elem, ctx.norm_time, ctx.elem_random_seed) else {
                self.gaps.no_size1_sample = self.gaps.no_size1_sample.saturating_add(1);
                return None;
            };
            if s1 <= 0.0 {
                self.gaps.size1_not_positive = self.gaps.size1_not_positive.saturating_add(1);
                return None;
            }
            s1
        } else {
            0.0
        };
        let color = elem_color(elem, ctx.norm_time, ctx.elem_random_seed)
            .unwrap_or([255, 255, 255, 255]);
        let vis_alpha = color[3];
        let color = apply_elem_lighting(
            color,
            elem.view.lighting_frac,
            ctx.packed_lighting,
            ctx.packed_lighting_src,
            ctx.def_index,
            &mut self.gaps,
        );
        let axis = if ctx.elem_type == 1 {
            get_elem_angles_axis(
                elem.view.spawn_angles,
                elem.view.angular_velocity,
                ctx.elem_random_seed,
                ctx.age_msec as f32,
                ctx.axis,
            )
        } else {
            ctx.axis
        };
        let vel_dir = if ctx.elem_type == 2 {
            vec3_normalize(elem_velocity_at(elem, &ctx))
        } else {
            [0.0; 3]
        };
        let rotation_rad =
            elem_rotation(elem, ctx.norm_time, ctx.elem_random_seed, ctx.life_msec as f32);
        let atlas = if elem.raw.len() >= FX_ELEM_ATLAS_OFF + FX_ELEM_ATLAS_SIZE {
            sprite_atlas_uv(
                &elem.raw[FX_ELEM_ATLAS_OFF..FX_ELEM_ATLAS_OFF + FX_ELEM_ATLAS_SIZE],
                ctx.elem_random_seed,
                ctx.sequence,
                ctx.age_msec,
                ctx.norm_time,
            )
        } else {
            fx_iw4::FxSpriteAtlasUv::FULL
        };
        self.push_vis_blocker(elem, ctx.origin, size0, vis_alpha);
        if !self.sprite_names.as_ref().is_some_and(|(def, material)| {
            def.as_ref() == ctx.def_name && material.as_ref() == material_name
        }) {
            self.sprite_names = Some((Arc::from(ctx.def_name), Arc::from(material_name)));
        }
        let (def_name, material_name) = self.sprite_names.as_ref().unwrap();
        Some(FxSpriteInstance {
            viewmodel: false,
            origin: ctx.origin,
            size0,
            size1,
            color_rgba: color,
            elem_type: ctx.elem_type,
            def_name: Arc::clone(def_name),
            catalog_index: ctx.catalog_index,
            def_index: ctx.def_index,
            material_name: Arc::clone(material_name),
            material_index: Some(material_index),
            axis,
            rotation_rad,
            vel_dir,
            atlas,
            flags: ctx.flags,
            lighting_sample: ctx.packed_lighting,
            lighting_frac: elem.view.lighting_frac,
            packed_lighting_src: ctx.packed_lighting_src,
        })
    }

    fn trail_def(&mut self, ctx: FxDrawTrailContext<'_>, def_index: u8) -> Option<FxTrailDrawDef> {
        let elem = self.elem(ctx.catalog_index, def_index)?;
        let trail = elem.trail_def.as_ref()?;
        if trail.verts.is_empty() || trail.inds.len() < 2 || trail.repeat_dist == 0 {
            return None;
        }
        let (material_index, material_name) = elem.primary_material()?;
        Some(FxTrailDrawDef {
            visual_count: elem.view.visual_count,
            flags: elem.view.flags,
            life_base: elem.view.life_span_msec_base,
            life_amp: elem.view.life_span_msec_amplitude,
            scroll_time_msec: trail.scroll_time_msec,
            repeat_dist: trail.repeat_dist,
            verts: trail.verts.clone(),
            inds: trail.inds.clone(),
            material_name: material_name.to_owned(),
            material_index: Some(material_index),
        })
    }

    fn trail_sample(&mut self, ctx: FxDrawTrailSampleContext<'_>) -> Option<FxTrailSampleVisual> {
        let elem = self.elem(ctx.catalog_index, ctx.def_index)?;
        let size0 = elem_size0(elem, ctx.norm_time, ctx.elem_random_seed)?;
        if size0 <= 0.0 {
            return None;
        }
        let size1 = elem_size1(elem, ctx.norm_time, ctx.elem_random_seed).unwrap_or(size0);
        let color = elem_color(elem, ctx.norm_time, ctx.elem_random_seed)
            .unwrap_or([255, 255, 255, 255]);
        let rotation =
            elem_rotation(elem, ctx.norm_time, ctx.elem_random_seed, ctx.life_msec as f32);
        self.push_vis_blocker(elem, ctx.sample_origin, size0, color[3]);
        Some(FxTrailSampleVisual {
            size: [size0, size1],
            color_rgba: color,
            rotation,
        })
    }

    fn spark_size1(&mut self, ctx: FxSparkDrawQuery<'_>) -> Option<f32> {
        let elem = self.elem(ctx.catalog_index, ctx.def_index)?;
        elem_size1(elem, ctx.norm_time, ctx.elem_random_seed).filter(|&s| s >= 0.0)
    }

    fn cloud(&mut self, ctx: FxDrawElemContext<'_>) -> Option<FxCloudInstance> {
        let elem = self.elem(ctx.catalog_index, ctx.def_index)?;
        let size0 = elem_size0(elem, ctx.norm_time, ctx.elem_random_seed)?;
        let size1 = elem_size1(elem, ctx.norm_time, ctx.elem_random_seed).unwrap_or(size0);
        let placement_scale = elem_scale(elem, ctx.norm_time, ctx.elem_random_seed)?;
        let shape = fx_iw4::FxCloudShape {
            size0,
            size1,
            placement_scale,
        };
        if self.culled(ctx.flags, ctx.origin, shape.cull_radius(ctx.cull_reach)) {
            return None;
        }
        let color = elem_color(elem, ctx.norm_time, ctx.elem_random_seed)
            .unwrap_or([255, 255, 255, 255]);
        Some(FxCloudInstance {
            def_name: ctx.def_name.to_owned(),
            catalog_index: ctx.catalog_index,
            def_index: ctx.def_index,
            cloud: build_cloud(
                ctx.origin,
                elem_clamped_axis(elem, &ctx),
                shape,
                color,
                ctx.flags,
                elem_velocity_at(elem, &ctx),
                ctx.age_msec as f32,
            ),
        })
    }

    fn light(&mut self, ctx: FxDrawElemContext<'_>) -> Option<FxElemLightInstance> {
        let elem = self.elem(ctx.catalog_index, ctx.def_index)?;
        let size0 = elem_size0(elem, ctx.norm_time, ctx.elem_random_seed)?;
        if size0 <= 0.0 {
            return None;
        }
        let scale = elem_scale(elem, ctx.norm_time, ctx.elem_random_seed)?;
        if self.culled(ctx.flags, ctx.origin, size0) {
            return None;
        }
        let color = elem_color(elem, ctx.norm_time, ctx.elem_random_seed)?;
        Some(FxElemLightInstance {
            def_name: ctx.def_name.to_owned(),
            def_index: ctx.def_index,
            is_spot: ctx.elem_type == FxElemType::SpotLight as u8,
            origin: ctx.origin,
            radius: size0,
            color_rgb: elem_light_color_rgb(color, scale),
            axis: elem_clamped_axis(elem, &ctx),
        })
    }

    fn model(&mut self, ctx: FxDrawElemContext<'_>) -> Option<FxModelInstance> {
        let elem = self.elem(ctx.catalog_index, ctx.def_index)?;
        let model_index = elem.model_edge(ctx.elem_random_seed)?.bound_index()?;
        let scale = elem_scale(elem, ctx.norm_time, ctx.elem_random_seed)?;
        if scale == 0.0 {
            return None;
        }
        let landed_piece = ctx.at_rest_fraction != FX_ELEM_AT_REST_NONE
            && fx_iw4::elem_skips_position_update(elem.view.elem_type, elem.view.flags);
        let rot_t = if landed_piece {
            msec_for_sampling_axis(ctx.at_rest_fraction, ctx.life_msec as f32)
                .min(ctx.age_msec as f32)
        } else {
            clamp_elem_rotation_time(
                ctx.age_msec as f32,
                ctx.life_msec as f32,
                ctx.at_rest_fraction,
            )
        };
        let mut axis = get_elem_angles_axis(
            elem.view.spawn_angles,
            elem.view.angular_velocity,
            ctx.elem_random_seed,
            rot_t,
            ctx.axis,
        );
        let mut origin = ctx.origin;
        if landed_piece && let Some(piece) = elem.phys_piece(ctx.elem_random_seed) {
            let (flat, lift) = piece.rest_pose(axis, scale);
            axis = flat;
            origin[2] += lift;
        }
        Some(FxModelInstance {
            def_name: ctx.def_name.to_owned(),
            def_index: ctx.def_index,
            model_index,
            elem_handle: ctx.elem_handle,
            origin,
            axis,
            scale,
            flags: ctx.flags,
        })
    }
}

pub fn build_fx_verts(
    host: &mut FxSystemHost,
    catalog: &FxDefinitions,
    cull: FxDrawCull<'_>,
    camera: [f32; 3],
    out: &mut FxGenerateVertsOut,
    visibility_blockers: &mut VisibilityBlockerAdds,
) -> FxVertsGaps {
    let mut resolver = CatalogDrawResolver {
        catalog,
        cull,
        gaps: FxVertsGaps::default(),
        vis_blocker_adds: RefCell::new(std::mem::take(visibility_blockers)),
        sprite_names: None,
    };
    generate_verts_with_trails_into(host, &mut resolver, camera, out);
    for (flags, origin, size0, alpha, fade) in resolver.vis_blocker_adds.get_mut().drain(..) {
        host.vis_blocker_read
            .add_prepared(flags, origin, size0, alpha, fade, camera);
    }
    *visibility_blockers = resolver.vis_blocker_adds.into_inner();
    resolver.gaps
}

pub(crate) fn owned_elem_infos(effect: &OwnedFxEffectDef) -> Vec<FxElemDefInfo> {
    effect
        .elems
        .iter()
        .map(|e| {
            let spark = e.spark_fountain_def;
            let trail = e.trail_def.as_ref();
            FxElemDefInfo {
                elem_type: e.view.elem_type,
                spawn_a: e.view.spawn_a,
                spawn_b: e.view.spawn_b,
                delay_base: e.view.spawn_delay_msec_base,
                delay_amp: e.view.spawn_delay_msec_amplitude,
                life_base: e.view.life_span_msec_base,
                life_amp: e.view.life_span_msec_amplitude,
                flags: e.view.flags,
                visual_count: e.view.visual_count,
                vis_state_interval_count: e.view.vis_state_interval_count,
                spawn_range_base: e.view.spawn_range_base,
                spawn_range_amp: e.view.spawn_range_amplitude,
                spawn_origin: e.view.spawn_origin,
                spawn_offset_radius_base: e.view.spawn_offset_radius_base,
                spawn_offset_radius_amp: e.view.spawn_offset_radius_amplitude,
                spawn_offset_height_base: e.view.spawn_offset_height_base,
                spawn_offset_height_amp: e.view.spawn_offset_height_amplitude,
                has_effect_on_impact: !e.effect_on_impact.is_absent(),
                has_effect_on_death: !e.effect_on_death.is_absent(),
                has_effect_emitted: !e.effect_emitted.is_absent(),
                sort_order: e.view.sort_order,
                spark_count: spark.map_or(0, |d| d.spark_count),
                spark_vel_min: spark.map_or(0.0, |d| d.vel_min),
                spark_vel_max: spark.map_or(0.0, |d| d.vel_max),
                spark_vel_cone_frac: spark.map_or(0.0, |d| d.vel_cone_frac),
                spark_gravity: spark.map_or(0.0, |d| d.gravity),
                spark_length: spark.map_or(0.0, |d| d.spark_length),
                spark_loop_time: spark.map_or(0.0, |d| d.loop_time),
                spark_boost_time: spark.map_or(0.0, |d| d.boost_time),
                spark_boost_factor: spark.map_or(0.0, |d| d.boost_factor),
                spark_bounce_frac: spark.map_or(0.0, |d| d.bounce_frac),
                spark_bounce_rand: spark.map_or(0.0, |d| d.bounce_rand),
                inv_split_dist: trail.map_or(0.0, |d| d.inv_split_dist),
                inv_split_arc_dist: trail.map_or(0.0, |d| d.inv_split_arc_dist),
                inv_split_time: trail.map_or(0.0, |d| d.inv_split_time),
                gravity_base: e.view.gravity_base,
                gravity_amp: e.view.gravity_amplitude,
                reflection_base: e.view.reflection_factor[0],
                reflection_amp: e.view.reflection_factor[1],
                coll_mins: e.view.coll_mins,
                coll_maxs: e.view.coll_maxs,
                use_item_clip: e.view.use_item_clip,
                spawn_angles: e.view.spawn_angles,
                angular_velocity: e.view.angular_velocity,
            }
        })
        .collect()
}

fn axis_from_angles_deg(angles_deg: [f32; 3]) -> [[f32; 3]; 3] {
    let (forward, _right, _up) = angle_vectors(angles_deg);
    axis_from_hit_normal(forward)
}
