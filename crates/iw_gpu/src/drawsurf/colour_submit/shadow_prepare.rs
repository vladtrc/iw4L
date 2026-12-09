use super::shadow_encode::{
    ShadowPassInputs, SunIndirect, clear_empty_shadowmap_sun_partition_zero, record_shadowmap_draws,
};
use super::{
    Arc, BTreeMap, Buffer, ExactColourGeometry, ExactColourPipeline, ExactPipelineRegistry,
    ExactPrepare, ExactPrepareTarget, ExactShadowBindingCache, ExactTessBind, ExtractedColourRefs,
    FrameProduct, FrameProductKind, GPU_SPAN_SPOT, GPU_SPAN_SUN, HashMap, MaterialDrawExecutor,
    MaterialExecView, MaterialGenerationId, ModelIndexRingCopyRefuse, ModelIndexStream,
    NativeDevice, NativeQueue, PrepareTextureTables, PreparedExactDraw, PublishedRenderFrame,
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
    shadow_table.open_epoch(epoch);
    scratch.prepared_shadow_epoch = epoch;
    binding_cache.open_epoch(generation, uploaded.views_revision());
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
        for word in [
            lod.revision,
            lod.scale_last.map_or(u64::MAX, |v| u64::from(v.to_bits())),
            lod.eye.is_some() as u64,
        ]
        .into_iter()
        .chain(
            lod.eye
                .into_iter()
                .flatten()
                .map(|v| u64::from(v.to_bits())),
        ) {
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
        for f in part
            .clip_from_world
            .to_cols_array()
            .into_iter()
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

#[derive(Default)]
pub(super) struct SunStaticPreparation {
    generation: Option<u64>,
    root_product: Option<Arc<FrameProduct>>,
    replaced_revision: u64,
    views_revision: u64,
    incomplete: bool,
    refused: u32,
    world_draws: Vec<PreparedExactDraw>,
    smodel_draws: Vec<PreparedExactDraw>,
    dynamic_draws: [Vec<PreparedExactDraw>; 2],
    revisions: [u64; 2],
}

impl SunStaticPreparation {
    fn needs_rebuild(
        &mut self,
        generation: u64,
        root: &Arc<FrameProduct>,
        replaced_revision: u64,
        views_revision: u64,
    ) -> bool {
        let changed = self.generation != Some(generation)
            || self.replaced_revision != replaced_revision
            || self
                .root_product
                .as_ref()
                .is_none_or(|old| !Arc::ptr_eq(old, root))
            || (self.incomplete && self.views_revision != views_revision);
        if changed {
            self.generation = Some(generation);
            self.root_product = Some(Arc::clone(root));
            self.replaced_revision = replaced_revision;
            self.views_revision = views_revision;
            for rev in &mut self.revisions {
                *rev = rev.wrapping_add(1);
            }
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

impl ExactPrepare<'_> {
    fn prepare_shadow_flush_draws(
        &mut self,
        executor: &mut MaterialDrawExecutor,
        view: Option<MaterialExecView<'_>>,
        flush: ShadowFlush<'_>,
        product: &FrameProduct,
        target: ExactPrepareTarget,
        out: &mut Vec<PreparedExactDraw>,
    ) -> Result<(), String> {
        let result: Result<(), String> = (|| {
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
            let start_idx = out.len();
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
                out,
            )
            .map_err(|cause| format!("{cause:?}"))?;
            if self.static_draw_mode && !self.last_all_structured {
                out.truncate(start_idx);
                return Err("NonStructuredStaticShadow".into());
            }
            for draw in &mut out[start_idx..] {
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
            Ok(())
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

    fn prepare_flush(&mut self, flush: ShadowFlush<'_>, out: &mut Vec<PreparedExactDraw>) {
        if let Err(cause) = self.prepare.prepare_shadow_flush_draws(
            self.executor,
            self.view,
            flush,
            self.product,
            self.target,
            out,
        ) {
            self.record_miss(cause);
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
        mut stream: Option<&mut ModelIndexStream>,
        out: &mut Vec<PreparedExactDraw>,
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
    view_slot: usize,
    view_parms: Option<lighting_iw4::SpotShadowViewParms>,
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
        && a.portal_slice == b.portal_slice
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
    queue: &'a NativeQueue,
    uploaded: &'a RuntimeUploadedImageRegistry,
}

impl<'a> ShadowPrepareInput<'a> {
    fn exact_prepare<'b>(
        &'b self,
        extracted: ExtractedColourRefs<'b>,
        sampler_table: &'b SamplerTable,
        cached: &'b mut HashMap<super::BoundTextureKey, super::BoundTextureSlots>,
        table: &'b mut TextureTableChunks,
        scene: &'b mut SceneGpuBuffers,
    ) -> ExactPrepare<'b> {
        ExactPrepare {
            portal_view: None,
            slice_plane: None,
            instance: 0,
            static_draw_mode: false,
            last_all_structured: true,
            slice_groups: Default::default(),
            extracted,
            geometry: self.geometry,
            pipeline_res: self.pipeline,
            registry: self.registry,
            device: self.device,
            uploaded: self.uploaded,
            spot_shadow_select: None,
            sampler_table,
            textures: PrepareTextureTables::Shadow { cached, table },
            scene: Some(scene),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_shadowmap_spot(
        &self,
        products: &'a ExtractedRenderFrameProducts,
        extracted: ExtractedColourRefs<'a>,
        sampler_table: &'a SamplerTable,
        shadow_exec: &mut ShadowExecScratch,
        cached_textures: &mut HashMap<super::BoundTextureKey, super::BoundTextureSlots>,
        shadow_table: &mut TextureTableChunks,
        shadow_scene: &mut SceneGpuBuffers,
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
        };
        let mut all_prepared = Vec::new();
        let mut prepared_slots = Vec::new();
        let world_index_count = self.geometry.static_identity.world_index_count;
        let base_spot_view_slot = crate::drawsurf::SUN_SHADOW_PARTITION_COUNT as usize;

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
                    view_slot,
                    view_parms: None,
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

            let start = all_prepared.len();
            ctx.prepare_world_flushes(
                work.world_flushes.iter().copied(),
                &slot.packed.world_draw_indices,
                world_index_count,
                0,
                &mut all_prepared,
            );
            let mut xmodel_stream = ModelIndexStream::new();
            ctx.prepare_model_flushes(
                ShadowFlushKind::XModel,
                &slot.packed.xmodel,
                &slot.packed.xmodel_draw_indices,
                &extracted.frame.xmodel_indices,
                0,
                Some(&mut xmodel_stream),
                &mut all_prepared,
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
                &mut all_prepared,
            );
            let smodel_epochs = smodel_stream.finish();
            ctx.prepare_skinned_flushes(
                &work.smodel_skinned_flushes,
                &slot.packed.smodel_skinned_draw_indices,
                0,
                &mut all_prepared,
            );

            let clip = Mat4::from_cols_array(&view_parms.view_projection)
                * Mat4::from_translation(-Vec3::from_array(view_parms.origin));
            let end = all_prepared.len();
            for draw in &mut all_prepared[start..end] {
                prepare_shadow_slice(draw, clip, self.device, &mut ctx.prepare.slice_groups);
            }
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
                view_slot,
                view_parms: Some(*view_parms),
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
        cached_textures: &mut HashMap<super::BoundTextureKey, super::BoundTextureSlots>,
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
            self.uploaded.replaced_revision(),
            self.uploaded.views_revision(),
        ) {
            ctx.prepare
                .scene
                .as_deref_mut()
                .expect("shadow scene")
                .reset_static_draws();
            ctx.prepare.static_draw_mode = true;
            ctx.product = static_product;
            let miss_before = ctx.miss;
            let mut world = Vec::with_capacity(static_packed.world.len());
            let mut smodel =
                Vec::with_capacity(static_packed.smodel.len() + static_packed.smodel_skinned.len());
            ctx.prepare_world_flushes(
                static_packed.world.iter().enumerate().map(|(i, span)| {
                    crate::drawsurf::backend::TrianglesListFlush {
                        vertex_count: span.vertex_count,
                        base_index: span.base_index,
                        tri_count: span.tri_count,
                        rebind_streams: true,
                        first_vertex: span.first_vertex,
                        entry_start: i as u32,
                        entry_count: 1,
                    }
                }),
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
                None,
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
            ctx.prepare
                .scene
                .as_deref_mut()
                .expect("shadow scene")
                .finalize_static_draws();
            let static_miss = ctx.miss.saturating_sub(miss_before);
            static_draws.replace(world, smodel, static_miss, static_miss != 0);
            ctx.miss = miss_before;
            ctx.prepare.static_draw_mode = false;
        }
        // Begin per-frame dynamic draws AFTER any static rebuild finalized static_draw_reserved.
        ctx.prepare
            .scene
            .as_deref_mut()
            .expect("shadow scene")
            .begin_frame();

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
            ctx.product = sun;
            let mut dynamic_draws = Vec::new();
            ctx.prepare_world_flushes(
                packed.world.iter().enumerate().map(|(i, span)| {
                    crate::drawsurf::backend::TrianglesListFlush {
                        vertex_count: span.vertex_count,
                        base_index: span.base_index,
                        tri_count: span.tri_count,
                        rebind_streams: true,
                        first_vertex: span.first_vertex,
                        entry_start: i as u32,
                        entry_count: 1,
                    }
                }),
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
                None,
                &mut dynamic_draws,
            );
            ctx.prepare_skinned_flushes(
                &crate::drawsurf::backend::work::group_shadow_skinned(&packed.smodel_skinned),
                &packed.smodel_skinned_draw_indices,
                draw_offset,
                &mut dynamic_draws,
            );
            if let (Some(dynamic), Some(packed)) = (dynamic_product, dynamic_packed) {
                ctx.product = dynamic;
                ctx.prepare_model_flushes(
                    ShadowFlushKind::XModel,
                    &packed.xmodel,
                    &packed.xmodel_draw_indices,
                    &extracted.frame.xmodel_indices,
                    0,
                    None,
                    &mut dynamic_draws,
                );
                ctx.prepare_skinned_flushes(
                    &crate::drawsurf::backend::work::group_shadow_skinned(&packed.smodel_skinned),
                    &packed.smodel_skinned_draw_indices,
                    0,
                    &mut dynamic_draws,
                );
            }
            coalesce_shadow_draws(&mut dynamic_draws);
            ctx.miss = ctx.miss.saturating_add(static_draws.refused);
            if static_draws.world_draws.is_empty()
                && static_draws.smodel_draws.is_empty()
                && dynamic_draws.is_empty()
            {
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
            if static_draws.dynamic_draws[pi].len() != dynamic_draws.len()
                || !static_draws.dynamic_draws[pi]
                    .iter()
                    .zip(&dynamic_draws)
                    .all(|(a, b)| a.first_instance() == b.first_instance() && a.same_submission(b))
            {
                static_draws.revisions[pi] = static_draws.revisions[pi].wrapping_add(1);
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
    let input = ShadowPrepareInput {
        geometry: lane.geometry,
        pipeline: lane.pipeline,
        registry: lane.registry,
        device: lane.device,
        queue: lane.queue,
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
        );
    }

    let exec_frame = &extracted.frame.exec_frame;
    lane.shadow_scene
        .set_default_light(&exec_frame.code_sources);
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

struct ShadowPassTarget<'a> {
    smodel_indices: &'a [Buffer],
    xmodel_indices: &'a [Buffer],
    constants_bind: Option<&'a wgpu::BindGroup>,
    textures_bind: &'a [&'a wgpu::BindGroup],
    color_view: &'a TextureView,
    depth_view: &'a TextureView,
    scissor: crate::drawsurf::backend::D3dScissorRect,
    viewport: crate::contracts::SunShadowViewport,
    cleared: bool,
    tile_clear: Option<&'a wgpu::RenderPipeline>,
    sun_indirect: Option<SunIndirect<'a>>,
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
                sun_indirect: target.sun_indirect,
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
                    constants_bind: shadow_scene.view_bind_group(slot.view_slot),
                    textures_bind: &table_binds,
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
                    sun_indirect: None,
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
                gpu: 0,
                miss: work.miss,
            };
        }
        if indirect.is_none()
            && work.partitions.iter().any(|part| {
                !static_draws.world_draws.is_empty()
                    || !static_draws.dynamic_draws[part.pi].is_empty()
                    || !static_draws.smodel_draws.is_empty()
            })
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
            for part in &work.partitions {
                let part_indexed = Self::record_pass(
                    self.registry,
                    self.geometry,
                    skinned,
                    encoder,
                    ShadowPassTarget {
                        smodel_indices: self.geometry.smodel_index.as_slice(),
                        xmodel_indices: self.geometry.xmodel_index_epochs(),
                        constants_bind: shadow_scene.view_bind_group(part.pi),
                        textures_bind: &table_binds,
                        color_view: &color_view,
                        depth_view: &depth_view,
                        scissor: part.envelope.scissor,
                        viewport: part.envelope.viewport,
                        cleared: part.envelope.cleared,
                        tile_clear: None,
                        sun_indirect: indirect.as_ref().map(|indirect| SunIndirect {
                            buffer: indirect.buffer,
                            counts: indirect.counts,
                            groups: indirect.groups[part.pi],
                            base: indirect.offsets[part.pi],
                        }),
                        label: "iw4_shadowmap_sun_partition",
                    },
                    static_draws
                        .world_draws
                        .iter()
                        .chain(static_draws.dynamic_draws[part.pi].iter())
                        .chain(static_draws.smodel_draws.iter()),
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
                dynamic: &static_draws.dynamic_draws[pi],
                smodel: &static_draws.smodel_draws,
                revision: static_draws.revisions[pi],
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
            self.cached_sun = (sun.miss == 0 && sun.gpu > 0).then(|| (key, sun.clone()));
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
