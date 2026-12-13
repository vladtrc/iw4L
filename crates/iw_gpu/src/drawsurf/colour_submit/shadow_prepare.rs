use super::shadow_encode::{
    ShadowDrawSlice, ShadowPassInputs, ShadowPassSubpass, SunIndirect,
    clear_empty_shadowmap_sun_partition_zero, record_shadowmap_subpasses,
};
use super::{
    Arc, BTreeMap, ExactColourGeometry, ExactColourPipeline, ExactPipelineRegistry, ExactPrepare,
    ExactPrepareTarget, ExactShadowBindingCache, ExactTessBind, ExtractedColourRefs, FrameProduct,
    FrameProductKind, GPU_SPAN_SPOT, GPU_SPAN_SUN, HashMap, MaterialDrawExecutor, MaterialExecView,
    MaterialGenerationId, NativeDevice, NativeQueue, PreparedExactDraw, PublishedRenderFrame,
    RenderContext, RetainedDrawItem, RetainedDrawKind, RuntimeCodeSources,
    RuntimeUploadedImageRegistry, SHADOWMAP_SPOT_COLOR_FORMAT, SHADOWMAP_SPOT_DEPTH_FORMAT,
    SHADOWMAP_SUN_COLOR_FORMAT, SHADOWMAP_SUN_DEPTH_FORMAT, SamplerTable, SceneGpuBuffers,
    ShadowTextureTable, ShadowmapSpotGpu, ShadowmapSunGpu, SmodelRigidFlush, TableEpoch, TechType,
    TextureTableChunks, coalesce_indexed_runs, draw_spot_shadow_map, draw_sun_shadow_map_forced,
    encode, ensure_shadowmap_spot_targets, ensure_shadowmap_sun_target, exec_tables, geometry,
    pack_spot_shadow_view_globals, pack_sun_shadow_view_globals, prim_args_from_world_flush,
    prim_args_u32_index_span, same_texture_slots, texture_table_layout,
};
use crate::drawsurf::ExtractedRenderFrameProducts;
use crate::resources::timing::RecordDiagnostics;
use glam::prelude::{Mat4, Vec3};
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
    shadow_table.open_epoch(epoch, uploaded);
    scratch.prepared_shadow_epoch = epoch;
    binding_cache.open_epoch(generation, shadow_table.clear_epoch());
}

#[derive(Default)]
struct ShadowExecScratch {
    executor: MaterialDrawExecutor,
    sun_sources: [RuntimeCodeSources; 2],
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ShadowCacheKey {
    generation: MaterialGenerationId,
    table_clear_epoch: u64,
    list_digest: u64,
    draw_count: usize,
    xmodel_topology: u64,
    xmodel_index_len: usize,
    extra: u64,
}

fn shadow_cache_key(
    kind: FrameProductKind,
    geometry: &ExactColourGeometry,
    table_clear_epoch: u64,
    products: &ExtractedRenderFrameProducts,
    extra: u64,
) -> Option<ShadowCacheKey> {
    let product = products.0.product(kind);
    let draw_count = if kind == FrameProductKind::SunShadow {
        product.sun_draw_count()
    } else {
        product.ordered_draws.len()
    };
    if draw_count == 0 {
        return None;
    }
    let mut extra = extra;
    if let Some(lod) = product.sun_lod.as_ref() {
        let mut h = FnvHasher(extra);
        h.mix_u64(lod.revision);
        h.mix_u64(lod.scale_last.map_or(u64::MAX, |v| u64::from(v.to_bits())));
        h.mix_u64(lod.eye.is_some() as u64);
        if let Some(eye) = lod.eye {
            h.mix_f32s(&eye);
        }
        extra = h.finish_u64();
    }
    Some(ShadowCacheKey {
        generation: geometry.generation,
        table_clear_epoch,
        list_digest: product.list_digest,
        draw_count,
        xmodel_topology: geometry.xmodel.uploaded_topology,
        xmodel_index_len: geometry.xmodel.index.len(),
        extra,
    })
}

fn sun_frame_hash(extracted: ExtractedColourRefs<'_>) -> Option<u64> {
    let sun_frame = extracted.frame.sun_shadow.as_ref()?;
    let mut h = FnvHasher::default();
    for part in &sun_frame.partitions {
        h.mix_f32s(&part.clip_from_world.to_cols_array());
        for plane in part.clip_planes.as_slice() {
            h.mix_f32s(plane);
        }
        h.mix_u64(part.clip_planes.len() as u64);
    }
    Some(h.finish_u64())
}

#[derive(Default)]
pub(crate) struct ShadowSubmitScratch {
    sun_exec: ShadowExecScratch,
    spot_exec: ShadowExecScratch,
    sun_prepared: PreparedSunWork,
    spot_prepared: PreparedSpotWork,
    spot_cache: Vec<SpotShadowContent>,
    spot_static_cache: HashMap<u8, SpotStaticCacheEntry>,
    cached_sun: Option<(ShadowCacheKey, SunShadowSubmit)>,
    pending_sun_key: Option<ShadowCacheKey>,
    cached_spot: Option<(ShadowCacheKey, SpotShadowSubmit)>,
    pending_spot_key: Option<ShadowCacheKey>,
    pub(super) prepared_shadow_epoch: TableEpoch,
}

struct SpotStaticCacheEntry {
    generation: MaterialGenerationId,
    table_clear_epoch: u64,
    static_geometry_ptr: usize,
    static_hash: u64,
    draws: Vec<PreparedExactDraw>,
    instances: Vec<super::scene_buffers::GpuDrawInstance>,
}

fn spot_slot_static_hash(
    spot: &FrameProduct,
    work: &crate::drawsurf::backend::ShadowDrawListWork,
    packed: &crate::contracts::ShadowGeometryStreams,
) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = FnvHasher::default();
    work.world_flushes.len().hash(&mut h);
    packed.smodel.len().hash(&mut h);
    for flush in &work.world_flushes {
        flush.base_index.hash(&mut h);
        flush.tri_count.hash(&mut h);
        flush.entry_start.hash(&mut h);
        flush.entry_count.hash(&mut h);
        let owner_start = flush.entry_start as usize;
        if let Some(&owner) = packed.world_draw_indices.get(owner_start) {
            if let Some(item) = spot.ordered_draws.get(owner as usize) {
                item.key.hash(&mut h);
                item.material_id.hash(&mut h);
                item.material_rank.hash(&mut h);
                if let Some(&tech) = spot.draw_tech.get(owner as usize) {
                    tech.0.hash(&mut h);
                }
                if let RetainedDrawKind::World {
                    surf,
                    run,
                    run_off,
                    world_from_local,
                    ..
                } = item.kind
                {
                    surf.hash(&mut h);
                    run.hash(&mut h);
                    run_off.hash(&mut h);
                    for f in world_from_local.to_cols_array() {
                        f.to_bits().hash(&mut h);
                    }
                }
            }
        }
    }
    for (owner_i, entry) in packed.smodel.iter().enumerate() {
        entry.index_start.hash(&mut h);
        entry.index_count.hash(&mut h);
        if let Some(&owner) = packed.smodel_draw_indices.get(owner_i) {
            if let Some(item) = spot.ordered_draws.get(owner as usize) {
                item.key.hash(&mut h);
                item.material_id.hash(&mut h);
                item.material_rank.hash(&mut h);
                if let Some(&tech) = spot.draw_tech.get(owner as usize) {
                    tech.0.hash(&mut h);
                }
                if let RetainedDrawKind::Smodel {
                    placement,
                    surface,
                    world_from_local,
                    ..
                } = item.kind
                {
                    placement.hash(&mut h);
                    surface.hash(&mut h);
                    for f in world_from_local.to_cols_array() {
                        f.to_bits().hash(&mut h);
                    }
                }
            }
        }
    }
    h.finish()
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
struct ShadowDraw {
    item: RetainedDrawItem,
    tech: TechType,
    kind: ShadowFlushKind,
    start: u32,
    count: u32,
    ring_epoch: u32,
    single_owner: bool,
    bounds: Option<([f32; 3], [f32; 3])>,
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
    prev.portal_slice == next.portal_slice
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
    coalesce_indexed_runs(
        draws,
        shadow_draw_run_continues,
        super::merge_coalesced_draw,
    )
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

#[derive(Default)]
pub(super) struct SunStaticPreparation {
    generation: Option<u64>,
    root_product: Option<Arc<FrameProduct>>,
    table_clear_epoch: u64,
    views_revision: u64,
    incomplete: bool,
    refused: u32,
    world_draws: Vec<PreparedExactDraw>,
    smodel_draws: Vec<PreparedExactDraw>,
    dynamic_draws: [Vec<PreparedExactDraw>; 2],
    flat_draws: Vec<ShadowDraw>,
    static_revision: u64,
}

impl SunStaticPreparation {
    fn needs_rebuild(
        &mut self,
        generation: u64,
        root: &Arc<FrameProduct>,
        table_clear_epoch: u64,
        views_revision: u64,
    ) -> bool {
        let changed = self.generation != Some(generation)
            || self.table_clear_epoch != table_clear_epoch
            || self
                .root_product
                .as_ref()
                .is_none_or(|old| !Arc::ptr_eq(old, root))
            || (self.incomplete && self.views_revision != views_revision);
        if changed {
            self.generation = Some(generation);
            self.root_product = Some(Arc::clone(root));
            self.table_clear_epoch = table_clear_epoch;
            self.views_revision = views_revision;
            self.static_revision = self.static_revision.wrapping_add(1);
        }
        changed
    }

    fn replace(
        &mut self,
        world_draws: Vec<PreparedExactDraw>,
        mut smodel_draws: Vec<PreparedExactDraw>,
        refused: u32,
        incomplete: bool,
    ) {
        // Sun world commands retain one cullable surface owner per row.
        coalesce_shadow_draws(&mut smodel_draws);
        self.world_draws = world_draws;
        self.smodel_draws = smodel_draws;
        self.refused = refused;
        self.incomplete = incomplete;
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
    deferred_flat_draws: Option<Vec<ShadowDraw>>,
}

impl ShadowPassContext<'_, '_> {
    fn record_miss(&mut self, cause: impl Into<String>) {
        self.miss = self.miss.saturating_add(1);
        if let Some(rows) = self.miss_rows.as_mut() {
            *rows.entry(cause.into()).or_default() += 1;
        }
    }

    fn prepare_flush(&mut self, flush: ShadowFlush<'_>, out: &mut Vec<PreparedExactDraw>) {
        if flush.draw_count == 0 {
            self.record_miss(format!("{}:EmptyFlush", flush.kind.family()));
            return;
        }
        let (item, tech) = match shadow_flush_owner(
            &self.product.ordered_draws,
            &self.product.draw_tech,
            flush.owner_draws,
            flush.draw_offset,
            flush.kind,
        ) {
            Ok(owner) => owner,
            Err(cause) => {
                self.record_miss(format!("{}:{cause}", flush.kind.family()));
                return;
            }
        };
        self.prepare_draw(
            &ShadowDraw {
                item: *item,
                tech,
                kind: flush.kind,
                start: flush.draw_start,
                count: flush.draw_count,
                ring_epoch: flush.ring_epoch,
                single_owner: flush.owner_draws.len() == 1,
                bounds: None,
            },
            out,
        );
    }

    fn prepare_draw(&mut self, draw: &ShadowDraw, out: &mut Vec<PreparedExactDraw>) {
        let start = out.len();
        let result = (|| {
            let item = &draw.item;
            let view = self.view.ok_or("MaterialTablesMissing")?;
            let pipeline = self.prepare.pipeline_res;
            let mut structured = true;
            let execution = self
                .executor
                .execute_structured(view, item, draw.tech, |rows| {
                    structured = pipeline.all_passes_structured(rows);
                    structured
                });
            if let Some(draws) = self.deferred_flat_draws.as_mut()
                && !structured
                && asset_material::runtime::resolve_sorted_material(
                    view.catalog,
                    crate::drawsurf::backend::material_exec::draw_material_key(item),
                )
                .is_ok_and(|material| material.namespace == asset_core::FamilyId::new("t6"))
            {
                // T6's native depth passes bind view constants per cascade.
                let mut deferred = *draw;
                if deferred.single_owner {
                    deferred.bounds = flat_shadow_bounds(
                        &item.kind,
                        &self.prepare.extracted.world.static_geometry,
                    );
                }
                draws.push(deferred);
                return Ok(());
            }
            execution.map_err(|_| "ExecRefused")?;
            self.prepare.slice_plane = match item.kind {
                RetainedDrawKind::XModel { portal_slice, .. } => portal_slice,
                _ => None,
            };
            self.prepare
                .prepare_ready_hit(
                    item,
                    self.executor,
                    self.target,
                    &mut None,
                    super::ShadowProductDependencies::NONE,
                    out,
                )
                .map_err(|cause| format!("{cause:?}"))?;
            if self.prepare.static_draw_mode && !self.prepare.last_all_structured {
                return Err("NonStructuredStaticShadow".into());
            }
            for prepared in &mut out[start..] {
                if self.product.kind() != FrameProductKind::SunShadow {
                    prepared.model_authored_bounds = None;
                    prepared.model_lod = None;
                }
                if prepared.tess != ExactTessBind::SmodelSkinned {
                    prepared.start = draw.start;
                    prepared.count = draw.count;
                    prepared.ring_epoch = draw.ring_epoch;
                    if !draw.single_owner {
                        prepared.cull_bounds = None;
                    }
                }
            }
            Ok::<(), String>(())
        })();
        if let Err(cause) = result {
            out.truncate(start);
            self.record_miss(format!("{}:{cause}", draw.kind.family()));
        }
    }

    fn prepare_world_flushes(
        &mut self,
        world_flushes: impl IntoIterator<Item = crate::drawsurf::backend::TrianglesListFlush>,
        world_draw_indices: &[u32],
        world_index_count: usize,
        draw_offset: usize,
        out: &mut Vec<PreparedExactDraw>,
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
            let owners = world_draw_indices
                .get(owner_start..owner_end)
                .unwrap_or(&[]);
            self.prepare_flush(
                ShadowFlush {
                    kind: ShadowFlushKind::World,
                    draw_start: start,
                    draw_count: count,
                    ring_epoch: 0,
                    owner_draws: owners,
                    draw_offset,
                },
                out,
            );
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
        out: &mut Vec<PreparedExactDraw>,
    ) {
        for (owner, entry) in entries.iter().enumerate() {
            let span = if draw_indices.get(owner).is_none() {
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
            self.prepare_flush(
                ShadowFlush {
                    kind,
                    draw_start,
                    draw_count,
                    ring_epoch,
                    owner_draws: owners,
                    draw_offset,
                },
                out,
            );
        }
    }

    fn prepare_skinned_flushes(
        &mut self,
        flushes: &[SmodelRigidFlush],
        owner_indices: &[u32],
        draw_offset: usize,
        out: &mut Vec<PreparedExactDraw>,
    ) {
        for flush in flushes {
            let owner_start = flush.entry_start as usize;
            let owner_end = owner_start.saturating_add(flush.entry_count as usize);
            let owners = owner_indices.get(owner_start..owner_end).unwrap_or(&[]);
            self.prepare_flush(
                ShadowFlush {
                    kind: ShadowFlushKind::Smodel,
                    draw_start: 0,
                    draw_count: 1,
                    ring_epoch: 0,
                    owner_draws: owners,
                    draw_offset,
                },
                out,
            );
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct SunShadowSubmit {
    pub(super) ready: bool,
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
    view_slot: usize,
    view_parms: Option<lighting_iw4::SpotShadowViewParms>,
    envelope: crate::drawsurf::backend::SpotShadowMapPass,
    color_view: TextureView,
    depth_view: TextureView,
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
    // animation; hashing jobs/draws avoids cloning all bone matrices and draw
    // vectors 2-4x per frame on every spot shadow update.
    xmodel_revision: Option<(u64, u64)>,
    skin_jobs_hash: u64,
    table_clear_epoch: u64,
    draws_len: usize,
    draws_hash: u64,
}

struct FnvHasher(u64);

impl Default for FnvHasher {
    fn default() -> Self {
        Self(0xcbf29ce484222325)
    }
}

impl FnvHasher {
    #[inline]
    fn finish_u64(&self) -> u64 {
        self.0
    }

    #[inline]
    fn mix_u64(&mut self, word: u64) {
        self.0 = (self.0 ^ word).wrapping_mul(0x100000001b3);
    }

    #[inline]
    fn mix_f32s(&mut self, values: &[f32]) {
        for &f in values {
            self.mix_u64(u64::from(f.to_bits()));
        }
    }
}

impl std::hash::Hasher for FnvHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for chunk in chunks.by_ref() {
            self.mix_u64(u64::from_ne_bytes(chunk.try_into().unwrap()));
        }
        for &b in chunks.remainder() {
            self.mix_u64(u64::from(b));
        }
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.mix_u64(i);
    }
}

fn hash_skin_jobs(jobs: &[crate::contracts::skinning::PackedSkinJob]) -> u64 {
    let mut h = FnvHasher::default();
    h.mix_u64(jobs.len() as u64);
    for job in jobs {
        h.mix_u64(job.shape.id() as u64);
        h.mix_u64(u64::from(job.destination));
        h.mix_f32s(&job.offset);
        h.mix_u64(job.bones.len() as u64);
        for bone in job.bones.iter() {
            for &word in bytemuck::cast_slice::<_, u64>(bytemuck::bytes_of(bone)) {
                h.mix_u64(word);
            }
        }
        h.mix_u64(job.ranges.len() as u64);
        for r in job.ranges.iter() {
            h.mix_u64((u64::from(r.start) << 32) | u64::from(r.count));
            h.mix_u64(u64::from(r.rigid));
        }
    }
    h.finish_u64()
}

fn hash_spot_draws(draws: &[PreparedExactDraw]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = FnvHasher::default();
    h.write_u64(draws.len() as u64);
    for d in draws {
        d.pipeline.hash(&mut h);
        h.write_u64(d.port.vertex_program_hash);
        h.write_u64(u64::from(d.port.vertex_type));
        h.write_u64(d.constant_base.map_or(u64::MAX, u64::from));
        h.write_u64(d.texture_slots.len() as u64);
        for &slot in d.texture_slots.iter() {
            h.write_u64(u64::from(slot));
        }
        h.write_u64((u64::from(d.start) << 32) | u64::from(d.count));
        h.write_u64(d.tess as u64);
        h.write_u64((u64::from(d.depth_min.to_bits()) << 32) | u64::from(d.depth_max.to_bits()));
        h.write_u64(u64::from(d.ring_epoch));
        let [w0, w1] = d.state.authored_words();
        h.write_u64((u64::from(w0) << 32) | u64::from(w1));
        h.write_u64(u64::from(d.portal_slice.is_some()));
        if let Some(slice) = d.portal_slice.as_deref() {
            if let Some(plane) = slice.plane {
                for f in plane {
                    h.write_u64(f.to_bits());
                }
            }
            if let Some(aperture) = slice.aperture {
                h.write_u64(u64::from(aperture.is_clone));
                for row in aperture.planes {
                    for f in row {
                        h.write_u64(f.to_bits());
                    }
                }
            }
        }
    }
    h.finish()
}

fn viewports_overlap(
    a: crate::contracts::SunShadowViewport,
    b: crate::contracts::SunShadowViewport,
) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

impl SpotShadowContent {
    fn same(&self, other: &Self) -> bool {
        let a = self.viewport;
        let b = other.viewport;
        self.input_hash == other.input_hash
            && self.light == other.light
            && self.target == other.target
            && [a.x, a.y, a.width, a.height] == [b.x, b.y, b.width, b.height]
            && self.generation == other.generation
            && Arc::ptr_eq(&self.geometry, &other.geometry)
            && self.xmodel_revision == other.xmodel_revision
            && self.skin_jobs_hash == other.skin_jobs_hash
            && self.table_clear_epoch == other.table_clear_epoch
            && self.draws_len == other.draws_len
            && self.draws_hash == other.draws_hash
    }
}

struct PreparedSunPartition {
    pi: usize,
    clip: Mat4,
    authored_planes: crate::contracts::SunShadowClipPlanes,
    envelope: crate::drawsurf::backend::SunShadowPartitionPass,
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
        Self {
            ready: false,
            miss: 1,
        }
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
    pub shadow_scene: &'a mut SceneGpuBuffers,
    pub static_draws: &'a mut SunStaticPreparation,
    pub shadowmap: &'a mut ShadowmapSunGpu,
    pub spotmap: &'a mut ShadowmapSpotGpu,
    pub scratch: &'a mut ShadowSubmitScratch,
}

struct ShadowPrepareInput<'a> {
    geometry: &'a ExactColourGeometry,
    pipeline: &'a ExactColourPipeline,
    registry: &'a ExactPipelineRegistry,
    device: &'a NativeDevice,
    uploaded: &'a RuntimeUploadedImageRegistry,
}

impl<'a> ShadowPrepareInput<'a> {
    fn exact_prepare<'b>(
        &'b self,
        extracted: ExtractedColourRefs<'b>,
        sampler_table: &'b SamplerTable,
        cached: &'b mut HashMap<super::TextureBindIdentity, super::BoundTextureSlots>,
        table: &'b mut TextureTableChunks,
        scene: &'b mut SceneGpuBuffers,
    ) -> ExactPrepare<'b> {
        ExactPrepare {
            is_scene: false,
            portal_view: None,
            slice_plane: None,
            static_draw_mode: false,
            last_all_structured: true,
            slice_groups: Default::default(),
            extracted,
            geometry: self.geometry,
            pipeline_res: self.pipeline,
            registry: self.registry,
            device: self.device,
            uploaded: self.uploaded,
            sampler_table,
            cached_textures: cached,
            texture_table: table,
            scene,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_shadowmap_spot(
        &self,
        products: &'a ExtractedRenderFrameProducts,
        extracted: ExtractedColourRefs<'a>,
        sampler_table: &'a SamplerTable,
        shadow_exec: &mut ShadowExecScratch,
        cached_textures: &mut HashMap<super::TextureBindIdentity, super::BoundTextureSlots>,
        shadow_table: &mut TextureTableChunks,
        shadow_scene: &mut SceneGpuBuffers,
        shadowmap: &mut ShadowmapSpotGpu,
        spot_cache: &[SpotShadowContent],
        spot_static_cache: &mut HashMap<u8, SpotStaticCacheEntry>,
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

        let table_clear_epoch = shadow_table.clear_epoch();
        shadow_exec.executor.begin_list();
        let view = exec_tables(extracted).map(|(catalog, prepared_table)| {
            MaterialExecView::camera(catalog, prepared_table, &extracted.frame.exec_frame)
        });
        let mut ctx = ShadowPassContext {
            prepare: self.exact_prepare(
                extracted,
                sampler_table,
                cached_textures,
                shadow_table,
                shadow_scene,
            ),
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
            deferred_flat_draws: None,
        };
        let mut all_prepared = Vec::new();
        let mut prepared_slots = Vec::new();
        let world_index_count = self.geometry.static_identity.world_index_count;
        let base_spot_view_slot = crate::drawsurf::SUN_SHADOW_PARTITION_COUNT as usize;
        let mut skin_jobs_hash: Option<u64> = None;

        for (slot_order, slot) in slots.into_iter().enumerate() {
            let view_slot = base_spot_view_slot + slot_order;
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
                table_clear_epoch,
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
                    view_slot,
                    view_parms: None,
                    content: None,
                    cached_hit: true,
                    envelope,
                    color_view,
                    depth_view,
                    draw_range: 0..0,
                });
                continue;
            }

            let start = all_prepared.len();
            let static_geometry_ptr = Arc::as_ptr(&extracted.world.static_geometry) as usize;
            let static_hash = spot_slot_static_hash(spot, work, &slot.packed);
            let can_cache_static = spot.code_sampler_mask == 0;
            let static_hit = can_cache_static
                && spot_static_cache
                    .get(&emitted.light_index)
                    .is_some_and(|e| {
                        e.generation == extracted.frame.generation
                            && e.table_clear_epoch == table_clear_epoch
                            && e.static_geometry_ptr == static_geometry_ptr
                            && e.static_hash == static_hash
                    });
            if static_hit {
                let entry = spot_static_cache
                    .get(&emitted.light_index)
                    .expect("checked static_hit");
                let base_id = ctx.prepare.scene.push_dynamic_draws(&entry.instances);
                all_prepared.reserve(entry.draws.len());
                for (i, draw) in entry.draws.iter().enumerate() {
                    let mut copy = draw.clone();
                    copy.constant_base = Some(base_id + i as u32);
                    all_prepared.push(copy);
                }
            } else {
                let static_start = all_prepared.len();
                ctx.prepare.last_all_structured = true;
                ctx.prepare_world_flushes(
                    work.world_flushes.iter().copied(),
                    &slot.packed.world_draw_indices,
                    world_index_count,
                    0,
                    &mut all_prepared,
                );
                ctx.prepare_model_flushes(
                    ShadowFlushKind::Smodel,
                    &slot.packed.smodel,
                    &slot.packed.smodel_draw_indices,
                    extracted.world.static_geometry.smodel_indices.as_slice(),
                    0,
                    &mut all_prepared,
                );
                if can_cache_static && ctx.miss == miss_before && ctx.prepare.last_all_structured {
                    let live = coalesce_shadow_draws_prefix(&mut all_prepared[static_start..]);
                    all_prepared.truncate(static_start + live);
                    let mut instances = Vec::with_capacity(live);
                    let mut all_dynamic = true;
                    for draw in &all_prepared[static_start..] {
                        if let Some(inst) = draw
                            .constant_base
                            .and_then(|id| ctx.prepare.scene.dynamic_draw_at(id))
                        {
                            instances.push(inst);
                        } else {
                            all_dynamic = false;
                            break;
                        }
                    }
                    if all_dynamic {
                        spot_static_cache.insert(
                            emitted.light_index,
                            SpotStaticCacheEntry {
                                generation: extracted.frame.generation,
                                table_clear_epoch,
                                static_geometry_ptr,
                                static_hash,
                                draws: all_prepared[static_start..].to_vec(),
                                instances,
                            },
                        );
                    }
                }
            }
            ctx.prepare_skinned_flushes(
                &work.smodel_skinned_flushes,
                &slot.packed.smodel_skinned_draw_indices,
                0,
                &mut all_prepared,
            );
            ctx.prepare_model_flushes(
                ShadowFlushKind::XModel,
                &slot.packed.xmodel,
                &slot.packed.xmodel_draw_indices,
                &extracted.frame.xmodel_indices,
                0,
                &mut all_prepared,
            );

            let clip = Mat4::from_cols_array(&view_parms.view_projection)
                * Mat4::from_translation(-Vec3::from_array(view_parms.origin));
            let end = all_prepared.len();
            for draw in &mut all_prepared[start..end] {
                prepare_shadow_slice(draw, clip, self.device, &mut ctx.prepare.slice_groups);
            }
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
                skin_jobs_hash: if has_xmodel {
                    *skin_jobs_hash
                        .get_or_insert_with(|| hash_skin_jobs(&extracted.frame.skin_jobs))
                } else {
                    0
                },
                table_clear_epoch,
                draws_len: draws.len(),
                draws_hash: hash_spot_draws(draws),
            });
            prepared_slots.push(PreparedSpotSlot {
                view_slot,
                view_parms: Some(*view_parms),
                content,
                cached_hit: false,
                envelope,
                color_view,
                depth_view,
                draw_range: start..end,
            });
        }
        let miss = ctx.miss;
        let miss_rows = ctx.miss_rows.take().unwrap_or_default();
        drop(ctx);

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

    #[allow(clippy::too_many_arguments)]
    fn prepare_shadowmap_sun(
        &self,
        products: &'a ExtractedRenderFrameProducts,
        extracted: ExtractedColourRefs<'a>,
        sampler_table: &'a SamplerTable,
        shadow_exec: &mut ShadowExecScratch,
        cached_textures: &mut HashMap<super::TextureBindIdentity, super::BoundTextureSlots>,
        shadow_table: &mut TextureTableChunks,
        shadow_scene: &mut SceneGpuBuffers,
        shadowmap: &mut ShadowmapSunGpu,
        static_draws: &mut SunStaticPreparation,
    ) -> PreparedSunWork {
        let sun = products.0.product(FrameProductKind::SunShadow);
        if sun.sun_draw_count() == 0 {
            return PreparedSunWork::done(SunShadowSubmit::default());
        }
        let Some(sun_packed) = sun.sun_packed.as_ref() else {
            return PreparedSunWork::done(SunShadowSubmit::default());
        };
        let Some(root) = sun.sun_static.as_ref() else {
            return PreparedSunWork::done(SunShadowSubmit::refused());
        };
        let static_product = root.as_ref();
        let dynamic_product = sun.sun_dynamic.as_deref();
        let dynamic_packed = dynamic_product
            .map(|dynamic| &dynamic.sun_packed.as_ref().expect("dynamic sun geometry")[0]);
        let (color_view, _) = ensure_shadowmap_sun_target(shadowmap, self.device);
        let Some(color_view) = color_view else {
            return PreparedSunWork::done(SunShadowSubmit::refused());
        };
        let Some(depth_view) = shadowmap.depth_view().cloned() else {
            return PreparedSunWork::done(SunShadowSubmit::refused());
        };
        if draw_sun_shadow_map_forced(0).is_none() || texture_table_layout(self.pipeline).is_none()
        {
            return PreparedSunWork::done(SunShadowSubmit::refused());
        }
        let generation = extracted.world.generation.get();

        shadow_exec.executor.begin_list();
        let frame = &extracted.frame.exec_frame;
        let sources = &mut shadow_exec.sun_sources;
        let views = extracted.frame.sun_shadow.as_ref().and_then(|sun_frame| {
            let (catalog, prepared_table) = exec_tables(extracted)?;
            for (part, codes) in sun_frame.partitions.iter().zip(sources.iter_mut()) {
                use crate::contracts::code_math::{
                    camera_relative_view_projection, code_transpose_matrix_row4,
                };
                use crate::drawsurf::backend::overlay::{
                    CODE_TRANSPOSE_PROJECTION, CODE_TRANSPOSE_VIEW_PROJECTION,
                };
                codes.clone_from(&frame.code_sources);
                // Flat casters may multiply camera-relative WORLD0 by VP instead of reading WVP0.
                for (index, matrix) in [
                    (
                        crate::drawsurf::CODE_TRANSPOSE_WORLD_VIEW_PROJECTION0,
                        part.clip_from_world,
                    ),
                    (
                        CODE_TRANSPOSE_VIEW_PROJECTION,
                        camera_relative_view_projection(part.clip_from_world, frame.view_origin),
                    ),
                    (CODE_TRANSPOSE_PROJECTION, part.projection),
                ] {
                    codes.set_constant_rows(index, &code_transpose_matrix_row4(matrix));
                }
                codes.set_constant_rows(
                    crate::drawsurf::CODE_SHADOWMAP_POLYGON_OFFSET,
                    &[part.polygon_offset.map(f32::to_bits)],
                );
            }
            Some(std::array::from_fn::<_, 2, _>(|i| {
                let part = &sun_frame.partitions[i];
                MaterialExecView::shadow_partition(
                    catalog,
                    prepared_table,
                    frame,
                    part.clip_from_world,
                    part.view,
                    &sources[i],
                )
            }))
        });
        let view = views.map(|views| views[0]);
        let table_clear_epoch = shadow_table.clear_epoch();
        let mut ctx = ShadowPassContext {
            prepare: self.exact_prepare(
                extracted,
                sampler_table,
                cached_textures,
                shadow_table,
                shadow_scene,
            ),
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
            deferred_flat_draws: None,
        };
        let mut clear_partition_zero = false;
        let mut partitions = Vec::new();
        let near_n = sun.sun_near_n.min(sun.ordered_draws.len());
        let world_index_count = self.geometry.static_identity.world_index_count;

        let static_packed = &static_product
            .sun_packed
            .as_ref()
            .expect("resident static geometry")[0];
        if static_draws.needs_rebuild(
            generation,
            root,
            table_clear_epoch,
            self.uploaded.published_revision(),
        ) {
            ctx.prepare.scene.reset_static_draws();
            ctx.prepare.static_draw_mode = true;
            ctx.product = static_product;
            ctx.deferred_flat_draws = Some(Vec::new());
            let miss_before = ctx.miss;
            let mut world = Vec::with_capacity(static_packed.world.len());
            let mut smodel =
                Vec::with_capacity(static_packed.smodel.len() + static_packed.smodel_skinned.len());
            ctx.prepare_world_flushes(
                world_spans_to_flushes(&static_packed.world),
                &static_packed.world_draw_indices,
                world_index_count,
                0,
                &mut world,
            );
            ctx.prepare_model_flushes(
                ShadowFlushKind::Smodel,
                &static_packed.smodel,
                &static_packed.smodel_draw_indices,
                extracted.world.static_geometry.smodel_indices.as_slice(),
                0,
                &mut smodel,
            );
            ctx.prepare_skinned_flushes(
                &crate::drawsurf::backend::work::group_shadow_skinned(
                    &static_packed.smodel_skinned,
                ),
                &static_packed.smodel_skinned_draw_indices,
                0,
                &mut smodel,
            );
            ctx.prepare.scene.finalize_static_draws();
            let static_miss = ctx.miss.saturating_sub(miss_before);
            static_draws.replace(world, smodel, static_miss, static_miss != 0);
            static_draws.flat_draws = ctx.deferred_flat_draws.take().unwrap_or_default();
            ctx.miss = miss_before;
            ctx.prepare.static_draw_mode = false;
        }
        // Begin per-frame dynamic draws AFTER any static rebuild finalized static_draw_reserved.
        ctx.prepare.scene.begin_frame();

        // Prepare and frustum-cull dynamic XModel / skinned casters once across both sun
        // cascades so off-cascade dynents/models skip MaterialDrawExecutor, GPU draw instances,
        // and thousands of direct draw_indexed commands.
        let mut shared_dynamic_by_part: [Vec<PreparedExactDraw>; 2] = [Vec::new(), Vec::new()];
        let mut shared_dynamic_miss = 0u32;
        let mut dynamic_flat = [Vec::new(), Vec::new()];
        if let (Some(dynamic), Some(packed)) = (dynamic_product, dynamic_packed) {
            let miss_before = ctx.miss;
            ctx.product = dynamic;
            let cascade_planes = extracted.frame.sun_shadow.as_ref().map(|frame| {
                std::array::from_fn::<_, 2, _>(|pi| {
                    (
                        super::gpu_cull::extract_frustum_planes(
                            frame.partitions[pi].clip_from_world,
                        ),
                        frame.partitions[pi].clip_planes,
                    )
                })
            });
            let xmodel_src_len = extracted.frame.xmodel_indices.len();
            ctx.deferred_flat_draws = Some(Vec::new());
            let mut single = Vec::with_capacity(2);
            for (owner, entry) in packed.xmodel.iter().enumerate() {
                let (vis0, vis1) = if let Some(ref cascades) = cascade_planes
                    && let Some(&draw_index) = packed.xmodel_draw_indices.get(owner)
                    && let Some(item) = dynamic.ordered_draws.get(draw_index as usize)
                    && let RetainedDrawKind::XModel {
                        cull_bounds: Some((lo, hi)),
                        ..
                    } = item.kind
                {
                    (
                        conservative_aabb_visible(lo, hi, &cascades[0].0, cascades[0].1.as_slice()),
                        conservative_aabb_visible(lo, hi, &cascades[1].0, cascades[1].1.as_slice()),
                    )
                } else {
                    (true, true)
                };
                if !vis0 && !vis1 {
                    continue;
                }
                let span = if packed.xmodel_draw_indices.get(owner).is_none() {
                    Err("SunModelOwnerMissing".into())
                } else {
                    sun_model_index_span(xmodel_src_len, entry.index_start, entry.index_count)
                };
                let (ring_epoch, draw_start, draw_count) = match span {
                    Ok(span) => span,
                    Err(cause) => {
                        ctx.record_miss(cause);
                        continue;
                    }
                };
                let owners = packed
                    .xmodel_draw_indices
                    .get(owner..owner + 1)
                    .unwrap_or(&[]);
                single.clear();
                ctx.prepare_flush(
                    ShadowFlush {
                        kind: ShadowFlushKind::XModel,
                        draw_start,
                        draw_count,
                        ring_epoch,
                        owner_draws: owners,
                        draw_offset: 0,
                    },
                    &mut single,
                );
                if let Some(draw) = ctx.deferred_flat_draws.as_mut().and_then(Vec::pop) {
                    if vis0 {
                        dynamic_flat[0].push(draw);
                    }
                    if vis1 {
                        dynamic_flat[1].push(draw);
                    }
                    continue;
                }
                if vis0 && vis1 {
                    shared_dynamic_by_part[0].extend(single.iter().cloned());
                    shared_dynamic_by_part[1].append(&mut single);
                } else if vis0 {
                    shared_dynamic_by_part[0].append(&mut single);
                } else {
                    shared_dynamic_by_part[1].append(&mut single);
                }
            }
            if !packed.smodel_skinned.is_empty() {
                single.clear();
                ctx.prepare_skinned_flushes(
                    &crate::drawsurf::backend::work::group_shadow_skinned(&packed.smodel_skinned),
                    &packed.smodel_skinned_draw_indices,
                    0,
                    &mut single,
                );
                shared_dynamic_by_part[0].extend(single.iter().cloned());
                shared_dynamic_by_part[1].append(&mut single);
            }
            if let Some(skinned) = ctx.deferred_flat_draws.take() {
                for list in &mut dynamic_flat {
                    list.extend_from_slice(&skinned);
                }
            }
            for list in &mut shared_dynamic_by_part {
                coalesce_shadow_draws(list);
            }
            shared_dynamic_miss = ctx.miss.saturating_sub(miss_before);
            ctx.miss = miss_before;
        }

        let flat_draws = &static_draws.flat_draws;
        let model_lods = sun
            .sun_lod
            .as_ref()
            .filter(|_| !flat_draws.is_empty())
            .map(select_sun_model_lods);
        let visible_flat: Vec<_> = flat_draws
            .iter()
            .filter(|draw| {
                let RetainedDrawKind::Smodel {
                    visibility_slot,
                    lod,
                    ..
                } = draw.item.kind
                else {
                    return true;
                };
                visibility_slot == u32::MAX
                    || model_lods.as_ref().is_none_or(|selected| {
                        selected.get(visibility_slot as usize) == Some(&Some(lod))
                    })
            })
            .collect();
        let flat_cascade_planes = extracted.frame.sun_shadow.as_ref().map(|frame| {
            std::array::from_fn::<_, 2, _>(|pi| {
                (
                    super::gpu_cull::extract_frustum_planes(frame.partitions[pi].clip_from_world),
                    frame.partitions[pi].clip_planes,
                )
            })
        });
        for partition in 0..crate::drawsurf::SUN_SHADOW_PARTITION_COUNT {
            let pi = partition as usize;
            let draws = if pi == 0 {
                &sun.ordered_draws[..near_n]
            } else {
                &sun.ordered_draws[near_n..]
            };
            if draws.is_empty()
                && root.ordered_draws.is_empty()
                && dynamic_product.is_none_or(|dynamic| dynamic.ordered_draws.is_empty())
            {
                if pi == 0 {
                    clear_partition_zero = true;
                }
                continue;
            }
            let packed = &sun_packed[pi];
            let draw_offset = if pi == 0 { 0 } else { near_n };
            let Some(envelope) = draw_sun_shadow_map_forced(partition) else {
                continue;
            };
            ctx.view = views.map(|views| views[pi]);
            ctx.product = sun;
            let mut dynamic_draws = Vec::new();
            ctx.prepare_world_flushes(
                world_spans_to_flushes(&packed.world),
                &packed.world_draw_indices,
                world_index_count,
                draw_offset,
                &mut dynamic_draws,
            );
            ctx.prepare_model_flushes(
                ShadowFlushKind::Smodel,
                &packed.smodel,
                &packed.smodel_draw_indices,
                extracted.world.static_geometry.smodel_indices.as_slice(),
                draw_offset,
                &mut dynamic_draws,
            );
            ctx.prepare_skinned_flushes(
                &crate::drawsurf::backend::work::group_shadow_skinned(&packed.smodel_skinned),
                &packed.smodel_skinned_draw_indices,
                draw_offset,
                &mut dynamic_draws,
            );
            if !visible_flat.is_empty() {
                ctx.product = static_product;
                for draw in &visible_flat {
                    if let (Some((lo, hi)), Some(cascades)) = (draw.bounds, &flat_cascade_planes)
                        && !conservative_aabb_visible(
                            lo,
                            hi,
                            &cascades[pi].0,
                            cascades[pi].1.as_slice(),
                        )
                    {
                        continue;
                    }
                    ctx.prepare_draw(draw, &mut dynamic_draws);
                }
            }
            if let Some(dynamic) = dynamic_product {
                ctx.product = dynamic;
                for draw in &dynamic_flat[pi] {
                    ctx.prepare_draw(draw, &mut dynamic_draws);
                }
            }
            if !dynamic_draws.is_empty() {
                coalesce_shadow_draws(&mut dynamic_draws);
            }
            let mut part_shared = std::mem::take(&mut shared_dynamic_by_part[pi]);
            if dynamic_draws.is_empty() {
                dynamic_draws = part_shared;
            } else {
                dynamic_draws.append(&mut part_shared);
            }
            ctx.miss = ctx
                .miss
                .saturating_add(static_draws.refused)
                .saturating_add(shared_dynamic_miss);
            if static_draws.world_draws.is_empty()
                && static_draws.smodel_draws.is_empty()
                && dynamic_draws.is_empty()
            {
                if pi == 0 && !flat_draws.is_empty() && visible_flat.is_empty() {
                    clear_partition_zero = true;
                }
                continue;
            }
            let Some(frame) = extracted.frame.sun_shadow else {
                ctx.miss = ctx.miss.saturating_add(1);
                continue;
            };
            for draw in &mut dynamic_draws {
                prepare_shadow_slice(
                    draw,
                    frame.partitions[pi].clip_from_world,
                    self.device,
                    &mut ctx.prepare.slice_groups,
                );
            }
            static_draws.dynamic_draws[pi] = dynamic_draws;
            partitions.push(PreparedSunPartition {
                pi,
                clip: frame.partitions[pi].clip_from_world,
                authored_planes: frame.partitions[pi].clip_planes,
                envelope,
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

fn flat_shadow_bounds(
    kind: &RetainedDrawKind,
    static_geometry: &super::publication::ExtractedStaticGeometry,
) -> Option<([f32; 3], [f32; 3])> {
    match *kind {
        RetainedDrawKind::World {
            surf,
            run,
            world_from_local,
            ..
        } if run <= 1 && world_from_local == Mat4::IDENTITY => static_geometry
            .world_authored_bounds
            .get(usize::from(surf))
            .copied()
            .filter(|bounds| {
                !bounds.is_cleared()
                    && bounds.half().iter().all(|v| v.is_finite() && *v >= 0.0)
                    && bounds.mid().iter().all(|v| v.is_finite())
            })
            .map(|bounds| (bounds.mins(), bounds.maxs()))
            .or_else(|| {
                static_geometry
                    .world_draw_rows
                    .get(usize::from(surf))
                    .and_then(asset_world::StaticDrawRow::bounds)
            }),
        RetainedDrawKind::Smodel {
            surface,
            world_from_local,
            ..
        } => static_geometry
            .smodel_draw_rows
            .get(surface as usize)
            .and_then(asset_world::StaticDrawRow::bounds)
            .map(|(lo, hi)| super::transform_aabb(lo, hi, world_from_local)),
        RetainedDrawKind::XModel { cull_bounds, .. } => cull_bounds,
        _ => None,
    }
}

fn select_sun_model_lods(frame: &crate::contracts::ModelLodFrame) -> Vec<Option<u8>> {
    frame
        .owners
        .iter()
        .map(|owner| {
            let Some(eye) = frame.eye.map(glam::Vec3::from_array) else {
                return Some(0);
            };
            let cull = f32::from(owner.cull_distance);
            if cull > 0.0 {
                let scale = frame.scale_last.unwrap_or(1.0);
                let distance2 = eye.distance_squared(glam::Vec3::from_array(owner.cull_origin));
                if cull * cull <= distance2 * scale * scale {
                    return None;
                }
            }
            owner
                .program
                .select_distance(eye.distance(glam::Vec3::from_array(owner.origin)))
        })
        .collect()
}

fn world_spans_to_flushes(
    spans: &[crate::contracts::ShadowWorldSpan],
) -> impl Iterator<Item = crate::drawsurf::backend::TrianglesListFlush> + '_ {
    spans
        .iter()
        .enumerate()
        .map(|(i, span)| crate::drawsurf::backend::TrianglesListFlush {
            vertex_count: span.vertex_count,
            base_index: span.base_index,
            tri_count: span.tri_count,
            rebind_streams: true,
            first_vertex: span.first_vertex,
            entry_start: i as u32,
            entry_count: 1,
        })
}

#[allow(clippy::too_many_arguments)]
fn spot_slot_input_hash(
    emitted: lighting_iw4::SpotShadowEmittedSlot,
    viewport: crate::contracts::SunShadowViewport,
    view_parms: &lighting_iw4::SpotShadowViewParms,
    extracted: ExtractedColourRefs<'_>,
    table_clear_epoch: u64,
    spot: &FrameProduct,
    work: &crate::drawsurf::backend::ShadowDrawListWork,
    packed: &crate::contracts::ShadowGeometryStreams,
) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = FnvHasher::default();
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
    table_clear_epoch.hash(&mut h);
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
    if products
        .0
        .product(FrameProductKind::SunShadow)
        .sun_draw_count()
        != 0
    {
        let (_, resized) = ensure_shadowmap_sun_target(lane.shadowmap, lane.device);
        if resized {
            sun_resized = true;
            lane.binding_cache.textures[0].clear();
            lane.scratch.cached_sun = None;
        }
    }
    lane.shadow_table
        .install_spot_views(lane.device, lane.uploaded, false);
    let table_clear_epoch = lane.shadow_table.clear_epoch();
    let sun_key = if sun_resized {
        None
    } else {
        sun_frame_hash(extracted).and_then(|hash| {
            shadow_cache_key(
                FrameProductKind::SunShadow,
                lane.geometry,
                table_clear_epoch,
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
                table_clear_epoch,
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
    let exec_frame = &extracted.frame.exec_frame;
    lane.shadow_scene
        .set_default_light(&exec_frame.code_sources);
    let input = ShadowPrepareInput {
        geometry: lane.geometry,
        pipeline: lane.pipeline,
        registry: lane.registry,
        device: lane.device,
        uploaded: lane.uploaded,
    };
    let scratch = &mut *lane.scratch;
    if !skip_sun {
        scratch.sun_prepared = input.prepare_shadowmap_sun(
            products,
            extracted,
            sampler_table,
            &mut scratch.sun_exec,
            &mut lane.binding_cache.textures[0],
            &mut lane.shadow_table.0,
            lane.shadow_scene,
            lane.shadowmap,
            lane.static_draws,
        );
    } else {
        lane.shadow_scene.begin_frame();
    }
    if !skip_spot {
        scratch.spot_prepared = input.prepare_shadowmap_spot(
            products,
            extracted,
            sampler_table,
            &mut scratch.spot_exec,
            &mut lane.binding_cache.textures[0],
            &mut lane.shadow_table.0,
            lane.shadow_scene,
            lane.spotmap,
            &scratch.spot_cache,
            &mut scratch.spot_static_cache,
        );
    }

    lane.shadow_scene.upload_shared(lane.device, lane.queue);
    if let Some(sun_frame) = extracted.frame.sun_shadow.as_ref() {
        for part in &scratch.sun_prepared.partitions {
            let pi = part.pi;
            lane.shadow_scene.upload_view_with(
                pi,
                |out| {
                    pack_sun_shadow_view_globals(
                        &sun_frame.partitions[pi],
                        exec_frame.view_origin,
                        &exec_frame.code_sources,
                        out,
                    );
                },
                lane.registry,
                lane.device,
                lane.queue,
            );
        }
    }
    for slot in &scratch.spot_prepared.prepared_slots {
        if let Some(ref parms) = slot.view_parms {
            lane.shadow_scene.upload_view_with(
                slot.view_slot,
                |out| {
                    pack_spot_shadow_view_globals(
                        parms,
                        exec_frame.view_origin,
                        &exec_frame.code_sources,
                        out,
                    );
                },
                lane.registry,
                lane.device,
                lane.queue,
            );
        }
    }
}

pub(super) struct ShadowRecorder<'a> {
    pub(super) pipeline: &'a ExactColourPipeline,
    pub(super) registry: &'a ExactPipelineRegistry,
    pub(super) geometry: &'a ExactColourGeometry,
    pub(super) device: &'a NativeDevice,
    pub(super) table: &'a mut TextureTableChunks,
    pub(super) context: &'a mut RenderContext,
}

impl ShadowRecorder<'_> {
    fn record_shadowmap_spot(
        &mut self,
        mut work: PreparedSpotWork,
        cache: &mut Vec<SpotShadowContent>,
        shadow_scene: &SceneGpuBuffers,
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
        let table_binds = self
            .table
            .scene_binds(self.device, self.registry, table_layout);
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
        let clear_pipeline = work
            .clear_pipeline
            .as_ref()
            .expect("prepared spot slots have a clear pipeline");
        // Coalesce updated slots and batch consecutive slots targeting the same RT into
        // one RenderPass so wgpu-core validates the bindless texture table once per RT.
        let mut pending_slots: Vec<(usize, std::ops::Range<usize>)> =
            Vec::with_capacity(work.prepared_slots.len());
        for (slot_i, slot) in work.prepared_slots.iter().enumerate() {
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
            let start = slot.draw_range.start;
            let live =
                coalesce_shadow_draws_prefix(&mut work.all_prepared[slot.draw_range.clone()]);
            pending_slots.push((slot_i, start..start + live));
        }
        let mut group_start = 0usize;
        while group_start < pending_slots.len() {
            let first_slot = &work.prepared_slots[pending_slots[group_start].0];
            let mut group_end = group_start + 1;
            while group_end < pending_slots.len() {
                let next_slot = &work.prepared_slots[pending_slots[group_end].0];
                if next_slot.color_view == first_slot.color_view
                    && next_slot.depth_view == first_slot.depth_view
                {
                    group_end += 1;
                } else {
                    break;
                }
            }
            let group = &pending_slots[group_start..group_end];
            let mut subpasses = Vec::with_capacity(group.len());
            for (slot_i, range) in group {
                let slot = &work.prepared_slots[*slot_i];
                subpasses.push(ShadowPassSubpass {
                    constants_bind: shadow_scene.view_bind_group(slot.view_slot),
                    scissor: slot.envelope.scissor,
                    viewport: slot.envelope.viewport,
                    tile_clear: Some(clear_pipeline),
                    sun_indirect: None,
                    draws: ShadowDrawSlice::Single(&work.all_prepared[range.clone()]),
                    direct_draws: &[],
                });
            }
            let mut per_slot_indexed = [0u32; 8];
            let count = subpasses.len();
            let res = record_shadowmap_subpasses(
                encoder,
                ShadowPassInputs {
                    registry: self.registry,
                    geometry: geometry::shadow_record_geometry(
                        self.geometry,
                        self.geometry.world_index.as_ref(),
                        self.geometry.smodel_index.as_slice(),
                        self.geometry.xmodel_index_epochs(),
                        skinned,
                    ),
                    textures_bind: &table_binds,
                    color_view: &first_slot.color_view,
                    depth_view: &first_slot.depth_view,
                    cleared: false,
                },
                &subpasses,
                &mut per_slot_indexed[..count],
                "iw4_shadowmap_spot_rt",
            );
            indexed = indexed.saturating_add(res.indexed);
            for (sub_i, (slot_i, range)) in group.iter().enumerate() {
                if per_slot_indexed[sub_i] as usize == range.len()
                    && let Some(content) = work.prepared_slots[*slot_i].content.take()
                {
                    cache.push(content);
                }
            }
            group_start = group_end;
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
        shadow_scene: &SceneGpuBuffers,
        static_draws: &SunStaticPreparation,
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
                ready: false,
                miss: work.miss,
            };
        }
        if indirect.is_none()
            && !work.partitions.is_empty()
            && (!static_draws.world_draws.is_empty() || !static_draws.smodel_draws.is_empty())
        {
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
            let table_binds = self
                .table
                .sun_binds(self.device, self.registry, table_layout);
            // Both sun cascades share one color/depth atlas target: encode them in a single
            // RenderPass so wgpu-core validates the bindless texture table once instead of twice.
            let cleared = work.partitions.first().is_some_and(|p| p.envelope.cleared);
            let subpasses: Vec<_> = work
                .partitions
                .iter()
                .map(|part| ShadowPassSubpass {
                    constants_bind: shadow_scene.view_bind_group(part.pi),
                    scissor: part.envelope.scissor,
                    viewport: part.envelope.viewport,
                    tile_clear: None,
                    sun_indirect: indirect.as_ref().map(|indirect| SunIndirect {
                        buffer: indirect.buffer,
                        counts: indirect.counts,
                        groups: indirect.groups[part.pi],
                        base: indirect.offsets[part.pi],
                    }),
                    draws: ShadowDrawSlice::Chain(
                        &static_draws.world_draws,
                        &static_draws.smodel_draws,
                    ),
                    direct_draws: &static_draws.dynamic_draws[part.pi],
                })
                .collect();
            let mut per_part = [0u32; 2];
            let count = subpasses.len().min(per_part.len());
            indexed = record_shadowmap_subpasses(
                encoder,
                ShadowPassInputs {
                    registry: self.registry,
                    geometry: geometry::shadow_record_geometry(
                        self.geometry,
                        self.geometry.world_index.as_ref(),
                        self.geometry.smodel_index.as_slice(),
                        self.geometry.xmodel_index_epochs(),
                        skinned,
                    ),
                    textures_bind: &table_binds,
                    color_view: &color_view,
                    depth_view: &depth_view,
                    cleared,
                },
                &subpasses,
                &mut per_part[..count],
                "iw4_shadowmap_sun",
            )
            .indexed;
        }
        gpu_span.end(encoder);
        SunShadowSubmit {
            ready: indexed != 0
                || (work.clear_partition_zero
                    && work.partitions.is_empty()
                    && !static_draws.flat_draws.is_empty()),
            miss: work.miss,
        }
    }
}

impl ShadowSubmitScratch {
    pub(super) fn sun_cull<'a>(
        &'a self,
        static_draws: &'a SunStaticPreparation,
        lod: Option<&'a crate::contracts::ModelLodFrame>,
    ) -> super::gpu_cull::SunCull<'a> {
        let lists = std::array::from_fn(|pi| {
            let part = self
                .sun_prepared
                .partitions
                .iter()
                .find(|part| part.pi == pi)?;
            Some(super::gpu_cull::SunDrawList {
                world: &static_draws.world_draws,
                smodel: &static_draws.smodel_draws,
                revision: static_draws.static_revision,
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
        shadow_scene: &SceneGpuBuffers,
        static_draws: &SunStaticPreparation,
        indirect: Option<super::gpu_cull::SunIndirectViews<'_>>,
    ) -> ShadowSubmitResult {
        let sun_prepared = std::mem::take(&mut self.sun_prepared);
        let spot_prepared = std::mem::take(&mut self.spot_prepared);
        let sun = recorder.record_shadowmap_sun(
            sun_prepared,
            shadow_scene,
            static_draws,
            indirect,
            skinned,
        );
        if let Some(key) = self.pending_sun_key.take() {
            self.cached_sun = (sun.miss == 0 && sun.ready).then(|| (key, sun.clone()));
        }
        let spot = recorder.record_shadowmap_spot(
            spot_prepared,
            &mut self.spot_cache,
            shadow_scene,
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

#[inline]
pub(super) fn conservative_aabb_visible(
    lo: [f32; 3],
    hi: [f32; 3],
    frustum: &[[f32; 4]; 6],
    authored: &[[f32; 4]],
) -> bool {
    // Match gpu_cull.rs::sun_visible: test authored cascade planes tightly, and
    // clip frustum planes with the established 16-unit conservative margin.
    for p in authored {
        let cx = if p[0] >= 0.0 { hi[0] } else { lo[0] };
        let cy = if p[1] >= 0.0 { hi[1] } else { lo[1] };
        let cz = if p[2] >= 0.0 { hi[2] } else { lo[2] };
        if p[0] * cx + p[1] * cy + p[2] * cz + p[3] <= 0.0 {
            return false;
        }
    }
    let elo = [lo[0] - 16.0, lo[1] - 16.0, lo[2] - 16.0];
    let ehi = [hi[0] + 16.0, hi[1] + 16.0, hi[2] + 16.0];
    for p in frustum {
        let cx = if p[0] >= 0.0 { ehi[0] } else { elo[0] };
        let cy = if p[1] >= 0.0 { ehi[1] } else { elo[1] };
        let cz = if p[2] >= 0.0 { ehi[2] } else { elo[2] };
        if p[0] * cx + p[1] * cy + p[2] * cz + p[3] < -1.0 {
            return false;
        }
    }
    true
}

fn prepare_shadow_slice(
    draw: &mut PreparedExactDraw,
    clip_from_world: Mat4,
    device: &NativeDevice,
    groups: &mut HashMap<[u32; 28], Arc<wgpu::BindGroup>>,
) {
    if let Some(slice) = draw.portal_slice.as_deref()
        && let Some(plane) = slice.plane
    {
        let planes = super::portal_scene::entity_clip_uniform(
            clip_from_world,
            None,
            plane,
            slice.aperture,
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
