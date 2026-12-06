use render_scene::TextureHandle;
use render_scene::{NativeDevice, NativeQueue};
use std::collections::HashSet;
use std::sync::Arc;

use asset_material::TextureData;

use crate::assemble::drawsurf::RuntimeLightmapHandles;

use super::world::WorldScene;

type TessImageSlices<'a> = (
    &'a [Option<TextureHandle>],
    &'a [Option<RuntimeLightmapHandles>],
    &'a [Option<TextureHandle>],
);

pub(crate) const IMAGE_BYTES_PER_OVERLAY_FRAME: u64 = 256 * 1024 * 1024;
pub(crate) const MAX_IMAGE_BYTES_PER_SLICE: u64 = 512 * 1024 * 1024;
pub(crate) const IMAGES_PER_OVERLAY_FRAME: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProbeDebug {
    Flat([u8; 4]),

    Faces,

    Mips { shift: usize },
}

const PROBE_FACE_COLOURS: [[u8; 4]; 6] = [
    [255, 0, 0, 255],
    [0, 255, 255, 255],
    [0, 255, 0, 255],
    [255, 0, 255, 255],
    [0, 0, 255, 255],
    [255, 255, 0, 255],
];

const PROBE_MIP_COLOURS: [[u8; 4]; 8] = [
    [255, 0, 0, 255],
    [255, 128, 0, 255],
    [255, 255, 0, 255],
    [0, 255, 0, 255],
    [0, 255, 255, 255],
    [0, 0, 255, 255],
    [255, 0, 255, 255],
    [255, 255, 255, 255],
];

fn probe_debug_mode() -> Option<ProbeDebug> {
    use std::sync::OnceLock;
    static MODE: OnceLock<Option<ProbeDebug>> = OnceLock::new();
    *MODE.get_or_init(|| {
        let raw = std::env::var("IW4L_PROBE_DEBUG").ok()?;
        match raw.trim() {
            "faces" => {
                diag::warn!(World, "reflection probe A/B: every cube layer flat, +X red -X cyan +Y green -Y magenta +Z blue -Z yellow");
                return Some(ProbeDebug::Faces);
            }
            "mips" => {
                diag::warn!(World, "reflection probe A/B: every mip flat, 0 red 1 orange 2 yellow 3 green 4 cyan 5 blue 6 magenta 7 white");
                return Some(ProbeDebug::Mips { shift: 0 });
            }
            "mips-shift" => {
                diag::warn!(World, "reflection probe A/B: every mip flat, palette rotated by one level (0 white 1 red 2 orange 3 yellow 4 green 5 cyan 6 blue 7 magenta)");
                return Some(ProbeDebug::Mips { shift: 1 });
            }
            _ => {}
        }
        let mut parts = raw.split(',').map(|part| part.trim().parse::<u8>());
        let (Some(Ok(r)), Some(Ok(g)), Some(Ok(b))) = (parts.next(), parts.next(), parts.next())
        else {
            diag::warn!(World, "unparseable IW4L_PROBE_DEBUG={raw:?}; probes unchanged");
            return None;
        };
        diag::warn!(World, "reflection probe A/B: every probe forced to {r},{g},{b},255");
        Some(ProbeDebug::Flat([r, g, b, 255]))
    })
}

fn paint_probe_debug(image: &mut TextureData, mode: ProbeDebug) {
    let size = image.texture_descriptor.size.width;
    let levels = image.texture_descriptor.mip_level_count;
    let Some(data) = image.data.as_mut() else {
        diag::warn!(
            World,
            "IW4L_PROBE_DEBUG: probe cube has no CPU data; left unpainted"
        );
        return;
    };
    let expected: usize = (0..levels)
        .map(|level| {
            let side = (size >> level).max(1) as usize;
            side * side * 4 * 6
        })
        .sum();
    if data.len() != expected {
        diag::warn!(
            World,
            "IW4L_PROBE_DEBUG: probe cube is {} bytes, mip walk of {size}px x{levels} needs {expected}; left unpainted",
            data.len()
        );
        return;
    }
    let mut offset = 0usize;
    for level in 0..levels {
        let side = (size >> level).max(1) as usize;
        let level_bytes = side * side * 4;
        for probe_face_colour in PROBE_FACE_COLOURS[..6usize].iter() {
            let colour = match mode {
                ProbeDebug::Flat(colour) => colour,
                ProbeDebug::Faces => *probe_face_colour,

                ProbeDebug::Mips { shift } if (level as usize) < PROBE_MIP_COLOURS.len() => {
                    let len = PROBE_MIP_COLOURS.len();
                    PROBE_MIP_COLOURS[(level as usize + len - shift % len) % len]
                }
                ProbeDebug::Mips { .. } => [128, 128, 128, 255],
            };
            for texel in data[offset..offset + level_bytes].as_chunks_mut::<4>().0 {
                texel.copy_from_slice(&colour);
            }
            offset += level_bytes;
        }
    }
}

fn image_bytes(image: &TextureData) -> u64 {
    image
        .data
        .as_ref()
        .map(|data| data.len() as u64)
        .unwrap_or(0)
}

/// Sum only the uploads that will actually occur, including debug images
/// when the diagnostic renderer is enabled.
fn lightmap_page_bytes(page: &super::world::WorldLightmap) -> u64 {
    page.primary_image.as_ref().map_or(0, image_bytes)
        + page.secondary_image.as_ref().map_or(0, image_bytes)
        + page.secondary_b_image.as_ref().map_or(0, image_bytes)
        + if render_frame::geometry_diagnostic_enabled() {
            image_bytes(&page.ambient_image)
                + image_bytes(&page.directional_image)
                + image_bytes(&page.sun_mask_image)
        } else {
            0
        }
}

/// GPU images of the common set, by variant, for as long as the common profile
/// stays the same. A new profile drops them all (`use_profile`).
#[derive(Default)]
pub struct ResidentGpuImages {
    profile_id: u64,
    by_variant: std::collections::HashMap<asset_material::ImageVariantId, TextureHandle>,
}

impl ResidentGpuImages {
    fn use_profile(&mut self, profile_id: u64) {
        if self.profile_id != profile_id {
            self.by_variant.clear();
            self.profile_id = profile_id;
        }
    }
}

fn get_live_variant(
    by_variant: &mut std::collections::HashMap<asset_material::ImageVariantId, TextureHandle>,
    variant: asset_material::ImageVariantId,
    device: &NativeDevice,
) -> Option<TextureHandle> {
    let handle = by_variant.get(&variant)?;
    if handle.belongs_to(device.wgpu_device()) {
        Some(handle.clone())
    } else {
        by_variant.remove(&variant);
        None
    }
}

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

struct BackgroundUploadProgress {
    done: Arc<AtomicU32>,
    handed_bytes: Arc<AtomicU64>,
}

struct HighMipSource {
    cache_key: Arc<str>,
    format: gpu_core::wgpu::TextureFormat,
    sampler: Option<gpu_core::wgpu::SamplerDescriptor<'static>>,
    variant: Option<asset_material::ImageVariantId>,
    common_owned: bool,
}

enum DeferredExactPayload {
    CacheKey(HighMipSource),
    Inline(Arc<TextureData>),
}

struct DeferredExactImage {
    payload: DeferredExactPayload,
    variant: Option<asset_material::ImageVariantId>,
    common_owned: bool,
}

struct BackgroundUploadResult {
    exact_handles: Vec<Option<TextureHandle>>,
    exact_tail_only: Vec<bool>,
    high_mip_sources: std::collections::HashMap<u32, HighMipSource>,
    probe_handles: Vec<Option<TextureHandle>>,
    lightmap_handles: Vec<Option<RuntimeLightmapHandles>>,
    new_common_variants: Vec<(asset_material::ImageVariantId, TextureHandle)>,
    deferred_exact: std::collections::HashMap<u32, DeferredExactImage>,
    by_variant: std::collections::HashMap<asset_material::ImageVariantId, TextureHandle>,
    by_identity: std::collections::HashMap<usize, TextureHandle>,
    deferred_count: u32,
    deferred_bytes: u64,
    done: u32,
    skipped: u32,
    reused_handles: u32,
    reused_handle_bytes: u64,
    handed_bytes: u64,
    largest_step_ns: u64,
    largest_step_bytes: u64,
    handoff_ns: u64,
    steps: u64,
    elapsed_ms: f64,
}

#[derive(Default)]
pub struct WorldImageUpload {
    pub done: u32,
    pub total: u32,
    /// Bytes submitted to the native GPU upload queue. The driver may complete
    /// the copies later; this is not a GPU throughput measurement.
    ///
    /// A slot that takes another slot's handle hands nothing over and is not
    /// in here; its bytes are `reused_handle_bytes`.
    pub handed_bytes: u64,
    pub bytes_total: u64,
    /// The longest single handoff, and how big it was. A frame budget can only
    /// be kept to the granularity of the largest thing that cannot be split —
    /// so when a 40 ms slice runs to 227 ms, this is the number that says
    /// whether the budget was ignored or was never keepable.
    pub largest_step_ns: u64,
    pub largest_step_bytes: u64,
    pub handoff_ns: u64,
    pub steps: u64,

    pub skipped: u32,

    pub pipeline_world_materials: Arc<std::collections::HashSet<u16>>,

    pub pipeline_smodel_materials: Arc<std::collections::HashSet<u16>>,
    exact_images: Vec<Option<Arc<TextureData>>>,
    exact_variants: Vec<Option<asset_material::ImageVariantId>>,
    /// Slots that took another slot's handle, and the bytes that saved.
    pub reused_handles: u32,
    pub reused_handle_bytes: u64,
    pub reused_common_handles: u32,
    pub reused_common_bytes: u64,
    /// Handed images that had to be copied because the `Arc` was shared; the
    /// rest of `handed_bytes` was moved.
    pub copied: u32,
    pub copied_bytes: u64,
    exact_handles: Vec<Option<TextureHandle>>,
    exact_tail_only: Vec<bool>,
    high_mip_sources: std::collections::HashMap<u32, HighMipSource>,
    pending_high_mips: std::collections::VecDeque<u32>,
    high_mip_task: Option<async_task::Task<Vec<(u32, HighMipSource, TextureData)>>>,
    exact_common: Vec<bool>,
    common_profile_id: u64,
    probes: Vec<Option<TextureData>>,
    probe_handles: Vec<Option<TextureHandle>>,
    lightmaps: Vec<Option<super::world::WorldLightmap>>,
    lightmap_handles: Vec<Option<RuntimeLightmapHandles>>,
    upload_stage: Option<asset_transport::StageHandle>,
    reachable_exact: HashSet<u32>,
    priority_exact: HashSet<u32>,
    deferred_exact: std::collections::HashMap<u32, DeferredExactImage>,
    uploaded_by_variant: std::collections::HashMap<asset_material::ImageVariantId, TextureHandle>,
    uploaded_by_identity: std::collections::HashMap<usize, TextureHandle>,
    bg_task: Option<(async_task::Task<BackgroundUploadResult>, BackgroundUploadProgress)>,
}

impl WorldImageUpload {
    pub fn unfinished(&self) -> bool {
        self.done < self.total || self.bg_task.is_some()
    }

    pub fn tess_handles(&self) -> TessImageSlices<'_> {
        (
            &self.exact_handles,
            &self.lightmap_handles,
            &self.probe_handles,
        )
    }

    pub fn exact_handles(&self) -> &[Option<TextureHandle>] {
        &self.exact_handles
    }

    pub fn exact_tail_only(&self) -> &[bool] {
        &self.exact_tail_only
    }

    pub fn probe_handles(&self) -> &[Option<TextureHandle>] {
        &self.probe_handles
    }

    pub fn lightmap_handles(&self) -> &[Option<RuntimeLightmapHandles>] {
        &self.lightmap_handles
    }

    pub fn take_stage(&mut self) -> Option<asset_transport::StageHandle> {
        self.upload_stage.take()
    }

    pub fn arm(
        &mut self,
        scene: &mut WorldScene,
        progress: Option<&asset_transport::LoadProgress>,
    ) {
        self.pipeline_world_materials = Arc::new(
            scene
                .batches
                .iter()
                .filter_map(|batch| batch.material)
                .filter_map(|id| {
                    scene
                        .runtime_material_catalog
                        .derived(id)
                        .map(|material| material.asset_id.0)
                })
                .collect(),
        );
        self.pipeline_smodel_materials = Arc::new(
            scene
                .static_model_meshes
                .iter()
                .chain(scene.sky_models.iter())
                .flat_map(|mesh| mesh.surface_materials())
                .flatten()
                .filter_map(|id| {
                    scene
                        .runtime_material_catalog
                        .derived(id)
                        .map(|material| material.asset_id.0)
                })
                .collect(),
        );
        self.exact_images = std::mem::take(&mut scene.exact_material_images);
        self.exact_common = std::mem::take(&mut scene.exact_material_common);
        self.exact_common.resize(self.exact_images.len(), false);
        self.common_profile_id = scene.common_profile_id;
        self.exact_variants = std::mem::take(&mut scene.exact_material_variants);
        self.exact_variants.resize(self.exact_images.len(), None);
        self.reused_handles = 0;
        self.reused_handle_bytes = 0;
        self.copied = 0;
        self.copied_bytes = 0;
        self.exact_handles = vec![None; self.exact_images.len()];
        self.exact_tail_only = vec![false; self.exact_images.len()];
        self.high_mip_sources.clear();
        self.pending_high_mips.clear();
        self.high_mip_task = None;
        self.reachable_exact = reachable_exact_image_slots(
            &scene.runtime_material_catalog,
            &scene.exact_material_names,
        );
        self.priority_exact = priority_exact_image_slots(
            &scene.runtime_material_catalog,
            &scene.exact_material_names,
            &self.exact_common,
            &self.pipeline_world_materials,
            &self.pipeline_smodel_materials,
        );
        self.deferred_exact.clear();
        self.uploaded_by_variant.clear();
        self.uploaded_by_identity.clear();

        for slot in scene
            .primary_light_attenuation
            .iter()
            .filter_map(|light| light.image)
            .chain(scene.dynamic_light.and_then(|light| light.attenuation.image))
            .chain(scene.outdoor_image)
        {
            self.reachable_exact.insert(slot);
            self.priority_exact.insert(slot);
        }
        if let Some(sun) = scene.sun_effects {
            for slot in sun.sprite_image.into_iter().chain(sun.flare_image) {
                self.reachable_exact.insert(slot);
                self.priority_exact.insert(slot);
            }
            self.pipeline_world_materials = Arc::new({
                let mut set = (*self.pipeline_world_materials).clone();
                for material in [sun.sprite_material, sun.flare_material]
                    .into_iter()
                    .flatten()
                {
                    if let Ok(id) = u16::try_from(material) {
                        set.insert(id);
                    }
                }
                set
            });
        }
        self.probes = std::mem::take(&mut scene.reflection_probes);
        self.probe_handles = vec![None; self.probes.len()];
        self.lightmaps = std::mem::take(&mut scene.lightmaps);
        self.lightmap_handles = vec![None; self.lightmaps.len()];
        self.total = (self.exact_images.len()
            + self.probes.len()
            + self.lightmaps.iter().filter(|page| page.is_some()).count())
            as u32;
        self.done = 0;
        self.skipped = 0;
        self.reused_common_handles = 0;
        self.reused_common_bytes = 0;
        self.handed_bytes = 0;
        self.bytes_total = self
            .exact_images
            .iter()
            .flatten()
            .map(|image| image_bytes(image))
            .sum::<u64>()
            + self.probes.iter().flatten().map(image_bytes).sum::<u64>()
            + self
                .lightmaps
                .iter()
                .flatten()
                .map(lightmap_page_bytes)
                .sum::<u64>();
        self.bg_task = None;
        // A rearm after a load that never got here leaves the old handle
        // behind; it was interrupted, not finished.
        if let Some(stage) = self.upload_stage.take() {
            stage.cancel();
        }
        if let Some(progress) = progress {
            self.upload_stage = Some(progress.begin(
                asset_transport::StageId::WorldImages,
                Some(u64::from(self.total)),
            ));
        }
    }

    pub fn until(
        &mut self,
        device: &NativeDevice,
        queue: &NativeQueue,
        common: &mut ResidentGpuImages,
        deadline: Option<std::time::Instant>,
        _max_this_frame: u32,
        _paced_byte_budget: u64,
    ) -> bool {
        if !self.unfinished() {
            return true;
        }
        common.use_profile(self.common_profile_id);
        if self.bg_task.is_none() {
            let common_by_variant = &mut common.by_variant;
            let mut exact_images = std::mem::take(&mut self.exact_images);
            let exact_variants = std::mem::take(&mut self.exact_variants);
            let exact_common = std::mem::take(&mut self.exact_common);
            let mut exact_handles = std::mem::take(&mut self.exact_handles);
            let probes = std::mem::take(&mut self.probes);
            let mut probe_handles = std::mem::take(&mut self.probe_handles);
            let lightmaps = std::mem::take(&mut self.lightmaps);
            let mut lightmap_handles = std::mem::take(&mut self.lightmap_handles);
            let reachable_exact = std::mem::take(&mut self.reachable_exact);
            let priority_exact = std::mem::take(&mut self.priority_exact);
            let eager_all = std::env::var_os("IW4L_EAGER_TEX_UPLOAD").is_some();
            let common_profile_id = self.common_profile_id;

            // Resolve hits against already-resident common GPU textures on the
            // main thread before moving the remaining images to the worker.
            let mut pre_done: u32 = 0;
            let mut pre_reused: u32 = 0;
            let mut pre_reused_bytes: u64 = 0;
            let mut pre_reused_common: u32 = 0;
            let mut pre_reused_common_bytes: u64 = 0;
            if common_profile_id != 0 {
                for slot_idx in 0..exact_images.len() {
                    let slot = slot_idx as u32;
                    if !reachable_exact.is_empty() && !reachable_exact.contains(&slot) {
                        continue;
                    }
                    if !exact_common[slot_idx] {
                        continue;
                    }
                    let Some(variant) = exact_variants[slot_idx] else {
                        continue;
                    };
                    if let Some(handle) = get_live_variant(common_by_variant, variant, device) {
                        if let Some(image) = exact_images[slot_idx].take() {
                            let bytes = image_bytes(&image);
                            exact_handles[slot_idx] = Some(handle);
                            pre_done = pre_done.saturating_add(1);
                            pre_reused = pre_reused.saturating_add(1);
                            pre_reused_bytes = pre_reused_bytes.saturating_add(bytes);
                            pre_reused_common = pre_reused_common.saturating_add(1);
                            pre_reused_common_bytes = pre_reused_common_bytes.saturating_add(bytes);
                        }
                    }
                }
            }
            self.reused_common_handles = pre_reused_common;
            self.reused_common_bytes = pre_reused_common_bytes;

            let progress_done = Arc::new(AtomicU32::new(pre_done));
            let progress_bytes = Arc::new(AtomicU64::new(0));
            let worker_done = Arc::clone(&progress_done);
            let worker_bytes = Arc::clone(&progress_bytes);
            let wgpu_dev = device.wgpu_device().clone();
            let wgpu_queue = queue.clone();

            let task = assets::spawn_load(async move {
                let started = std::time::Instant::now();
                let mut local_samplers = gpu_core::texture::SamplerCache::default();
                let mut uploader = gpu_core::texture::BatchedTextureUploader::new(
                    &wgpu_dev,
                    &wgpu_queue,
                    &mut local_samplers,
                );
                let mut by_identity: std::collections::HashMap<usize, TextureHandle> =
                    std::collections::HashMap::new();
                let mut by_variant: std::collections::HashMap<
                    asset_material::ImageVariantId,
                    TextureHandle,
                > = std::collections::HashMap::new();
                let mut new_common_variants = Vec::new();
                let mut deferred_exact: std::collections::HashMap<u32, DeferredExactImage> =
                    std::collections::HashMap::new();
                let mut exact_tail_only = vec![false; exact_handles.len()];
                let mut high_mip_sources: std::collections::HashMap<u32, HighMipSource> =
                    std::collections::HashMap::new();
                let mut deferred_count: u32 = 0;
                let mut deferred_bytes: u64 = 0;

                let mut done = pre_done;
                let mut skipped: u32 = 0;
                let mut reused_handles = pre_reused;
                let mut reused_handle_bytes = pre_reused_bytes;
                let mut handed_bytes: u64 = 0;
                let mut largest_step_ns: u64 = 0;
                let mut largest_step_bytes: u64 = 0;
                let mut handoff_ns: u64 = 0;
                let mut steps: u64 = 0;

                let mut note = |took: std::time::Duration, bytes: u64| {
                    let ns = u64::try_from(took.as_nanos()).unwrap_or(u64::MAX);
                    steps = steps.saturating_add(1);
                    handoff_ns = handoff_ns.saturating_add(ns);
                    if ns > largest_step_ns {
                        largest_step_ns = ns;
                        largest_step_bytes = bytes;
                    }
                };

                for (slot_idx, image_slot) in exact_images.into_iter().enumerate() {
                    if exact_handles[slot_idx].is_some() {
                        continue;
                    }
                    let slot = slot_idx as u32;
                    if !reachable_exact.is_empty() && !reachable_exact.contains(&slot) {
                        done = done.saturating_add(1);
                        skipped = skipped.saturating_add(1);
                        worker_done.store(done, Ordering::Relaxed);
                        continue;
                    }
                    let Some(image) = image_slot else {
                        done = done.saturating_add(1);
                        worker_done.store(done, Ordering::Relaxed);
                        continue;
                    };
                    let bytes = image_bytes(&image);
                    let identity = Arc::as_ptr(&image) as usize;
                    let variant = exact_variants[slot_idx];
                    let common_owned = exact_common[slot_idx];

                    let high_mip_source = image.high_mip_cache_key.as_ref().map(|key| HighMipSource {
                        cache_key: Arc::clone(key),
                        format: image.texture_descriptor.format,
                        sampler: image.sampler.clone(),
                        variant,
                        common_owned,
                    });

                    if !eager_all && !priority_exact.contains(&slot) {
                        let payload = match high_mip_source {
                            Some(src) => DeferredExactPayload::CacheKey(src),
                            None => DeferredExactPayload::Inline(image),
                        };
                        deferred_exact.insert(
                            slot,
                            DeferredExactImage {
                                payload,
                                variant,
                                common_owned,
                            },
                        );
                        deferred_count = deferred_count.saturating_add(1);
                        deferred_bytes = deferred_bytes.saturating_add(bytes);
                        done = done.saturating_add(1);
                        worker_done.store(done, Ordering::Relaxed);
                        continue;
                    }

                    let is_tail = high_mip_source.is_some();
                    if let Some(src) = high_mip_source {
                        exact_tail_only[slot_idx] = true;
                        high_mip_sources.insert(slot, src);
                    }

                    if let Some(handle) = by_identity.get(&identity).cloned() {
                        if let Some(v) = variant {
                            by_variant.insert(v, handle.clone());
                            if !is_tail && common_owned && common_profile_id != 0 {
                                new_common_variants.push((v, handle.clone()));
                            }
                        }
                        exact_handles[slot_idx] = Some(handle);
                        reused_handles = reused_handles.saturating_add(1);
                        reused_handle_bytes = reused_handle_bytes.saturating_add(bytes);
                        done = done.saturating_add(1);
                        worker_done.store(done, Ordering::Relaxed);
                        continue;
                    }
                    if let Some(v) = variant {
                        if let Some(handle) = by_variant.get(&v).cloned() {
                            if !is_tail && common_owned && common_profile_id != 0 {
                                new_common_variants.push((v, handle.clone()));
                            }
                            by_identity.insert(identity, handle.clone());
                            exact_handles[slot_idx] = Some(handle);
                            reused_handles = reused_handles.saturating_add(1);
                            reused_handle_bytes = reused_handle_bytes.saturating_add(bytes);
                            done = done.saturating_add(1);
                            worker_done.store(done, Ordering::Relaxed);
                            continue;
                        }
                    }

                    let step = std::time::Instant::now();
                    let handle = upload_shared_image(&mut uploader, image);
                    note(step.elapsed(), bytes);
                    by_identity.insert(identity, handle.clone());
                    if let Some(v) = variant {
                        by_variant.insert(v, handle.clone());
                        if !is_tail && common_owned && common_profile_id != 0 {
                            new_common_variants.push((v, handle.clone()));
                        }
                    }
                    exact_handles[slot_idx] = Some(handle);
                    handed_bytes = handed_bytes.saturating_add(bytes);
                    done = done.saturating_add(1);
                    worker_done.store(done, Ordering::Relaxed);
                    worker_bytes.store(handed_bytes, Ordering::Relaxed);
                    if done.is_multiple_of(1024) {
                        diag::trim_allocator_memory();
                    }
                }

                for (probe_idx, image_slot) in probes.into_iter().enumerate() {
                    let bytes = image_slot.as_ref().map(image_bytes).unwrap_or(0);
                    let step = std::time::Instant::now();
                    probe_handles[probe_idx] = image_slot.map(|mut image| {
                        if let Some(mode) = probe_debug_mode() {
                            paint_probe_debug(&mut image, mode);
                        }
                        upload_native_image(&mut uploader, image)
                    });
                    note(step.elapsed(), bytes);
                    handed_bytes = handed_bytes.saturating_add(bytes);
                    done = done.saturating_add(1);
                    worker_done.store(done, Ordering::Relaxed);
                    worker_bytes.store(handed_bytes, Ordering::Relaxed);
                }

                for (lm_idx, page_slot) in lightmaps.into_iter().enumerate() {
                    let bytes = page_slot.as_ref().map_or(0, lightmap_page_bytes);
                    let step = std::time::Instant::now();
                    lightmap_handles[lm_idx] = page_slot.map(|lightmap| {
                        diag::info!(
                            World,
                            "world lightmap[{}]: secondary={} 2x{}x{} mask={} {}x{}",
                            lm_idx,
                            lightmap.ambient_source_name,
                            lightmap.ambient_size.x,
                            lightmap.ambient_size.y,
                            lightmap.sun_mask_source_name,
                            lightmap.sun_mask_size.x,
                            lightmap.sun_mask_size.y
                        );
                        RuntimeLightmapHandles {
                            primary: lightmap
                                .primary_image
                                .map(|image| upload_native_image(&mut uploader, image)),
                            secondary: lightmap
                                .secondary_image
                                .map(|image| upload_native_image(&mut uploader, image)),
                            secondary_b: lightmap
                                .secondary_b_image
                                .map(|image| upload_native_image(&mut uploader, image)),
                            ambient_diagnostic: render_frame::geometry_diagnostic_enabled()
                                .then(|| upload_native_image(&mut uploader, lightmap.ambient_image)),
                            directional_diagnostic: render_frame::geometry_diagnostic_enabled()
                                .then(|| {
                                    upload_native_image(&mut uploader, lightmap.directional_image)
                                }),
                            sun_mask_diagnostic: render_frame::geometry_diagnostic_enabled()
                                .then(|| {
                                    upload_native_image(&mut uploader, lightmap.sun_mask_image)
                                }),
                        }
                    });
                    note(step.elapsed(), bytes);
                    handed_bytes = handed_bytes.saturating_add(bytes);
                    if lightmap_handles[lm_idx].is_some() {
                        done = done.saturating_add(1);
                    }
                    worker_done.store(done, Ordering::Relaxed);
                    worker_bytes.store(handed_bytes, Ordering::Relaxed);
                }

                uploader.flush();
                diag::trim_allocator_memory();
                BackgroundUploadResult {
                    exact_handles,
                    exact_tail_only,
                    high_mip_sources,
                    probe_handles,
                    lightmap_handles,
                    new_common_variants,
                    deferred_exact,
                    by_variant,
                    by_identity,
                    deferred_count,
                    deferred_bytes,
                    done,
                    skipped,
                    reused_handles,
                    reused_handle_bytes,
                    handed_bytes,
                    largest_step_ns,
                    largest_step_bytes,
                    handoff_ns,
                    steps,
                    elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
                }
            });

            self.bg_task = Some((
                task,
                BackgroundUploadProgress {
                    done: progress_done,
                    handed_bytes: progress_bytes,
                },
            ));
        }

        let Some((task, progress)) = self.bg_task.as_mut() else {
            return true;
        };
        let ready = if deadline.is_some() {
            futures_lite::future::block_on(futures_lite::future::poll_once(task))
        } else {
            Some(futures_lite::future::block_on(task))
        };
        let Some(res) = ready else {
            self.done = progress.done.load(Ordering::Relaxed);
            self.handed_bytes = progress.handed_bytes.load(Ordering::Relaxed);
            self.sync_stage();
            return false;
        };
        self.bg_task = None;
        self.exact_handles = res.exact_handles;
        self.exact_tail_only = res.exact_tail_only;
        self.high_mip_sources = res.high_mip_sources;
        self.probe_handles = res.probe_handles;
        self.lightmap_handles = res.lightmap_handles;
        self.deferred_exact = res.deferred_exact;
        self.uploaded_by_variant = res.by_variant;
        self.uploaded_by_identity = res.by_identity;
        for (variant, handle) in res.new_common_variants {
            common.by_variant.insert(variant, handle);
        }
        self.done = res.done;
        self.skipped = res.skipped;
        self.reused_handles = res.reused_handles;
        self.reused_handle_bytes = res.reused_handle_bytes;
        self.handed_bytes = res.handed_bytes;
        self.largest_step_ns = res.largest_step_ns;
        self.largest_step_bytes = res.largest_step_bytes;
        self.handoff_ns = res.handoff_ns;
        self.steps = res.steps;
        let gib_s = if res.elapsed_ms > 0.0 {
            (res.handed_bytes as f64 / (1024.0 * 1024.0 * 1024.0)) / (res.elapsed_ms / 1000.0)
        } else {
            0.0
        };
        diag::info!(
            World,
            "world_images background upload finished: done={}/{} skipped={} reused={} deferred={}/{:.1}MiB handed_bytes={} elapsed_ms={:.1} throughput_gib_s={gib_s:.2}",
            self.done,
            self.total,
            self.skipped,
            self.reused_handles,
            res.deferred_count,
            res.deferred_bytes as f64 / (1024.0 * 1024.0),
            self.handed_bytes,
            res.elapsed_ms,
        );
        if let Some(stage) = self.upload_stage.take() {
            diag::trim_allocator_memory();
            stage.set_completed(u64::from(self.done));
            stage.set_bytes(self.handed_bytes);
            stage.done();
        }
        true
    }

    pub fn service_on_demand(
        &mut self,
        device: &NativeDevice,
        queue: &NativeQueue,
        common: &mut ResidentGpuImages,
    ) -> bool {
        if self.deferred_exact.is_empty()
            && self.high_mip_sources.is_empty()
            && self.pending_high_mips.is_empty()
            && self.high_mip_task.is_none()
        {
            return false;
        }
        let requested = render_scene::drain_requested_material_images();
        for slot in requested {
            if self.deferred_exact.contains_key(&slot) || self.high_mip_sources.contains_key(&slot)
            {
                self.pending_high_mips.push_back(slot);
            }
        }

        let mut ready_high_mips: Vec<(u32, HighMipSource, TextureData)> = Vec::new();
        if let Some(task) = self.high_mip_task.as_mut()
            && let Some(decoded) =
                futures_lite::future::block_on(futures_lite::future::poll_once(task))
        {
            self.high_mip_task = None;
            ready_high_mips = decoded;
        }

        let mut immediate_deferred: Vec<u32> = Vec::new();
        let mut to_spawn_high_mip: Vec<(u32, HighMipSource)> = Vec::new();
        let mut remaining_queue = std::collections::VecDeque::new();
        const HIGH_MIP_BATCH: usize = 16;
        while let Some(slot) = self.pending_high_mips.pop_front() {
            if self.deferred_exact.contains_key(&slot) {
                immediate_deferred.push(slot);
            } else if self.high_mip_task.is_none()
                && to_spawn_high_mip.len() < HIGH_MIP_BATCH
                && let Some(src) = self.high_mip_sources.remove(&slot)
            {
                to_spawn_high_mip.push((slot, src));
            } else if self.high_mip_sources.contains_key(&slot) {
                remaining_queue.push_back(slot);
            }
        }
        self.pending_high_mips = remaining_queue;

        if !to_spawn_high_mip.is_empty() {
            self.high_mip_task = Some(assets::spawn_load(async move {
                let mut out = Vec::with_capacity(to_spawn_high_mip.len());
                for (slot, src) in to_spawn_high_mip {
                    if let Some(tex) = asset_material::load_high_mip_texture(
                        &src.cache_key,
                        src.format,
                        src.sampler.clone(),
                    ) {
                        out.push((slot, src, tex));
                    }
                }
                out
            }));
        }

        if immediate_deferred.is_empty() && ready_high_mips.is_empty() {
            return false;
        }

        let mut local_samplers = gpu_core::texture::SamplerCache::default();
        let mut uploader = gpu_core::texture::BatchedTextureUploader::new(
            device.wgpu_device(),
            queue,
            &mut local_samplers,
        );
        let mut uploaded_any = false;
        let mut deferred_count: u32 = 0;
        let mut promoted_count: u32 = 0;
        let mut bytes: u64 = 0;
        let started = std::time::Instant::now();

        for slot in immediate_deferred {
            let slot_idx = slot as usize;
            if slot_idx >= self.exact_handles.len() || self.exact_handles[slot_idx].is_some() {
                let _ = self.deferred_exact.remove(&slot);
                continue;
            }
            let Some(def) = self.deferred_exact.remove(&slot) else {
                continue;
            };
            let handle = match def.payload {
                DeferredExactPayload::CacheKey(src) => {
                    if let Some(v) = src.variant
                        && let Some(h) = get_live_variant(&mut common.by_variant, v, device)
                    {
                        Some(h)
                    } else if let Some(tex) = asset_material::load_high_mip_texture(
                        &src.cache_key,
                        src.format,
                        src.sampler,
                    ) {
                        bytes = bytes.saturating_add(image_bytes(&tex));
                        Some(upload_native_image(&mut uploader, tex))
                    } else {
                        None
                    }
                }
                DeferredExactPayload::Inline(image) => {
                    let identity = Arc::as_ptr(&image) as usize;
                    let h = if let Some(h) = self.uploaded_by_identity.get(&identity).cloned() {
                        h
                    } else if let Some(v) = def.variant
                        && let Some(h) = self.uploaded_by_variant.get(&v).cloned()
                    {
                        h
                    } else if def.common_owned
                        && self.common_profile_id != 0
                        && let Some(v) = def.variant
                        && let Some(h) = get_live_variant(&mut common.by_variant, v, device)
                    {
                        h
                    } else {
                        bytes = bytes.saturating_add(image_bytes(&image));
                        upload_shared_image(&mut uploader, image)
                    };
                    self.uploaded_by_identity.insert(identity, h.clone());
                    Some(h)
                }
            };
            if let Some(handle) = handle {
                if let Some(v) = def.variant {
                    self.uploaded_by_variant.insert(v, handle.clone());
                    if def.common_owned && self.common_profile_id != 0 {
                        common.by_variant.insert(v, handle.clone());
                    }
                }
                self.exact_handles[slot_idx] = Some(handle);
                if slot_idx < self.exact_tail_only.len() {
                    self.exact_tail_only[slot_idx] = false;
                }
                deferred_count = deferred_count.saturating_add(1);
                uploaded_any = true;
            }
        }

        for (slot, src, tex) in ready_high_mips {
            let slot_idx = slot as usize;
            if slot_idx >= self.exact_handles.len() {
                continue;
            }
            let handle = if let Some(v) = src.variant
                && src.common_owned
                && self.common_profile_id != 0
                && let Some(h) = get_live_variant(&mut common.by_variant, v, device)
            {
                h
            } else {
                bytes = bytes.saturating_add(image_bytes(&tex));
                upload_native_image(&mut uploader, tex)
            };
            if let Some(v) = src.variant {
                self.uploaded_by_variant.insert(v, handle.clone());
                if src.common_owned && self.common_profile_id != 0 {
                    common.by_variant.insert(v, handle.clone());
                }
            }
            self.exact_handles[slot_idx] = Some(handle);
            if slot_idx < self.exact_tail_only.len() {
                self.exact_tail_only[slot_idx] = false;
            }
            promoted_count = promoted_count.saturating_add(1);
            uploaded_any = true;
        }

        if uploaded_any {
            uploader.flush();
            diag::info!(
                World,
                "world_images on-demand stream: deferred={} high_mip={} bytes={:.2}MiB elapsed={:.2}ms remaining(deferred={},high_mip={})",
                deferred_count,
                promoted_count,
                bytes as f64 / (1024.0 * 1024.0),
                started.elapsed().as_secs_f64() * 1000.0,
                self.deferred_exact.len(),
                self.high_mip_sources.len(),
            );
        }
        uploaded_any
    }

    fn sync_stage(&self) {
        if let Some(stage) = &self.upload_stage {
            stage.set_completed(u64::from(self.done));
            stage.set_bytes(self.handed_bytes);
        }
    }
}

fn reachable_exact_image_slots(
    catalog: &crate::assemble::drawsurf::RuntimeMaterialCatalog,
    names: &[String],
) -> HashSet<u32> {
    let mut ids = HashSet::new();
    for (index, name) in names.iter().enumerate() {
        if name.starts_with('$') {
            ids.insert(index as u32);
        }
    }
    for material in &catalog.parts().materials {
        for (_, texture) in &material.textures {
            if let Some(binding) = texture {
                ids.insert(binding.image.0);
            }
        }
    }
    if ids.is_empty() {
        ids.extend(0..names.len() as u32);
    }
    ids
}

/// Slots needed immediately for map load: all map-local textures, system `$`
/// textures, world/smodel/sky materials, and all non-`mc/` (2D/UI/HUD/FX/wc)
/// materials. Only `exact_common` textures exclusively referenced by `mc/`
/// (unequipped dynamic weapons, viewmodels, character skins) are deferred for
/// on-demand GPU upload.
fn priority_exact_image_slots(
    catalog: &crate::assemble::drawsurf::RuntimeMaterialCatalog,
    names: &[String],
    exact_common: &[bool],
    world_materials: &HashSet<u16>,
    smodel_materials: &HashSet<u16>,
) -> HashSet<u32> {
    let mut ids = HashSet::new();
    for (index, name) in names.iter().enumerate() {
        if name.starts_with('$') || !exact_common.get(index).copied().unwrap_or(false) {
            ids.insert(index as u32);
        }
    }
    for material in &catalog.parts().materials {
        let is_priority_mat = world_materials.contains(&material.asset_id.0)
            || smodel_materials.contains(&material.asset_id.0)
            || !material.name.starts_with("mc/");
        if !is_priority_mat {
            continue;
        }
        for (_, texture) in &material.textures {
            if let Some(binding) = texture {
                ids.insert(binding.image.0);
            }
        }
    }
    ids
}

fn film_capture_retain_cpu() -> bool {
    static RETAIN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *RETAIN.get_or_init(|| std::env::var_os("IW4L_FILM_CAPTURE").is_some())
}

fn upload_native_image(
    uploader: &mut gpu_core::texture::BatchedTextureUploader<'_>,
    texture: TextureData,
) -> TextureHandle {
    uploader.push_shared(gpu_core::texture::TextureUpload {
        descriptor: texture.texture_descriptor,
        data: texture.data,
        data_order: texture.data_order,
        view: texture.texture_view_descriptor,
        sampler: texture.sampler,
        retain_cpu: texture.retain_cpu || film_capture_retain_cpu(),
    })
}

// Keep the original image alive only for CPU consumers (e.g. film capture).
// The GPU upload reads its bytes directly, including when common assets share it.
struct SharedImageTexels(Arc<TextureData>);

impl AsRef<[u8]> for SharedImageTexels {
    fn as_ref(&self) -> &[u8] {
        self.0.data.as_deref().expect("shared image has texels")
    }
}

fn upload_shared_image(
    uploader: &mut gpu_core::texture::BatchedTextureUploader<'_>,
    texture: Arc<TextureData>,
) -> TextureHandle {
    uploader.push_shared(gpu_core::texture::TextureUpload {
        descriptor: texture.texture_descriptor.clone(),
        data: texture
            .data
            .as_ref()
            .map(|_| SharedImageTexels(texture.clone())),
        data_order: texture.data_order,
        view: texture.texture_view_descriptor.clone(),
        sampler: texture.sampler.clone(),
        retain_cpu: texture.retain_cpu || film_capture_retain_cpu(),
    })
}
