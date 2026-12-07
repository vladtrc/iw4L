use super::shadow_encode::{
    ShadowPassInputs, StaticIndirect, clear_empty_shadowmap_sun_partition_zero,
    record_shadowmap_draws,
};
use super::{
    Arc, ArenaDirty, ArenaPack, BTreeMap, Buffer, ExactColourGeometry, ExactColourPipeline,
    ExactPipelineRegistry, ExactPrepare, ExactPrepareTarget, ExactShadowBindingCache,
    ExactTessBind, ExactTextureTable, ExtractedColourRefs, FrameProduct, FrameProductKind,
    GPU_SPAN_SPOT, GPU_SPAN_SUN, GpuConstantArena, HashMap, MaterialExecView, MaterialGenerationId,
    MaterialDrawExecutor, MaterialSlotRows, ModelIndexRingCopyRefuse, ModelIndexStream,
    NativeDevice, NativeQueue, PackedArenaUpdate, PackedCodeConstantLane, PackedCodeConstants,
    PassConstantBuffers, PrepareTextureTables, PreparedExactDraw, PublishedRenderFrame,
    RenderContext, RetainedDrawItem, RetainedDrawKind, ConstantBankIntern, RuntimeCodeSources,
    RuntimeShaderStage, RuntimeUploadedImageRegistry, SHADOWMAP_SPOT_COLOR_FORMAT,
    SHADOWMAP_SPOT_DEPTH_FORMAT, SHADOWMAP_SUN_COLOR_FORMAT, SHADOWMAP_SUN_DEPTH_FORMAT,
    SamplerTable, ShadowTextureTable, ShadowmapSpotGpu, ShadowmapSunGpu, SmodelRigidFlush,
    SunShadowPartition, TableEpoch, TechType, append_constant_span, coalesce_indexed_runs,
    draw_spot_shadow_map, draw_sun_shadow_map_forced, encode, ensure_shadowmap_spot_targets,
    ensure_shadowmap_sun_target, exec_tables, geometry, overlay_packed_code_on_banks,
    prepare_constant_bases, prim_args_from_world_flush, prim_args_u32_index_span,
    same_texture_slots, texture_table_layout,
};
use crate::drawsurf::ExtractedRenderFrameProducts;
use glam::prelude::{Mat4, Vec3};
use crate::resources::timing::RecordDiagnostics;
use wgpu::TextureView;

pub(super) fn open_shadow_table_epoch(
    binding_cache: &mut ExactShadowBindingCache,
    shadow_table: &mut ShadowTextureTable,
    scratch: &mut ShadowSubmitScratch,
    uploaded: &RuntimeUploadedImageRegistry,
    generation: MaterialGenerationId,
) {
    let epoch = TableEpoch {
        generation,
        replaced_revision: uploaded.replaced_revision(),
    };
    shadow_table.open_epoch(epoch);
    scratch.prepared_shadow_epoch = epoch;
    binding_cache.open_epoch(generation, uploaded.views_revision());
}

pub(super) struct ShadowArena<const N: usize> {
    generation: MaterialGenerationId,
    gpu: [GpuConstantArena; N],
}

impl<const N: usize> Default for ShadowArena<N> {
    fn default() -> Self {
        Self {
            generation: MaterialGenerationId::default(),
            gpu: std::array::from_fn(|_| GpuConstantArena::default()),
        }
    }
}

impl<const N: usize> ShadowArena<N> {
    pub(super) fn open_generation(&mut self, generation: MaterialGenerationId) {
        if self.generation != generation {
            self.generation = generation;
            for gpu in &mut self.gpu {
                gpu.bind_group = None;
            }
        }
    }
}

pub(super) type ShadowmapSunArena =
    ShadowArena<{ crate::drawsurf::SUN_SHADOW_PARTITION_COUNT as usize }>;

#[derive(Default)]
pub(super) struct ShadowmapSpotArena {
    arena: ShadowArena<1>,
    pack: ArenaPack,
}

impl ShadowmapSpotArena {
    pub(super) fn open_generation(&mut self, generation: MaterialGenerationId) {
        self.arena.open_generation(generation);
    }
}

#[derive(Default)]
struct ShadowExecScratch {
    executor: MaterialDrawExecutor,
    code_sources: RuntimeCodeSources,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ShadowCacheKey {
    generation: MaterialGenerationId,
    views_revision: u64,
    replaced_revision: u64,
    list_digest: u64,
    draw_count: usize,
    xmodel_topology: u64,
    xmodel_index_len: usize,
    extra: u64,
}

fn shadow_cache_key(
    kind: FrameProductKind,
    geometry: &ExactColourGeometry,
    uploaded: &RuntimeUploadedImageRegistry,
    products: &ExtractedRenderFrameProducts,
    extra: u64,
) -> Option<ShadowCacheKey> {
    let product = products.0.product(kind);
    let draw_count = if kind == FrameProductKind::SunShadow { product.sun_draw_count() } else { product.ordered_draws.len() };
    if draw_count == 0 {
        return None;
    }
    let mut extra = extra;
    if let Some(lod) = product.sun_lod.as_ref() {
        for word in [lod.revision, lod.scale_last.map_or(u64::MAX, |v| u64::from(v.to_bits())),
            lod.eye.is_some() as u64].into_iter().chain(
                lod.eye.into_iter().flatten().map(|v| u64::from(v.to_bits()))
            )
        {
            extra = (extra ^ word).wrapping_mul(0x100000001b3);
        }
    }
    Some(ShadowCacheKey {
        generation: geometry.generation,
        views_revision: uploaded.views_revision(),
        replaced_revision: uploaded.replaced_revision(),
        list_digest: product.list_digest,
        draw_count,
        xmodel_topology: geometry.xmodel.uploaded_topology,
        xmodel_index_len: geometry.xmodel.index.len(),
        extra,
    })
}

fn sun_frame_hash(extracted: ExtractedColourRefs<'_>) -> Option<u64> {
    let sun_frame = extracted.frame.sun_shadow.as_ref()?;
    let mut h: u64 = 0xcbf29ce484222325;
    for part in &sun_frame.partitions {
        for f in part.clip_from_world.to_cols_array().into_iter()
            .chain(part.clip_planes.as_slice().iter().flatten().copied())
        {
            h ^= u64::from(f.to_bits());
            h = h.wrapping_mul(0x100000001b3);
        }
        h ^= part.clip_planes.len() as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    Some(h)
}

#[derive(Default)]
pub(crate) struct ShadowSubmitScratch {
    sun_exec: ShadowExecScratch,
    spot_exec: ShadowExecScratch,
    sun_prepared: PreparedSunWork,
    spot_prepared: PreparedSpotWork,
    spot_cache: Vec<SpotShadowContent>,
    cached_sun: Option<(ShadowCacheKey, SunShadowSubmit)>,
    pending_sun_key: Option<ShadowCacheKey>,
    cached_spot: Option<(ShadowCacheKey, SpotShadowSubmit)>,
    pending_spot_key: Option<ShadowCacheKey>,
    pub(super) prepared_shadow_epoch: TableEpoch,
}

#[derive(Clone, Copy)]
struct ShadowFlush<'a> {
    kind: ShadowFlushKind,
    draw_start: u32,
    draw_count: u32,
    ring_epoch: u32,
    owner_draws: &'a [u32],
    draw_offset: usize,
}

#[derive(Clone, Copy)]
enum ShadowFlushKind {
    World,
    Smodel,
    XModel,
}

impl ShadowFlushKind {
    fn family(self) -> &'static str {
        match self {
            Self::World => "World",
            Self::Smodel => "Smodel",
            Self::XModel => "XModel",
        }
    }
}

fn shadow_draw_run_continues(prev: &PreparedExactDraw, next: &PreparedExactDraw) -> bool {
    prev.slice_world == next.slice_world
        && prev.aperture_world == next.aperture_world
        && prev.pipeline == next.pipeline
        && prev.port == next.port
        && prev.tess == next.tess
        && prev.ring_epoch == next.ring_epoch
        && same_texture_slots(prev, next)
        && prev.constant_base.is_some()
        && prev.constant_base == next.constant_base
        && prev.model_authored_bounds == next.model_authored_bounds
        && prev.model_lod == next.model_lod
        && (prev.depth_min, prev.depth_max) == (next.depth_min, next.depth_max)
        && prev.start.saturating_add(prev.count) == next.start
}

fn coalesce_shadow_draws(draws: &mut Vec<PreparedExactDraw>) {
    let live = coalesce_shadow_draws_prefix(draws);
    draws.truncate(live);
}

fn coalesce_shadow_draws_prefix(draws: &mut [PreparedExactDraw]) -> usize {
    coalesce_indexed_runs(draws, shadow_draw_run_continues, |prev, next| {
        prev.count = prev.count.saturating_add(next.count);
        prev.bsp_surf_count = prev.bsp_surf_count.saturating_add(next.bsp_surf_count);
        prev.cull_bounds = match (prev.cull_bounds, next.cull_bounds) {
            (Some((a, b)), Some((c, d))) => Some((
                std::array::from_fn(|i| a[i].min(c[i])),
                std::array::from_fn(|i| b[i].max(d[i])),
            )),
            _ => None,
        };
    })
}

fn shadow_flush_owner<'a>(
    draws: &'a [RetainedDrawItem],
    techs: &[TechType],
    draw_indices: &[u32],
    draw_offset: usize,
    kind: ShadowFlushKind,
) -> Result<(&'a RetainedDrawItem, TechType), String> {
    let missing = match kind {
        ShadowFlushKind::Smodel => "SmodelProvenanceMissing",
        ShadowFlushKind::XModel => "XModelDynamicProvenanceMissing",
        ShadowFlushKind::World => "WorldProvenanceMissing",
    };
    let Some(&draw_index) = draw_indices.first() else {
        return Err(format!("{missing}:EmptyOwners"));
    };
    for &owner in draw_indices {
        let index = (owner as usize).saturating_add(draw_offset);
        if owner == u32::MAX {
            return Err(format!("{missing}:MaterialRefused"));
        }
        if draws.get(index).is_none() {
            return Err(format!("{missing}:OwnerOutOfRange"));
        }
        if techs.get(index).is_none() {
            return Err(format!("{missing}:TechniqueOutOfRange"));
        }
    }
    let draw_index = (draw_index as usize).saturating_add(draw_offset);
    let Some(item) = draws.get(draw_index) else {
        return Err(format!("{missing}:OwnerOutOfRange"));
    };
    let matches_kind = matches!(
        (kind, &item.kind),
        (ShadowFlushKind::Smodel, RetainedDrawKind::Smodel { .. })
            | (ShadowFlushKind::XModel, RetainedDrawKind::XModel { .. })
            | (ShadowFlushKind::World, RetainedDrawKind::World { .. })
    );
    if !matches_kind {
        return Err(format!("{missing}:WrongKind"));
    }
    let Some(&tech) = techs.get(draw_index) else {
        return Err("NoListTech".into());
    };
    Ok((item, tech))
}

fn shadow_flush_world_from_local(kind: &RetainedDrawKind) -> Mat4 {
    match *kind {
        RetainedDrawKind::Smodel {
            stream: Some(lighting_iw4::SmodelSurfPath::Skinned),
            ..
        } => Mat4::IDENTITY,
        RetainedDrawKind::World {
            world_from_local, ..
        }
        | RetainedDrawKind::Smodel {
            world_from_local, ..
        }
        | RetainedDrawKind::XModel {
            world_from_local, ..
        } => world_from_local,
        _ => Mat4::IDENTITY,
    }
}

fn emit_local_rigid_shadow_flush(
    source_indices: &[u32],
    hit_start: u32,
    hit_count: u32,
    stream: &mut ModelIndexStream,
    family: &'static str,
) -> Result<(u32, u32, u32), String> {
    if hit_count == 0 {
        return Err(format!("{family}DynamicFlushEmpty"));
    }
    if !hit_count.is_multiple_of(3) {
        return Err(format!("{family}DynamicIndexCountNotTriangles"));
    }
    let start = hit_start as usize;
    let end = start.saturating_add(hit_count as usize);
    let indices = source_indices
        .get(start..end)
        .ok_or_else(|| format!("{family}DynamicIndexSourceMissing"))?;
    let (epoch, append) =
        stream
            .append_indices(indices)
            .map_err(|ModelIndexRingCopyRefuse::ExceedsCapacity| {
                format!("{family}RingExceedsCapacity")
            })?;
    Ok((epoch, append.base_index, hit_count))
}

#[derive(Clone)]
struct ShadowFlushGpu {
    draws: Vec<PreparedExactDraw>,
    world_from_local: Mat4,
    pass_code: Vec<PackedCodeConstants>,
}

fn same_static_shadow_owner(
    a: Option<&RetainedDrawItem>,
    b: Option<&RetainedDrawItem>,
    world: bool,
) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return a.is_none() && b.is_none();
    };
    if a.key != b.key || a.surface_samplers != b.surface_samplers {
        return false;
    }
    match (&a.kind, &b.kind, world) {
        (
            RetainedDrawKind::World {
                surf: s0,
                run: r0,
                run_off: ro0,
                bsp_kind: bk0,
                bsp_run_first: bf0,
                setup_key_changed: sk0,
                world_from_local: w0,
                brush_model: bm0,
            },
            RetainedDrawKind::World {
                surf: s1,
                run: r1,
                run_off: ro1,
                bsp_kind: bk1,
                bsp_run_first: bf1,
                setup_key_changed: sk1,
                world_from_local: w1,
                brush_model: bm1,
            },
            true,
        ) => {
            s0 == s1
                && r0 == r1
                && ro0 == ro1
                && bk0 == bk1
                && bf0 == bf1
                && sk0 == sk1
                && overlay_world_key(*w0) == overlay_world_key(*w1)
                && bm0 == bm1
        }
        (
            RetainedDrawKind::Smodel {
                surface: s0,
                material: m0,
                world_from_local: w0,
                lighting_handle: l0,
                packed_lighting: p0,
                placement: pl0,
                lod: lod0,
                lod_surfaces: None,
                visibility_slot: v0,
                owner_world_from_local: ow0,
                stream: st0,
            },
            RetainedDrawKind::Smodel {
                surface: s1,
                material: m1,
                world_from_local: w1,
                lighting_handle: l1,
                packed_lighting: p1,
                placement: pl1,
                lod: lod1,
                lod_surfaces: None,
                visibility_slot: v1,
                owner_world_from_local: ow1,
                stream: st1,
            },
            false,
        ) => {
            s0 == s1
                && m0 == m1
                && overlay_world_key(*w0) == overlay_world_key(*w1)
                && l0 == l1
                && p0 == p1
                && pl0 == pl1
                && lod0 == lod1
                && v0 == v1
                && overlay_world_key(*ow0) == overlay_world_key(*ow1)
                && st0 == st1
        }
        _ => false,
    }
}

fn filter_static_owner(item: &RetainedDrawItem, world: bool) -> Option<RetainedDrawItem> {
    let matches = if world {
        matches!(item.kind, RetainedDrawKind::World { .. })
    } else {
        matches!(item.kind, RetainedDrawKind::Smodel { .. })
    };
    matches.then_some(*item)
}

fn static_shadow_owners_answer(
    retained: &[Option<RetainedDrawItem>],
    draws: &[RetainedDrawItem],
    draw_indices: &[u32],
    world: bool,
) -> bool {
    retained.len() == draw_indices.len()
        && retained.iter().zip(draw_indices).all(|(expected, &index)| {
            let current = draws
                .get(index as usize)
                .and_then(|item| filter_static_owner(item, world));
            same_static_shadow_owner(current.as_ref(), expected.as_ref(), world)
        })
}

fn replace_static_shadow_owners(
    retained: &mut Vec<Option<RetainedDrawItem>>,
    draws: &[RetainedDrawItem],
    draw_indices: &[u32],
    world: bool,
) {
    retained.clear();
    retained.extend(draw_indices.iter().map(|&index| {
        draws
            .get(index as usize)
            .and_then(|item| filter_static_owner(item, world))
    }));
}

#[derive(Default)]
pub(super) struct ResidentShadowStaticDraws {
    generation: Option<u64>,
    root_products: [Option<Arc<FrameProduct>>; 2],
    world_owners: [Vec<Option<RetainedDrawItem>>; 2],
    smodel_owners: [Vec<Option<RetainedDrawItem>>; 2],
    smodel_entries: [Vec<crate::contracts::ShadowModelSpan>; 2],
    commands: [ResidentSunCommands; 2],
}

impl ResidentShadowStaticDraws {
    fn needs_rebuild(
        &mut self,
        generation: u64,
        partition: usize,
        world_n: usize,
        smodel_n: usize,
        draws: &[RetainedDrawItem],
        packed: &crate::contracts::ShadowGeometryStreams,
        root: Option<&Arc<FrameProduct>>,
    ) -> bool {
        let i = partition.min(1);
        let generation_changed = self.generation != Some(generation);
        if generation_changed {
            self.generation = Some(generation);
            self.root_products = [None, None];
            self.world_owners = [Vec::new(), Vec::new()];
            self.smodel_owners = [Vec::new(), Vec::new()];
            self.smodel_entries = [Vec::new(), Vec::new()];
        }
        if let Some(root) = root {
            let plan = &self.commands[i];
            let changed = self.root_products[i].as_ref().is_none_or(|old| !Arc::ptr_eq(old, root))
                || plan.generation != Some(generation) || plan.incomplete;
            if changed {
                self.root_products[i] = Some(Arc::clone(root));
                self.world_owners[i].clear();
                self.smodel_owners[i].clear();
                self.smodel_entries[i].clear();
            }
            return changed;
        }
        let was_root = self.root_products[i].take().is_some();
        let world_changed = generation_changed || was_root
            || !static_shadow_owners_answer(
                &self.world_owners[i],
                draws,
                &packed.world_draw_indices,
                true,
            );
        let smodel_changed = generation_changed || was_root
            || self.smodel_entries[i] != packed.smodel
            || !static_shadow_owners_answer(
                &self.smodel_owners[i],
                draws,
                &packed.smodel_draw_indices,
                false,
            );
        if world_changed {
            replace_static_shadow_owners(
                &mut self.world_owners[i],
                draws,
                &packed.world_draw_indices,
                true,
            );
        }
        if smodel_changed {
            self.smodel_entries[i].clone_from(&packed.smodel);
            replace_static_shadow_owners(
                &mut self.smodel_owners[i],
                draws,
                &packed.smodel_draw_indices,
                false,
            );
        }
        let plan = &self.commands[i];
        world_changed || smodel_changed || plan.generation != Some(generation)
            || plan.world_n != world_n || plan.smodel_n != smodel_n || plan.incomplete
    }
}

#[derive(Clone, Copy)]
struct SunCodeSite {
    index: u16,
    byte_off: usize,
    first_row: usize,
    rows: usize,
}

struct SunArenaSlot {
    placement: u32,
    sites: Vec<SunCodeSite>,
}

#[derive(Default)]
struct ResidentSunCommands {
    material_slots: MaterialSlotRows,
    revision: u64,
    generation: Option<u64>,
    world_n: usize,
    smodel_n: usize,
    incomplete: bool,
    world_draws: Vec<PreparedExactDraw>,
    smodel_draws: Vec<PreparedExactDraw>,
    slots: Vec<SunArenaSlot>,
    placements: Vec<Mat4>,
    placement_index: HashMap<[u32; 16], u32>,
    placement_wvp: Vec<[[u32; 4]; 4]>,
    bytes: Vec<u8>,
    dirty: Vec<ArenaDirty>,
    resident_slots: usize,
    resident_placements: usize,
    resident_bytes: usize,
    refused: u32,
}

impl ResidentSunCommands {
    fn rebuild(
        &mut self,
        generation: u64,
        world: &[ShadowFlushGpu],
        smodel: &[ShadowFlushGpu],
    ) {
        self.generation = Some(generation);
        self.revision = self.revision.wrapping_add(1);
        self.slots.clear();
        self.placements.clear();
        self.placement_index.clear();
        self.bytes.clear();
        self.refused = 0;
        let mut seen = HashMap::default();
        let mut world_draws = Vec::new();
        let mut smodel_draws = Vec::new();
        for flush in world {
            self.push_flush(flush, &mut seen, &mut world_draws);
        }
        for flush in smodel {
            self.push_flush(flush, &mut seen, &mut smodel_draws);
        }
        // Sun world commands retain one cullable surface owner per row.
        coalesce_shadow_draws(&mut smodel_draws);
        self.world_draws = world_draws;
        self.smodel_draws = smodel_draws;
        self.resident_slots = self.slots.len();
        self.resident_placements = self.placements.len();
        self.resident_bytes = self.bytes.len();
    }

    fn open_frame(&mut self) {
        self.slots.truncate(self.resident_slots);
        self.placements.truncate(self.resident_placements);
        let resident = u32::try_from(self.resident_placements).unwrap_or(u32::MAX);
        self.placement_index.retain(|_, index| *index < resident);
        self.bytes.truncate(self.resident_bytes);
        self.dirty.clear();
    }

    fn placement_for(&mut self, world_key: [u32; 16], world_from_local: Mat4) -> u32 {
        if let Some(&index) = self.placement_index.get(&world_key) {
            return index;
        }
        let index = u32::try_from(self.placements.len()).expect("sun placement index fits u32");
        self.placements.push(world_from_local);
        self.placement_index.insert(world_key, index);
        index
    }

    fn push_flush(
        &mut self,
        flush: &ShadowFlushGpu,
        seen: &mut HashMap<(usize, usize, [u32; 16]), u32>,
        out: &mut Vec<PreparedExactDraw>,
    ) {
        let world_key = overlay_world_key(flush.world_from_local);
        for (draw, code) in flush.draws.iter().zip(flush.pass_code.iter()) {
            let Some(constants) = draw.constants.as_ref() else {
                out.push(draw.clone());
                continue;
            };
            let key = (
                Arc::as_ptr(constants) as usize,
                Arc::as_ptr(&draw.texture_slots).cast::<u32>() as usize,
                world_key,
            );
            let base = match seen.get(&key) {
                Some(&base) => base,
                None => {
                    let vertex_off = self.bytes.len();
                    let pixel_off = vertex_off + std::mem::size_of_val(constants.vertex.as_slice());
                    let Some(sites) = sun_code_sites(code, constants, vertex_off, pixel_off) else {
                        self.refused = self.refused.saturating_add(1);
                        continue;
                    };
                    let base =
                        u32::try_from(vertex_off / 16).expect("sun constant arena row fits u32");
                    let material_base = self.material_slots.intern(&draw.texture_slots);
                    append_constant_span(&mut self.bytes, constants, material_base);
                    self.dirty.push((vertex_off, self.bytes.len()));
                    let placement = self.placement_for(world_key, flush.world_from_local);
                    self.slots.push(SunArenaSlot { placement, sites });
                    seen.insert(key, base);
                    base
                }
            };
            let mut packed = draw.clone();
            packed.constants = None;
            packed.constant_base = Some(base);
            out.push(packed);
        }
    }

    fn push_dynamic_flushes(&mut self, flushes: &[ShadowFlushGpu]) -> Vec<PreparedExactDraw> {
        let mut draws = Vec::with_capacity(flushes.len());
        let mut seen = HashMap::default();
        for flush in flushes {
            self.push_flush(flush, &mut seen, &mut draws);
        }
        coalesce_shadow_draws(&mut draws);
        draws
    }

    fn patch_sun_registers(&mut self, partition: &SunShadowPartition, view_origin: Vec3) {
        let projection = crate::drawsurf::code_transpose_matrix_row4(partition.projection);
        // Retained banks outlive eye translation, so both sides of the
        // camera-relative matrix product must use the current eye.
        let view_projection = crate::drawsurf::code_transpose_matrix_row4(
            crate::contracts::code_math::camera_relative_view_projection(
                partition.clip_from_world,
                view_origin,
            ),
        );
        let polygon_offset = [partition.polygon_offset.map(f32::to_bits)];
        let mut wvp = std::mem::take(&mut self.placement_wvp);
        wvp.clear();
        wvp.extend(self.placements.iter().map(|world_from_local| {
            crate::drawsurf::code_transpose_matrix_row4(
                partition.clip_from_world * *world_from_local,
            )
        }));
        let camera_from_world = Mat4::from_translation(-view_origin);
        for slot in &self.slots {
            let Some(world_from_local) = self.placements.get(slot.placement as usize) else {
                continue;
            };
            let world =
                crate::drawsurf::code_transpose_matrix_row4(camera_from_world * *world_from_local);
            let Some(placement_wvp) = wvp.get(slot.placement as usize) else {
                continue;
            };
            for site in &slot.sites {
                let rows: &[[u32; 4]] = match site.index {
                    crate::drawsurf::CODE_TRANSPOSE_WORLD_VIEW_PROJECTION0 => &placement_wvp[..],
                    crate::drawsurf::backend::overlay::CODE_TRANSPOSE_PROJECTION => &projection,
                    crate::drawsurf::backend::overlay::CODE_TRANSPOSE_VIEW_PROJECTION => {
                        &view_projection
                    }
                    crate::drawsurf::backend::overlay::CODE_TRANSPOSE_WORLD0 => &world,
                    crate::drawsurf::CODE_SHADOWMAP_POLYGON_OFFSET => &polygon_offset,
                    _ => continue,
                };
                let end = site.byte_off + site.rows * 16;
                let bytes = bytemuck::cast_slice(&rows[site.first_row..site.first_row + site.rows]);
                if self.bytes[site.byte_off..end] != *bytes {
                    self.bytes[site.byte_off..end].copy_from_slice(bytes);
                    self.dirty.push((site.byte_off, end));
                }
            }
        }
        self.placement_wvp = wvp;
    }
}

fn sun_code_sites(
    code: &PackedCodeConstants,
    constants: &PassConstantBuffers,
    vertex_off: usize,
    pixel_off: usize,
) -> Option<Vec<SunCodeSite>> {
    let mut sites = Vec::new();
    for lane in &code.lanes {
        let available_rows = match lane.index {
            crate::drawsurf::CODE_TRANSPOSE_WORLD_VIEW_PROJECTION0
            | crate::drawsurf::backend::overlay::CODE_TRANSPOSE_PROJECTION
            | crate::drawsurf::backend::overlay::CODE_TRANSPOSE_VIEW_PROJECTION
            | crate::drawsurf::backend::overlay::CODE_TRANSPOSE_WORLD0 => 4usize,
            crate::drawsurf::CODE_SHADOWMAP_POLYGON_OFFSET => 1usize,
            _ => continue,
        };
        let first_row = usize::from(lane.first_row);
        let rows = usize::from(lane.row_count);
        if first_row.checked_add(rows)? > available_rows {
            return None;
        }
        let (bank_len, base) = match lane.stage {
            RuntimeShaderStage::Vertex => (constants.vertex.len(), vertex_off),
            RuntimeShaderStage::Pixel => (constants.pixel.len(), pixel_off),
        };
        let first = usize::from(lane.destination);
        if first.checked_add(rows)? > bank_len {
            return None;
        }
        sites.push(SunCodeSite {
            index: lane.index,
            byte_off: base + first * 16,
            first_row,
            rows,
        });
    }
    Some(sites)
}

fn overlay_world_key(world_from_local: Mat4) -> [u32; 16] {
    world_from_local.to_cols_array().map(f32::to_bits)
}

type ShadowOverlayIntern = HashMap<(usize, u8, [u32; 16]), Arc<PassConstantBuffers>>;

fn overlay_shadow_draw_constants(
    draw: &PreparedExactDraw,
    overlay: &PackedCodeConstants,
    world_from_local: Mat4,
    overlay_i: u8,
    intern: &mut ShadowOverlayIntern,
) -> Result<PreparedExactDraw, ()> {
    let mut out = draw.clone();
    let Some(constants) = draw.constants.as_ref() else {
        return Ok(out);
    };
    let key = (
        Arc::as_ptr(constants) as usize,
        overlay_i,
        overlay_world_key(world_from_local),
    );
    let overlaid = if let Some(hit) = intern.get(&key) {
        Arc::clone(hit)
    } else {
        let mut banks = (**constants).clone();
        overlay_packed_code_on_banks(&mut banks.vertex, &mut banks.pixel, &overlay.lanes)
            .map_err(|_| ())?;
        let built = Arc::new(banks);
        intern.insert(key, Arc::clone(&built));
        built
    };
    out.constants = Some(overlaid);
    out.constant_base = None;
    Ok(out)
}

fn spot_overlay_lane(
    template: &PackedCodeConstantLane,
    rows: Vec<[u32; 4]>,
) -> PackedCodeConstantLane {
    PackedCodeConstantLane {
        stage: template.stage,
        destination: template.destination,
        index: template.index,
        first_row: 0,
        row_count: u8::try_from(rows.len()).unwrap_or(u8::MAX),
        rows: Arc::from(rows.into_boxed_slice()),
    }
}

fn shadowmap_spot_overlay(
    template: &PackedCodeConstants,
    parms: &lighting_iw4::SpotShadowViewParms,
    world_from_local: Mat4,
) -> PackedCodeConstants {
    let clip_from_world = Mat4::from_cols_array(&parms.view_projection)
        * Mat4::from_translation(-Vec3::from_array(parms.origin));
    let wvp = crate::drawsurf::code_transpose_matrix_rows(clip_from_world * world_from_local);
    let projection =
        crate::drawsurf::code_transpose_matrix_rows(Mat4::from_cols_array(&parms.projection));
    let lanes = template
        .lanes
        .iter()
        .filter_map(|lane| match lane.index {
            crate::drawsurf::CODE_TRANSPOSE_WORLD_VIEW_PROJECTION0 => {
                Some(spot_overlay_lane(lane, wvp.clone()))
            }
            crate::drawsurf::backend::overlay::CODE_TRANSPOSE_PROJECTION => {
                Some(spot_overlay_lane(lane, projection.clone()))
            }
            _ => None,
        })
        .collect();
    PackedCodeConstants::from_lanes(lanes)
}

impl ExactPrepare<'_> {
    fn prepare_shadow_flush_draws(
        &mut self,
        executor: &mut MaterialDrawExecutor,
        view: Option<MaterialExecView<'_>>,
        flush: ShadowFlush<'_>,
        product: &FrameProduct,
        target: ExactPrepareTarget,
    ) -> Result<ShadowFlushGpu, String> {
        let result: Result<ShadowFlushGpu, String> = (|| {
            if flush.draw_count == 0 {
                return Err("EmptyFlush".into());
            }
            let (item, tech) = shadow_flush_owner(
                &product.ordered_draws,
                &product.draw_tech,
                flush.owner_draws,
                flush.draw_offset,
                flush.kind,
            )?;
            let view = view.ok_or_else(|| "MaterialTablesMissing".to_string())?;

            executor
                .execute(view, item, tech)
                .map_err(|_| "ExecRefused".to_string())?;
            let execution = executor.execution();
            let mut prepared = Vec::new();
            self.slice_plane = match item.kind {
                RetainedDrawKind::XModel { portal_slice, .. } => portal_slice,
                _ => None,
            };
            self.prepare_ready_hit(
                item,
                executor,
                target,
                &mut None,
                super::ShadowProductDependencies::NONE,
                &mut prepared,
            )
            .map_err(|cause| format!("{cause:?}"))?;
            for draw in &mut prepared {
                if product.kind() != FrameProductKind::SunShadow {
                    draw.model_authored_bounds = None;
                    draw.model_lod = None;
                }
                if draw.tess != ExactTessBind::SmodelSkinned {
                    draw.start = flush.draw_start;
                    draw.count = flush.draw_count;
                    draw.ring_epoch = flush.ring_epoch;
                    if flush.owner_draws.len() != 1 {
                        draw.cull_bounds = None;
                    }
                }
            }
            Ok(ShadowFlushGpu {
                draws: prepared,
                world_from_local: shadow_flush_world_from_local(&item.kind),
                pass_code: execution.code_constants().to_vec(),
            })
        })();
        result.map_err(|cause| format!("{}:{cause}", flush.kind.family()))
    }
}

struct ShadowPassContext<'a, 'b> {
    prepare: ExactPrepare<'a>,
    executor: &'b mut MaterialDrawExecutor,
    view: Option<MaterialExecView<'b>>,
    product: &'a FrameProduct,
    target: ExactPrepareTarget,
    miss: u32,
    miss_rows: Option<BTreeMap<String, u32>>,
}

impl ShadowPassContext<'_, '_> {
    fn record_miss(&mut self, cause: impl Into<String>) {
        self.miss = self.miss.saturating_add(1);
        if let Some(rows) = self.miss_rows.as_mut() {
            *rows.entry(cause.into()).or_default() += 1;
        }
    }

    fn prepare_flush(&mut self, flush: ShadowFlush<'_>) -> Option<ShadowFlushGpu> {
        match self.prepare.prepare_shadow_flush_draws(
            self.executor,
            self.view,
            flush,
            self.product,
            self.target,
        ) {
            Ok(gpu) => Some(gpu),
            Err(cause) => {
                self.record_miss(cause);
                None
            }
        }
    }

    fn prepare_world_flushes(
        &mut self,
        world_flushes: impl IntoIterator<Item = crate::drawsurf::backend::TrianglesListFlush>,
        world_draw_indices: &[u32],
        world_index_count: usize,
        draw_offset: usize,
        out: &mut Vec<ShadowFlushGpu>,
    ) {
        for flush in world_flushes {
            let (start, count) = prim_args_u32_index_span(prim_args_from_world_flush(flush));
            let end = (start as usize).saturating_add(count as usize);
            if end > world_index_count {
                self.record_miss("WorldShadowSpanOutsideZoneIb");
                continue;
            }
            let owner_start = flush.entry_start as usize;
            let owner_end = owner_start.saturating_add(flush.entry_count as usize);
            let owners = world_draw_indices.get(owner_start..owner_end).unwrap_or(&[]);
            if let Some(gpu) = self.prepare_flush(ShadowFlush {
                kind: ShadowFlushKind::World,
                draw_start: start,
                draw_count: count,
                ring_epoch: 0,
                owner_draws: owners,
                draw_offset,
            }) {
                out.push(gpu);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_model_flushes(
        &mut self,
        kind: ShadowFlushKind,
        entries: &[crate::contracts::ShadowModelSpan],
        draw_indices: &[u32],
        source_indices: &[u32],
        draw_offset: usize,
        mut stream: Option<&mut ModelIndexStream>,
        out: &mut Vec<ShadowFlushGpu>,
    ) {
        for (owner, entry) in entries.iter().enumerate() {
            let span = if let Some(stream) = stream.as_deref_mut() {
                emit_local_rigid_shadow_flush(
                    source_indices,
                    entry.index_start,
                    entry.index_count,
                    stream,
                    kind.family(),
                )
            } else if draw_indices.get(owner).is_none() {
                Err("SunModelOwnerMissing".into())
            } else {
                sun_model_index_span(source_indices.len(), entry.index_start, entry.index_count)
            };
            let (ring_epoch, draw_start, draw_count) = match span {
                Ok(span) => span,
                Err(cause) => {
                    self.record_miss(cause);
                    continue;
                }
            };
            let owners = draw_indices.get(owner..owner + 1).unwrap_or(&[]);
            if let Some(gpu) = self.prepare_flush(ShadowFlush {
                kind,
                draw_start,
                draw_count,
                ring_epoch,
                owner_draws: owners,
                draw_offset,
            }) {
                out.push(gpu);
            }
        }
    }

    fn prepare_skinned_flushes(
        &mut self,
        flushes: &[SmodelRigidFlush],
        owner_indices: &[u32],
        draw_offset: usize,
        out: &mut Vec<ShadowFlushGpu>,
    ) {
        for flush in flushes {
            let owner_start = flush.entry_start as usize;
            let owner_end = owner_start.saturating_add(flush.entry_count as usize);
            let owners = owner_indices.get(owner_start..owner_end).unwrap_or(&[]);
            if let Some(gpu) = self.prepare_flush(ShadowFlush {
                kind: ShadowFlushKind::Smodel,
                draw_start: 0,
                draw_count: 1,
                ring_epoch: 0,
                owner_draws: owners,
                draw_offset,
            }) {
                out.push(gpu);
            }
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct SunShadowSubmit {
    pub(super) gpu: u32,
    pub(super) miss: u32,
}

#[derive(Clone, Default)]
pub(super) struct SpotShadowSubmit {
    pub(super) gpu: u32,
    pub(super) miss: u32,
    pub(super) slots: u32,
    pub(super) cache_hits: u32,
    pub(super) updates: u32,
    pub(super) cause: Option<String>,
}

struct PreparedSpotSlot {
    envelope: crate::drawsurf::backend::SpotShadowMapPass,
    color_view: TextureView,
    depth_view: TextureView,
    smodel_index_epochs: Vec<Buffer>,
    xmodel_index_epochs: Vec<Buffer>,
    draw_range: std::ops::Range<usize>,
    content: Option<SpotShadowContent>,
    cached_hit: bool,
}

#[derive(Default)]
struct PreparedSpotWork {
    early: Option<SpotShadowSubmit>,
    generation: MaterialGenerationId,
    clear_pipeline: Option<wgpu::RenderPipeline>,
    miss: u32,
    miss_rows: BTreeMap<String, u32>,
    all_prepared: Vec<PreparedExactDraw>,
    prepared_slots: Vec<PreparedSpotSlot>,
}

struct SpotShadowContent {
    input_hash: u64,
    light: u8,
    target: TextureView,
    viewport: crate::contracts::SunShadowViewport,
    generation: MaterialGenerationId,
    geometry: Arc<super::ExtractedStaticGeometry>,
    // Published stream versions deliberately over-invalidate on unrelated
    // animation; copying/sorting each light's vertex set cost more than the GPU work.
    xmodel_revision: Option<(u64, u64)>,
    skin_jobs: Vec<crate::contracts::skinning::PackedSkinJob>,
    image_revision: (u64, u64),
    smodel_indices: Vec<Vec<u32>>,
    xmodel_indices: Vec<Vec<u32>>,
    draws: Vec<PreparedExactDraw>,
}

fn viewports_overlap(
    a: crate::contracts::SunShadowViewport,
    b: crate::contracts::SunShadowViewport,
) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

fn same_spot_draw(a: &PreparedExactDraw, b: &PreparedExactDraw) -> bool {
    a.pipeline == b.pipeline
        && a.port == b.port
        && a.constants == b.constants
        && a.texture_slots == b.texture_slots
        && a.start == b.start
        && a.count == b.count
        && a.tess == b.tess
        && a.depth_min.to_bits() == b.depth_min.to_bits()
        && a.depth_max.to_bits() == b.depth_max.to_bits()
        && a.ring_epoch == b.ring_epoch
        && a.state == b.state
        && a.slice_world == b.slice_world
        && a.aperture_world == b.aperture_world
}

impl SpotShadowContent {
    fn same(&self, other: &Self) -> bool {
        let a = self.viewport;
        let b = other.viewport;
        self.light == other.light
            && self.target == other.target
            && [a.x, a.y, a.width, a.height] == [b.x, b.y, b.width, b.height]
            && self.generation == other.generation
            && Arc::ptr_eq(&self.geometry, &other.geometry)
            && self.xmodel_revision == other.xmodel_revision
            && self.image_revision == other.image_revision
            && self.smodel_indices == other.smodel_indices
            && self.xmodel_indices == other.xmodel_indices
            && self.skin_jobs.len() == other.skin_jobs.len()
            && self.skin_jobs.iter().zip(&other.skin_jobs).all(|(a, b)| {
                a.shape.id() == b.shape.id()
                    && a.bones == b.bones
                    && a.destination == b.destination
                    && a.offset.map(f32::to_bits) == b.offset.map(f32::to_bits)
                    && a.ranges.len() == b.ranges.len()
                    && a.ranges.iter().zip(b.ranges.iter()).all(|(a, b)| {
                        a.start == b.start && a.count == b.count && a.rigid == b.rigid
                    })
            })
            && self.draws.len() == other.draws.len()
            && self
                .draws
                .iter()
                .zip(&other.draws)
                .all(|(a, b)| same_spot_draw(a, b))
    }
}

struct PreparedSunPartition {
    pi: usize,
    clip: Mat4,
    authored_planes: crate::contracts::SunShadowClipPlanes,
    envelope: crate::drawsurf::backend::SunShadowPartitionPass,
    dynamic_draws: Vec<PreparedExactDraw>,
}

#[derive(Default)]
struct PreparedSunWork {
    early: Option<SunShadowSubmit>,
    color_view: Option<TextureView>,
    depth_view: Option<TextureView>,
    clear_partition_zero: bool,
    partitions: Vec<PreparedSunPartition>,
    miss: u32,
}

impl PreparedSunWork {
    fn done(submit: SunShadowSubmit) -> Self {
        Self {
            early: Some(submit),
            ..Self::default()
        }
    }
}

impl SunShadowSubmit {
    fn refused() -> Self {
        Self { gpu: 0, miss: 1 }
    }
}

fn sun_model_index_span(
    source_len: usize,
    start: u32,
    count: u32,
) -> Result<(u32, u32, u32), String> {
    if count == 0
        || !count.is_multiple_of(3)
        || (start as usize)
            .checked_add(count as usize)
            .is_none_or(|end| end > source_len)
    {
        return Err("SunModelIndexSourceMissing".into());
    }
    Ok((0, start, count))
}

pub(super) struct ShadowLane<'a> {
    pub frame: &'a PublishedRenderFrame,
    pub installed_ready: bool,
    pub geometry: &'a ExactColourGeometry,
    pub pipeline: &'a ExactColourPipeline,
    pub registry: &'a ExactPipelineRegistry,
    pub device: &'a NativeDevice,
    pub queue: &'a NativeQueue,
    pub uploaded: &'a RuntimeUploadedImageRegistry,
    pub binding_cache: &'a mut ExactShadowBindingCache,
    pub shadow_table: &'a mut ShadowTextureTable,
    pub shadow_arena: &'a mut ShadowmapSunArena,
    pub spot_arena: &'a mut ShadowmapSpotArena,
    pub static_draws: &'a mut ResidentShadowStaticDraws,
    pub shadowmap: &'a mut ShadowmapSunGpu,
    pub spotmap: &'a mut ShadowmapSpotGpu,
    pub scratch: &'a mut ShadowSubmitScratch,
}

type SharedShadowTextures = std::sync::RwLock<super::ShadowTextureState>;

struct ShadowPrepareInput<'a> {
    geometry: &'a ExactColourGeometry,
    pipeline: &'a ExactColourPipeline,
    registry: &'a ExactPipelineRegistry,
    device: &'a NativeDevice,
    queue: &'a NativeQueue,
    uploaded: &'a RuntimeUploadedImageRegistry,
    textures: &'a SharedShadowTextures,
}

impl<'a> ShadowPrepareInput<'a> {
    fn exact_prepare(
        &self,
        extracted: ExtractedColourRefs<'a>,
        sampler_table: &'a SamplerTable,
    ) -> ExactPrepare<'a> {
        ExactPrepare {
            portal_view: None,
            slice_plane: None,
            instance: 0,
            resident_constant_owner: None,
            slice_groups: Default::default(),
            extracted,
            geometry: self.geometry,
            pipeline_res: self.pipeline,
            registry: self.registry,
            device: self.device,
            uploaded: self.uploaded,
            spot_shadow_select: None,
            sampler_table,
            textures: PrepareTextureTables::Shadow {
                shared: self.textures,
            },
            arena: None,
            bank_intern: ConstantBankIntern::default(),
        }
    }

    fn prepare_shadowmap_spot(
        &self,
        products: &'a ExtractedRenderFrameProducts,
        extracted: ExtractedColourRefs<'a>,
        sampler_table: &'a SamplerTable,
        shadow_exec: &mut ShadowExecScratch,
        shadow_arena: &mut ShadowmapSpotArena,
        shadowmap: &mut ShadowmapSpotGpu,
        spot_cache: &[SpotShadowContent],
    ) -> PreparedSpotWork {
        let spot = products.0.product(FrameProductKind::SpotShadow);
        if spot.spot_slots.is_empty() {
            return PreparedSpotWork::default();
        }
        ensure_shadowmap_spot_targets(shadowmap, self.device);
        let mut slots: Vec<_> = spot.spot_slots.iter().collect();
        slots.sort_by_key(|slot| {
            (
                match slot.emitted.plan.render_target_id {
                    lighting_iw4::GFX_SPOT_SHADOW_RT_SMALL => 0u8,
                    lighting_iw4::GFX_SPOT_SHADOW_RT_LARGE => 1u8,
                    _ => 2u8,
                },
                slot.emitted.slot_index,
            )
        });

        shadow_exec.executor.begin_list();
        let view = exec_tables(extracted).map(|(catalog, prepared_table)| {
            MaterialExecView::camera(catalog, prepared_table, &extracted.frame.exec_frame)
        });
        let mut ctx = ShadowPassContext {
            prepare: self.exact_prepare(extracted, sampler_table),
            executor: &mut shadow_exec.executor,
            view,
            product: spot,
            target: ExactPrepareTarget {
                color: SHADOWMAP_SPOT_COLOR_FORMAT,
                samples: 1,
                depth: SHADOWMAP_SPOT_DEPTH_FORMAT,
                forward_z: true,
            },
            miss: 0,
            miss_rows: Some(BTreeMap::new()),
        };
        let mut overlay_intern = ShadowOverlayIntern::default();
        let mut all_prepared = Vec::new();
        let mut prepared_slots = Vec::new();
        let world_index_count = self.geometry.static_identity.world_index_count;

        for slot in slots {
            let miss_before = ctx.miss;
            let emitted = slot.emitted;
            let Some(view_parms) = emitted.view_parms.as_ref() else {
                ctx.record_miss("MissingSpotShadowViewParms");
                continue;
            };
            let envelope =
                draw_spot_shadow_map(emitted.slot_index, emitted.plan, Some(&slot.packed));
            let Some(work) = envelope.work.as_ref() else {
                ctx.record_miss("MissingSpotShadowWork");
                continue;
            };
            let Some(color_view) = shadowmap.color_view(envelope.render_target_id).cloned() else {
                ctx.record_miss("MissingSpotShadowColorTarget");
                continue;
            };
            let Some(depth_view) = shadowmap.depth_view(envelope.render_target_id).cloned() else {
                ctx.record_miss("MissingSpotShadowDepthTarget");
                continue;
            };
            // Receivers sample every emitted slot, so a slot whose casters all
            // compacted away still clears its tile to fully lit.
            let empty_work;
            let work = if spot.ordered_draws.is_empty() {
                empty_work = Default::default();
                &empty_work
            } else {
                work
            };
            let input_hash = spot_slot_input_hash(
                emitted,
                envelope.viewport,
                view_parms,
                extracted,
                self.uploaded,
                spot,
                work,
                &slot.packed,
            );
            let fast_cached = spot.code_sampler_mask == 0
                && slot.packed.xmodel.is_empty()
                && spot_cache.iter().any(|entry| {
                    entry.input_hash == input_hash
                        && entry.light == emitted.light_index
                        && entry.target == color_view
                        && entry.generation == extracted.frame.generation
                        && [
                            entry.viewport.x,
                            entry.viewport.y,
                            entry.viewport.width,
                            entry.viewport.height,
                        ] == [
                            envelope.viewport.x,
                            envelope.viewport.y,
                            envelope.viewport.width,
                            envelope.viewport.height,
                        ]
                });
            if fast_cached {
                prepared_slots.push(PreparedSpotSlot {
                    content: None,
                    cached_hit: true,
                    envelope,
                    color_view,
                    depth_view,
                    smodel_index_epochs: Vec::new(),
                    xmodel_index_epochs: Vec::new(),
                    draw_range: 0..0,
                });
                continue;
            }

            let mut flushes = Vec::<ShadowFlushGpu>::new();
            ctx.prepare_world_flushes(
                work.world_flushes.iter().copied(),
                &slot.packed.world_draw_indices,
                world_index_count,
                0,
                &mut flushes,
            );
            let mut xmodel_stream = ModelIndexStream::new();
            ctx.prepare_model_flushes(
                ShadowFlushKind::XModel,
                &slot.packed.xmodel,
                &slot.packed.xmodel_draw_indices,
                &extracted.frame.xmodel_indices,
                0,
                Some(&mut xmodel_stream),
                &mut flushes,
            );
            let xmodel_epochs = xmodel_stream.finish();
            let mut smodel_stream = ModelIndexStream::new();
            ctx.prepare_model_flushes(
                ShadowFlushKind::Smodel,
                &slot.packed.smodel,
                &slot.packed.smodel_draw_indices,
                extracted.world.static_geometry.smodel_indices.as_slice(),
                0,
                Some(&mut smodel_stream),
                &mut flushes,
            );
            let smodel_epochs = smodel_stream.finish();
            ctx.prepare_skinned_flushes(
                &work.smodel_skinned_flushes,
                &slot.packed.smodel_skinned_draw_indices,
                0,
                &mut flushes,
            );

            let start = all_prepared.len();
            let clip = Mat4::from_cols_array(&view_parms.view_projection)
                * Mat4::from_translation(-Vec3::from_array(view_parms.origin));
            let slot_byte = u8::try_from(emitted.slot_index).unwrap_or(u8::MAX);
            for flush in &flushes {
                for (draw, code) in flush.draws.iter().zip(&flush.pass_code) {
                    let overlay = shadowmap_spot_overlay(code, view_parms, flush.world_from_local);
                    match overlay_shadow_draw_constants(
                        draw,
                        &overlay,
                        flush.world_from_local,
                        slot_byte,
                        &mut overlay_intern,
                    ) {
                        Ok(mut draw) => {
                            prepare_shadow_slice(
                                &mut draw,
                                clip,
                                self.device,
                                &mut ctx.prepare.slice_groups,
                            );
                            all_prepared.push(draw);
                        }
                        Err(()) => ctx.record_miss("SpotOverlayRefused"),
                    }
                }
            }
            let end = all_prepared.len();
            let smodel_index_epochs = shadowmap.upload_smodel_index_epochs(
                emitted.slot_index,
                self.device,
                self.queue,
                &smodel_epochs,
            );
            let xmodel_index_epochs = shadowmap.upload_xmodel_index_epochs(
                emitted.slot_index,
                self.device,
                self.queue,
                &xmodel_epochs,
            );
            let draws = &all_prepared[start..end];
            let has_xmodel = draws.iter().any(|draw| draw.tess == ExactTessBind::XModel);
            let content = (ctx.miss == miss_before
                && spot.code_sampler_mask == 0
                && !(has_xmodel && extracted.frame.skin_refused)
                && draws.iter().all(|draw| {
                    !draw.shadow_dependencies.spot
                        && !draw.shadow_dependencies.sun
                        && !draw.after_scene_resolve
                }))
            .then(|| SpotShadowContent {
                input_hash,
                light: emitted.light_index,
                target: color_view.clone(),
                viewport: envelope.viewport,
                generation: extracted.frame.generation,
                geometry: Arc::clone(&extracted.world.static_geometry),
                xmodel_revision: has_xmodel.then_some((
                    extracted.frame.xmodel_revision,
                    extracted.frame.xmodel_topology_revision,
                )),
                skin_jobs: if has_xmodel {
                    extracted.frame.skin_jobs.clone()
                } else {
                    Vec::new()
                },
                image_revision: (
                    self.uploaded.views_revision(),
                    self.uploaded.replaced_revision(),
                ),
                smodel_indices: smodel_epochs,
                xmodel_indices: xmodel_epochs,
                draws: draws.to_vec(),
            });
            prepared_slots.push(PreparedSpotSlot {
                content,
                cached_hit: false,
                envelope,
                color_view,
                depth_view,
                smodel_index_epochs,
                xmodel_index_epochs,
                draw_range: start..end,
            });
        }
        let miss = ctx.miss;
        let miss_rows = ctx.miss_rows.take().unwrap_or_default();
        drop(ctx);

        if !all_prepared.is_empty() {
            let ShadowmapSpotArena { arena, pack } = shadow_arena;
            pack.begin_list();
            let layout = prepare_constant_bases(&mut all_prepared, pack, self.pipeline);
            pack.upload(
                &mut arena.gpu[0],
                layout,
                self.registry,
                self.device,
                self.queue,
                "iw4_shadowmap_spot_vs_arena",
            );
        }
        PreparedSpotWork {
            early: None,
            generation: extracted.frame.generation,
            clear_pipeline: shadowmap.clear_pipeline().cloned(),
            miss,
            miss_rows,
            all_prepared,
            prepared_slots,
        }
    }

    fn prepare_shadowmap_sun(
        &self,
        products: &'a ExtractedRenderFrameProducts,
        extracted: ExtractedColourRefs<'a>,
        sampler_table: &'a SamplerTable,
        shadow_exec: &mut ShadowExecScratch,
        shadow_arena: &mut ShadowmapSunArena,
        shadowmap: &mut ShadowmapSunGpu,
        static_draws: &mut ResidentShadowStaticDraws,
    ) -> PreparedSunWork {
        let sun = products.0.product(FrameProductKind::SunShadow);
        if sun.sun_draw_count() == 0 {
            return PreparedSunWork::done(SunShadowSubmit::default());
        }
        let Some(sun_packed) = sun.sun_packed.as_ref() else {
            return PreparedSunWork::done(SunShadowSubmit::default());
        };
        let root = sun.sun_static.as_ref();
        let static_product = root.map_or(sun, |root| root.as_ref());
        let (color_view, _) = ensure_shadowmap_sun_target(shadowmap, self.device);
        let Some(color_view) = color_view else {
            return PreparedSunWork::done(SunShadowSubmit::refused());
        };
        let Some(depth_view) = shadowmap.depth_view().cloned() else {
            return PreparedSunWork::done(SunShadowSubmit::refused());
        };
        if draw_sun_shadow_map_forced(0).is_none()
            || texture_table_layout(self.pipeline).is_none()
        {
            return PreparedSunWork::done(SunShadowSubmit::refused());
        }
        let generation = extracted.world.generation.get();

        shadow_exec.executor.begin_list();
        shadow_exec
            .code_sources
            .clone_from(&extracted.frame.exec_frame.code_sources);
        if let Some(sun_frame) = extracted.frame.sun_shadow.as_ref() {
            shadow_exec.code_sources.set_constant(
                crate::drawsurf::CODE_TRANSPOSE_WORLD_VIEW_PROJECTION0,
                crate::drawsurf::code_transpose_matrix_rows(
                    sun_frame.partitions[0].clip_from_world,
                ),
            );
        }
        let view = extracted.frame.sun_shadow.as_ref().and_then(|sun_frame| {
            let (catalog, prepared_table) = exec_tables(extracted)?;
            Some(MaterialExecView::shadow_partition(
                catalog,
                prepared_table,
                &extracted.frame.exec_frame,
                sun_frame.partitions[0].clip_from_world,
                sun_frame.partitions[0].view,
                &shadow_exec.code_sources,
            ))
        });
        let mut ctx = ShadowPassContext {
            prepare: self.exact_prepare(extracted, sampler_table),
            executor: &mut shadow_exec.executor,
            view,
            product: sun,
            target: ExactPrepareTarget {
                color: SHADOWMAP_SUN_COLOR_FORMAT,
                samples: 1,
                depth: SHADOWMAP_SUN_DEPTH_FORMAT,
                forward_z: true,
            },
            miss: 0,
            miss_rows: None,
        };
        let mut clear_partition_zero = false;
        let mut partitions = Vec::new();
        let near_n = sun.sun_near_n.min(sun.ordered_draws.len());
        let world_index_count = self.geometry.static_identity.world_index_count;

        for partition in 0..crate::drawsurf::SUN_SHADOW_PARTITION_COUNT {
            let pi = partition as usize;
            let draws = if pi == 0 {
                &sun.ordered_draws[..near_n]
            } else {
                &sun.ordered_draws[near_n..]
            };
            if draws.is_empty() && root.is_none_or(|root| root.ordered_draws.is_empty()) {
                if pi == 0 {
                    clear_partition_zero = true;
                }
                continue;
            }
            let packed = &sun_packed[pi];
            let static_packed = if root.is_some() {
                &static_product.sun_packed.as_ref().expect("resident static geometry")[0]
            } else { packed };
            let static_draw_rows = if root.is_some() { static_product.ordered_draws.as_slice() } else { draws };
            let draw_offset = if pi == 0 { 0 } else { near_n };
            let static_offset = if root.is_some() { 0 } else { draw_offset };
            let Some(envelope) = draw_sun_shadow_map_forced(partition) else {
                continue;
            };
            let rebuild = static_draws.needs_rebuild(
                generation,
                pi,
                static_packed.world.len(),
                static_packed.smodel.len(),
                static_draw_rows,
                static_packed,
                root,
            );
            let plan = &mut static_draws.commands[pi];
            plan.open_frame();
            if rebuild {
                ctx.product = static_product;
                let miss_before = ctx.miss;
                let mut world = Vec::with_capacity(static_packed.world.len());
                let mut smodel = Vec::with_capacity(static_packed.smodel.len());
                ctx.prepare_world_flushes(
                    static_packed.world.iter().enumerate().map(|(i, span)| crate::drawsurf::backend::TrianglesListFlush {
                        vertex_count: span.vertex_count,
                        base_index: span.base_index,
                        tri_count: span.tri_count,
                        rebind_streams: true,
                        first_vertex: span.first_vertex,
                        entry_start: i as u32,
                        entry_count: 1,
                    }),
                    &static_packed.world_draw_indices,
                    world_index_count, static_offset, &mut world,
                );
                ctx.prepare_model_flushes(
                    ShadowFlushKind::Smodel, &static_packed.smodel, &static_packed.smodel_draw_indices,
                    extracted.world.static_geometry.smodel_indices.as_slice(),
                    static_offset, None, &mut smodel,
                );
                plan.rebuild(generation, &world, &smodel);
                plan.world_n = static_packed.world.len();
                plan.smodel_n = static_packed.smodel.len();
                plan.incomplete = ctx.miss != miss_before;
            }
            ctx.product = sun;
            // A resident root owns all immutable world/smodel rows. Any
            // partition-local world rows are moving brush instances and
            // belong to the same dynamic arena as the other model streams.
            let mut dynamic_gpu = Vec::new();
            if root.is_some() {
                ctx.prepare_world_flushes(
                    packed.world.iter().enumerate().map(|(i, span)| crate::drawsurf::backend::TrianglesListFlush {
                        vertex_count: span.vertex_count,
                        base_index: span.base_index,
                        tri_count: span.tri_count,
                        rebind_streams: true,
                        first_vertex: span.first_vertex,
                        entry_start: i as u32,
                        entry_count: 1,
                    }),
                    &packed.world_draw_indices,
                    world_index_count, draw_offset, &mut dynamic_gpu,
                );
                ctx.prepare_model_flushes(
                    ShadowFlushKind::Smodel, &packed.smodel, &packed.smodel_draw_indices,
                    extracted.world.static_geometry.smodel_indices.as_slice(),
                    draw_offset, None, &mut dynamic_gpu,
                );
            }
            ctx.prepare_model_flushes(
                ShadowFlushKind::XModel,
                &packed.xmodel,
                &packed.xmodel_draw_indices,
                &extracted.frame.xmodel_indices,
                draw_offset,
                None,
                &mut dynamic_gpu,
            );
            ctx.prepare_skinned_flushes(
                &crate::drawsurf::backend::work::group_shadow_skinned(&packed.smodel_skinned),
                &packed.smodel_skinned_draw_indices,
                draw_offset,
                &mut dynamic_gpu,
            );

            ctx.miss = ctx.miss.saturating_add(plan.refused);
            let refused_before = plan.refused;
            let mut dynamic_draws = plan.push_dynamic_flushes(&dynamic_gpu);
            let dynamic_refused = plan.refused.saturating_sub(refused_before);
            plan.refused = refused_before;
            ctx.miss = ctx.miss.saturating_add(dynamic_refused);
            if plan.world_draws.is_empty()
                && plan.smodel_draws.is_empty()
                && dynamic_draws.is_empty()
            {
                continue;
            }
            let Some(frame) = extracted.frame.sun_shadow else {
                ctx.miss = ctx.miss.saturating_add(1);
                continue;
            };
            plan.patch_sun_registers(
                &frame.partitions[pi],
                extracted.frame.exec_frame.view_origin,
            );
            // Each partition has its own projection. Colour-view clip coordinates
            // must never be reused in a shadow pass.
            for draw in &mut dynamic_draws {
                prepare_shadow_slice(
                    draw,
                    frame.partitions[pi].clip_from_world,
                    self.device,
                    &mut ctx.prepare.slice_groups,
                );
            }
            let layout = plan
                .world_draws
                .iter()
                .chain(dynamic_draws.iter())
                .chain(plan.smodel_draws.iter())
                .find_map(|draw| {
                    self.pipeline
                        .get(draw.port)
                        .map(|_| &super::shared_material_layouts()[0])
                });
            shadow_arena.gpu[pi].upload(
                PackedArenaUpdate {
                    material_slots: plan.material_slots.rows(),
                    bytes: &plan.bytes,
                    dirty: &plan.dirty,
                },
                layout,
                self.registry,
                self.device,
                self.queue,
                "iw4_shadowmap_sun_vs_arena",
            );
            partitions.push(PreparedSunPartition {
                pi,
                clip: frame.partitions[pi].clip_from_world,
                authored_planes: frame.partitions[pi].clip_planes,
                envelope,
                dynamic_draws,
            });
        }
        let miss = ctx.miss;
        drop(ctx);
        PreparedSunWork {
            early: None,
            color_view: Some(color_view),
            depth_view: Some(depth_view),
            clear_partition_zero,
            partitions,
            miss,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spot_slot_input_hash(
    emitted: lighting_iw4::SpotShadowEmittedSlot,
    viewport: crate::contracts::SunShadowViewport,
    view_parms: &lighting_iw4::SpotShadowViewParms,
    extracted: ExtractedColourRefs<'_>,
    uploaded: &RuntimeUploadedImageRegistry,
    spot: &FrameProduct,
    work: &crate::drawsurf::backend::ShadowDrawListWork,
    packed: &crate::contracts::ShadowGeometryStreams,
) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    emitted.light_index.hash(&mut h);
    emitted.slot_index.hash(&mut h);
    [viewport.x, viewport.y, viewport.width, viewport.height].hash(&mut h);
    for f in view_parms.origin {
        f.to_bits().hash(&mut h);
    }
    for f in view_parms.view_projection {
        f.to_bits().hash(&mut h);
    }
    extracted.frame.generation.get().hash(&mut h);
    Arc::as_ptr(&extracted.world.static_geometry).hash(&mut h);
    uploaded.views_revision().hash(&mut h);
    uploaded.replaced_revision().hash(&mut h);
    spot.code_sampler_mask.hash(&mut h);
    spot.ordered_draws.len().hash(&mut h);
    packed.world.len().hash(&mut h);
    packed.xmodel.len().hash(&mut h);
    packed.smodel.len().hash(&mut h);
    work.smodel_skinned_flushes.len().hash(&mut h);
    packed.world_draw_indices.hash(&mut h);
    packed.smodel_draw_indices.hash(&mut h);
    packed.smodel_skinned_draw_indices.hash(&mut h);
    packed.xmodel_draw_indices.hash(&mut h);
    if !packed.xmodel.is_empty() {
        extracted.frame.xmodel_revision.hash(&mut h);
        extracted.frame.xmodel_topology_revision.hash(&mut h);
        extracted.frame.skin_refused.hash(&mut h);
        extracted.frame.skin_jobs.len().hash(&mut h);
    }
    h.finish()
}

pub(super) fn prepare_shadow_passes(lane: ShadowLane<'_>) {
    let _span = perf::span!("prepare_shadow", "iw4l.render");
    if !lane.installed_ready {
        return;
    }
    let frame = lane.frame;
    let Some(sampler_table) = frame.world().sampler_table.as_ref() else {
        return;
    };
    let extracted = ExtractedColourRefs::new(frame);
    let products = &extracted.frame.frame_products;
    // Invalidate old views before either task can populate the shared cache.
    let mut sun_resized = false;
    if products.0.product(FrameProductKind::SunShadow).sun_draw_count() != 0 {
        let (_, resized) = ensure_shadowmap_sun_target(lane.shadowmap, lane.device);
        if resized {
            sun_resized = true;
            lane.binding_cache.textures[0].clear();
            lane.scratch.cached_sun = None;
        }
    }
    let sun_key = if sun_resized {
        None
    } else {
        sun_frame_hash(extracted).and_then(|hash| {
            shadow_cache_key(
                FrameProductKind::SunShadow,
                lane.geometry,
                lane.uploaded,
                products,
                hash,
            )
        })
    };
    let sun_cache_hit = sun_key.and_then(|key| {
        lane.scratch
            .cached_sun
            .as_ref()
            .filter(|(cached_key, _)| *cached_key == key)
            .map(|(_, submit)| submit.clone())
    });
    let spot_empty = products
        .0
        .product(FrameProductKind::SpotShadow)
        .ordered_draws
        .is_empty();
    let spot_key = (!spot_empty)
        .then(|| {
            shadow_cache_key(
                FrameProductKind::SpotShadow,
                lane.geometry,
                lane.uploaded,
                products,
                extracted.frame.exec_frame.spot_receivers.len() as u64,
            )
        })
        .flatten();
    let spot_cache_hit = spot_key.and_then(|key| {
        lane.scratch
            .cached_spot
            .as_ref()
            .filter(|(cached_key, _)| *cached_key == key)
            .map(|(_, submit)| submit.clone())
    });
    if let Some(cached_submit) = sun_cache_hit {
        lane.scratch.sun_prepared = PreparedSunWork::done(cached_submit);
        lane.scratch.pending_sun_key = None;
    } else {
        lane.scratch.pending_sun_key = sun_key;
    }
    if let Some(cached_spot) = spot_cache_hit {
        lane.scratch.spot_prepared = PreparedSpotWork {
            early: Some(cached_spot),
            ..Default::default()
        };
        lane.scratch.pending_spot_key = None;
    } else if spot_empty {
        lane.scratch.spot_prepared = PreparedSpotWork::default();
        lane.scratch.pending_spot_key = None;
        lane.scratch.cached_spot = None;
    } else {
        lane.scratch.pending_spot_key = spot_key;
    }
    let skip_sun = lane.scratch.sun_prepared.early.is_some();
    let skip_spot = lane.scratch.spot_prepared.early.is_some() || spot_empty;
    if skip_sun && skip_spot {
        return;
    }
    let textures = std::sync::RwLock::new(super::ShadowTextureState {
        slots: std::mem::take(&mut lane.binding_cache.textures[0]),
        table: std::mem::take(&mut lane.shadow_table.0),
    });
    let input = ShadowPrepareInput {
        geometry: lane.geometry,
        pipeline: lane.pipeline,
        registry: lane.registry,
        device: lane.device,
        queue: lane.queue,
        uploaded: lane.uploaded,
        textures: &textures,
    };
    let scratch = &mut *lane.scratch;
    frame::workers::compute_pool().in_place_scope(|scope| {
        if !skip_sun {
            scope.spawn(|_| {
                scratch.sun_prepared = input.prepare_shadowmap_sun(
                    products,
                    extracted,
                    sampler_table,
                    &mut scratch.sun_exec,
                    lane.shadow_arena,
                    lane.shadowmap,
                    lane.static_draws,
                );
            });
        }
        if !skip_spot {
            scratch.spot_prepared = input.prepare_shadowmap_spot(
                products,
                extracted,
                sampler_table,
                &mut scratch.spot_exec,
                lane.spot_arena,
                lane.spotmap,
                &scratch.spot_cache,
            );
        }
    });
    let textures = textures
        .into_inner()
        .expect("shadow texture tables are never poisoned");
    lane.binding_cache.textures[0] = textures.slots;
    lane.shadow_table.0 = textures.table;
}

pub(super) struct ShadowRecorder<'a> {
    pub(super) pipeline: &'a ExactColourPipeline,
    pub(super) registry: &'a ExactPipelineRegistry,
    pub(super) geometry: &'a ExactColourGeometry,
    pub(super) device: &'a NativeDevice,
    pub(super) table: &'a mut ExactTextureTable,
    pub(super) context: &'a mut RenderContext,
}

struct ShadowPassTarget<'a> {
    smodel_indices: &'a [Buffer],
    xmodel_indices: &'a [Buffer],
    constants_bind: Option<&'a wgpu::BindGroup>,
    textures_bind: &'a wgpu::BindGroup,
    color_view: &'a TextureView,
    depth_view: &'a TextureView,
    scissor: crate::drawsurf::backend::D3dScissorRect,
    viewport: crate::contracts::SunShadowViewport,
    cleared: bool,
    tile_clear: Option<&'a wgpu::RenderPipeline>,
    static_indirect: Option<StaticIndirect<'a>>,
    label: &'static str,
}

impl ShadowRecorder<'_> {
    fn record_pass<'a>(
        registry: &ExactPipelineRegistry,
        geom: &ExactColourGeometry,
        skinned: encode::RecordMesh<'_>,
        encoder: &mut wgpu::CommandEncoder,
        target: ShadowPassTarget<'_>,
        draws: impl IntoIterator<Item = &'a PreparedExactDraw>,
    ) -> u32 {
        record_shadowmap_draws(
            encoder,
            ShadowPassInputs {
                registry,
                geometry: geometry::shadow_record_geometry(
                    geom,
                    geom.world_index.as_ref(),
                    target.smodel_indices,
                    target.xmodel_indices,
                    skinned,
                ),
                constants_bind: target.constants_bind,
                textures_bind: target.textures_bind,
                color_view: target.color_view,
                depth_view: target.depth_view,
                scissor: target.scissor,
                viewport: target.viewport,
                cleared: target.cleared,
                tile_clear: target.tile_clear,
                static_indirect: target.static_indirect,
            },
            draws,
            target.label,
        )
        .indexed
    }

    fn record_shadowmap_spot(
        &mut self,
        mut work: PreparedSpotWork,
        cache: &mut Vec<SpotShadowContent>,
        shadow_arena: &ShadowmapSpotArena,
        skinned: encode::RecordMesh<'_>,
    ) -> SpotShadowSubmit {
        if let Some(submit) = work.early.take() {
            return submit;
        }
        if work.prepared_slots.is_empty() {
            cache.clear();
            return SpotShadowSubmit {
                miss: work.miss,
                cause: work.miss_rows.keys().next().cloned(),
                ..SpotShadowSubmit::default()
            };
        }
        let Some(table_layout) = texture_table_layout(self.pipeline) else {
            return SpotShadowSubmit {
                miss: 1,
                cause: Some("TextureTableLayoutMissing:1".into()),
                ..SpotShadowSubmit::default()
            };
        };
        let table_binds = self.table.binds(self.device, self.registry, table_layout);
        let diagnostics = self.context.diagnostic_recorder();
        let diagnostics = diagnostics.as_deref();
        let encoder = self.context.command_encoder();
        let gpu_span = diagnostics.time_span(encoder, GPU_SPAN_SPOT);
        perf::counter!(
            "spot_shadow_cache_eligible",
            "iw4l.render",
            work.prepared_slots
                .iter()
                .filter(|slot| slot.content.is_some())
                .count() as f64
        );
        let mut indexed = 0u32;
        let mut cache_hits = 0;
        let mut updates = 0;
        cache.retain(|entry| {
            entry.generation == work.generation
                && work
                    .prepared_slots
                    .iter()
                    .any(|slot| slot.color_view == entry.target)
        });
        for slot in &mut work.prepared_slots {
            if slot.cached_hit
                || slot
                    .content
                    .as_ref()
                    .is_some_and(|content| cache.iter().any(|entry| entry.same(content)))
            {
                cache_hits += 1;
                continue;
            }
            // This tile is about to change even when some caster recording fails.
            cache.retain(|entry| {
                entry.target != slot.color_view
                    || !viewports_overlap(entry.viewport, slot.envelope.viewport)
            });
            updates += 1;
            let draws = &mut work.all_prepared[slot.draw_range.clone()];
            let live = coalesce_shadow_draws_prefix(draws);
            let slot_indexed = Self::record_pass(
                self.registry,
                self.geometry,
                skinned,
                encoder,
                ShadowPassTarget {
                    smodel_indices: &slot.smodel_index_epochs,
                    xmodel_indices: &slot.xmodel_index_epochs,
                    constants_bind: shadow_arena.arena.gpu[0].bind_group.as_ref(),
                    textures_bind: &table_binds.scene,
                    color_view: &slot.color_view,
                    depth_view: &slot.depth_view,
                    scissor: slot.envelope.scissor,
                    viewport: slot.envelope.viewport,
                    cleared: false,
                    tile_clear: Some(
                        work.clear_pipeline
                            .as_ref()
                            .expect("prepared spot slots have a clear pipeline"),
                    ),
                    static_indirect: None,
                    label: "iw4_shadowmap_spot_slot",
                },
                &draws[..live],
            );
            if slot_indexed as usize == live
                && let Some(content) = slot.content.take()
            {
                cache.push(content);
            }
            indexed = indexed.saturating_add(slot_indexed);
        }
        gpu_span.end(encoder);
        SpotShadowSubmit {
            cache_hits,
            updates,
            gpu: indexed,
            miss: work.miss,
            slots: work.prepared_slots.len() as u32,
            cause: work.miss_rows.keys().next().cloned(),
        }
    }

    fn record_shadowmap_sun(
        &mut self,
        mut work: PreparedSunWork,
        shadow_arena: &ShadowmapSunArena,
        static_draws: &ResidentShadowStaticDraws,
        indirect: Option<super::gpu_cull::SunIndirectViews<'_>>,
        skinned: encode::RecordMesh<'_>,
    ) -> SunShadowSubmit {
        if let Some(submit) = work.early.take() {
            return submit;
        }
        let (Some(color_view), Some(depth_view)) = (work.color_view.take(), work.depth_view.take())
        else {
            return SunShadowSubmit::refused();
        };
        if !work.clear_partition_zero && work.partitions.is_empty() {
            return SunShadowSubmit {
                gpu: 0,
                miss: work.miss,
            };
        }
        if indirect.is_none() && work.partitions.iter().any(|part| {
            let plan = &static_draws.commands[part.pi];
            !plan.world_draws.is_empty() || !plan.smodel_draws.is_empty()
        }) {
            diag::warn_once!(World, "resident sun indirect commands unavailable");
            return SunShadowSubmit::refused();
        }
        let diagnostics = self.context.diagnostic_recorder();
        let diagnostics = diagnostics.as_deref();
        let encoder = self.context.command_encoder();
        let gpu_span = diagnostics.time_span(encoder, GPU_SPAN_SUN);
        if work.clear_partition_zero {
            clear_empty_shadowmap_sun_partition_zero(encoder, &color_view, &depth_view);
        }
        let mut indexed = 0u32;
        if !work.partitions.is_empty() {
            let Some(table_layout) = texture_table_layout(self.pipeline) else {
                gpu_span.end(encoder);
                return SunShadowSubmit::refused();
            };
            let table_binds = self.table.binds(self.device, self.registry, table_layout);
            for part in &work.partitions {
                let plan = &static_draws.commands[part.pi];
                let part_indexed = Self::record_pass(
                    self.registry,
                    self.geometry,
                    skinned,
                    encoder,
                    ShadowPassTarget {
                        smodel_indices: self.geometry.smodel_index.as_slice(),
                        xmodel_indices: self.geometry.xmodel_index_epochs(),
                        constants_bind: shadow_arena.gpu[part.pi].bind_group.as_ref(),
                        textures_bind: &table_binds.sun_caster,
                        color_view: &color_view,
                        depth_view: &depth_view,
                        scissor: part.envelope.scissor,
                        viewport: part.envelope.viewport,
                        cleared: part.envelope.cleared,
                        tile_clear: None,
                        static_indirect: indirect.as_ref().map(|indirect| StaticIndirect {
                            buffer: indirect.buffer,
                            counts: indirect.counts,
                            groups: indirect.groups[part.pi],
                            base: indirect.offsets[part.pi],
                            world_count: plan.world_draws.len(),
                            dynamic_count: part.dynamic_draws.len(),
                        }),
                        label: "iw4_shadowmap_sun_partition",
                    },
                    plan.world_draws
                        .iter()
                        .chain(part.dynamic_draws.iter())
                        .chain(plan.smodel_draws.iter()),
                );
                indexed = indexed.saturating_add(part_indexed);
            }
        }
        gpu_span.end(encoder);
        SunShadowSubmit {
            gpu: indexed,
            miss: work.miss,
        }
    }
}

impl ShadowSubmitScratch {
    pub(super) fn sun_cull<'a>(
        &self,
        static_draws: &'a ResidentShadowStaticDraws,
        lod: Option<&'a crate::contracts::ModelLodFrame>,
    ) -> super::gpu_cull::SunCull<'a> {
        let lists = std::array::from_fn(|pi| {
            let part = self.sun_prepared.partitions.iter().find(|part| part.pi == pi)?;
            let plan = &static_draws.commands[pi];
            Some(super::gpu_cull::SunDrawList {
                world: &plan.world_draws,
                smodel: &plan.smodel_draws,
                revision: plan.revision,
                clip: part.clip,
                authored_planes: part.authored_planes,
            })
        });
        super::gpu_cull::SunCull {
            lists,
            generation: static_draws.generation.unwrap_or(0),
            lod,
        }
    }

    pub(super) fn record(
        &mut self,
        mut recorder: ShadowRecorder<'_>,
        skinned: encode::RecordMesh<'_>,
        sun_arena: &ShadowmapSunArena,
        spot_arena: &ShadowmapSpotArena,
        static_draws: &ResidentShadowStaticDraws,
        indirect: Option<super::gpu_cull::SunIndirectViews<'_>>,
    ) -> ShadowSubmitResult {
        let sun_prepared = std::mem::take(&mut self.sun_prepared);
        let spot_prepared = std::mem::take(&mut self.spot_prepared);
        let sun =
            recorder.record_shadowmap_sun(sun_prepared, sun_arena, static_draws, indirect, skinned);
        if let Some(key) = self.pending_sun_key.take() {
            self.cached_sun = (sun.miss == 0 && sun.gpu > 0).then(|| (key, sun.clone()));
        }
        let spot = recorder.record_shadowmap_spot(
            spot_prepared,
            &mut self.spot_cache,
            spot_arena,
            skinned,
        );
        if let Some(key) = self.pending_spot_key.take() {
            self.cached_spot = (spot.miss == 0).then(|| {
                let mut cached = spot.clone();
                cached.gpu = 0;
                cached.updates = 0;
                cached.cache_hits = cached.slots;
                (key, cached)
            });
        }
        ShadowSubmitResult { sun, spot }
    }
}

pub(super) struct ShadowSubmitResult {
    pub(super) sun: SunShadowSubmit,
    pub(super) spot: SpotShadowSubmit,
}

fn prepare_shadow_slice(
    draw: &mut PreparedExactDraw,
    clip_from_world: Mat4,
    device: &NativeDevice,
    groups: &mut HashMap<[u32; 28], Arc<wgpu::BindGroup>>,
) {
    if let Some(plane) = draw.slice_world {
        let planes = super::portal_scene::entity_clip_uniform(
            clip_from_world,
            None,
            plane,
            draw.aperture_world,
            false,
        );
        let key = std::array::from_fn(|i| planes[i / 4][i % 4].to_bits());
        draw.slice_clip = Some(Arc::clone(groups.entry(key).or_insert_with(|| {
            Arc::new(super::portal_scene::clip_planes_group(
                device.wgpu_device(),
                planes,
            ))
        })));
    }
}
