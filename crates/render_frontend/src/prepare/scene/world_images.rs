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

pub(crate) fn overlay_count_byte_capped(
    count: u32,
    bytes: u64,
    max_count: u32,
    byte_budget: u64,
) -> bool {
    count >= max_count && bytes >= byte_budget
}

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

    fn get_live(
        &mut self,
        variant: asset_material::ImageVariantId,
        device: &NativeDevice,
    ) -> Option<TextureHandle> {
        let handle = self.by_variant.get(&variant)?;
        if handle.belongs_to(device.wgpu_device()) {
            Some(handle.clone())
        } else {
            self.by_variant.remove(&variant);
            None
        }
    }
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
    /// One asset per prepared variant. Two catalog slots that hold the same
    /// variant hold byte-identical images with the same sampler and colour
    /// space; allocating each separately uploads the same
    /// texture twice and keeps two copies of it resident, so the second slot
    /// takes a clone of the first one's handle and drops its own copy.
    exact_by_variant: std::collections::HashMap<asset_material::ImageVariantId, TextureHandle>,
    // Weak headers prevent pointer reuse without retaining pixel buffers.
    exact_by_image: std::collections::HashMap<usize, (std::sync::Weak<TextureData>, TextureHandle)>,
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
    exact_common: Vec<bool>,
    common_profile_id: u64,
    common_texels_released: bool,
    exact_at: usize,
    probes: Vec<Option<TextureData>>,
    probe_handles: Vec<Option<TextureHandle>>,
    probe_at: usize,
    lightmaps: Vec<Option<super::world::WorldLightmap>>,
    lightmap_handles: Vec<Option<RuntimeLightmapHandles>>,
    lightmap_at: usize,
    upload_stage: Option<asset_transport::StageHandle>,
    reachable_exact: HashSet<u32>,
}

impl WorldImageUpload {
    pub fn unfinished(&self) -> bool {
        self.done < self.total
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
        self.common_texels_released = false;
        self.exact_variants = std::mem::take(&mut scene.exact_material_variants);
        self.exact_variants.resize(self.exact_images.len(), None);
        self.exact_by_variant.clear();
        self.exact_by_image.clear();
        self.reused_handles = 0;
        self.reused_handle_bytes = 0;
        self.copied = 0;
        self.copied_bytes = 0;
        self.exact_handles = vec![None; self.exact_images.len()];
        self.reachable_exact = reachable_exact_image_slots(
            &scene.runtime_material_catalog,
            &scene.exact_material_names,
        );

        self.reachable_exact.extend(
            scene
                .primary_light_attenuation
                .iter()
                .filter_map(|light| light.image),
        );
        self.reachable_exact.extend(
            scene
                .dynamic_light
                .and_then(|light| light.attenuation.image),
        );
        self.reachable_exact.extend(scene.outdoor_image);
        if let Some(sun) = scene.sun_effects {
            self.reachable_exact.extend(sun.sprite_image);
            self.reachable_exact.extend(sun.flare_image);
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
        self.exact_at = 0;
        self.probe_at = 0;
        self.lightmap_at = 0;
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

    /// One handoff that could not be interrupted. Kept as a maximum rather
    /// than a histogram: the question is what the smallest keepable budget is,
    /// and that is the largest step, not its distribution.
    fn note_step(&mut self, took: std::time::Duration, bytes: u64) {
        let ns = u64::try_from(took.as_nanos()).unwrap_or(u64::MAX);
        self.steps = self.steps.saturating_add(1);
        self.handoff_ns = self.handoff_ns.saturating_add(ns);
        if ns > self.largest_step_ns {
            self.largest_step_ns = ns;
            self.largest_step_bytes = bytes;
        }
    }

    pub fn until(
        &mut self,
        device: &NativeDevice,
        queue: &NativeQueue,
        common: &mut ResidentGpuImages,
        deadline: Option<std::time::Instant>,
        max_this_frame: u32,
        paced_byte_budget: u64,
    ) -> bool {
        common.use_profile(self.common_profile_id);
        let start_done = self.done;
        let start_bytes = self.handed_bytes;
        let byte_budget = if max_this_frame == u32::MAX {
            u64::MAX
        } else {
            paced_byte_budget
        };
        let capped = |done: u32, bytes: u64| {
            deadline.is_some_and(|end| std::time::Instant::now() >= end)
                || overlay_count_byte_capped(
                    done.saturating_sub(start_done),
                    bytes.saturating_sub(start_bytes),
                    max_this_frame,
                    byte_budget,
                )
        };
        let mut stepped = false;
        while self.exact_at < self.exact_images.len() {
            if stepped && capped(self.done, self.handed_bytes) {
                return false;
            }
            let image = self.exact_images[self.exact_at].take();
            let slot = self.exact_at as u32;
            if !self.reachable_exact.is_empty() && !self.reachable_exact.contains(&slot) {
                self.exact_at += 1;
                self.done = self.done.saturating_add(1);
                self.skipped = self.skipped.saturating_add(1);
                stepped = true;
                self.sync_stage();
                continue;
            }
            let bytes = image.as_ref().map(|image| image_bytes(image)).unwrap_or(0);
            let step = std::time::Instant::now();
            let mut handed = bytes;
            let variant = self.exact_variants[self.exact_at];
            let common_owned = self.exact_common[self.exact_at];
            self.exact_handles[self.exact_at] = image.map(|image| {
                let identity = Arc::as_ptr(&image) as usize;
                if let Some((_, handle)) = self.exact_by_image.get(&identity) {
                    let handle = handle.clone();
                    if let Some(variant) = variant {
                        self.exact_by_variant.insert(variant, handle.clone());
                        if common_owned && self.common_profile_id != 0 {
                            common.by_variant.insert(variant, handle.clone());
                        }
                    }
                    self.reused_handles = self.reused_handles.saturating_add(1);
                    self.reused_handle_bytes = self.reused_handle_bytes.saturating_add(bytes);
                    handed = 0;
                    return handle;
                }
                // A slot whose variant is already an asset takes that handle
                // and lets its own copy go: the two are the same texels under
                // the same sampler, and a second `add` is a second texture.
                let Some(variant) = variant else {
                    let weak = Arc::downgrade(&image);
                    let handle = upload_shared_image(device, queue, image);
                    self.exact_by_image.insert(identity, (weak, handle.clone()));
                    return handle;
                };
                if let Some(handle) = self.exact_by_variant.get(&variant) {
                    if common_owned && self.common_profile_id != 0 {
                        common.by_variant.insert(variant, handle.clone());
                    }
                    self.reused_handles = self.reused_handles.saturating_add(1);
                    self.reused_handle_bytes = self.reused_handle_bytes.saturating_add(bytes);
                    // Nothing was handed to the upload queue: the slot took a
                    // handle that already existed.
                    handed = 0;
                    self.exact_by_image
                        .insert(identity, (Arc::downgrade(&image), handle.clone()));
                    return handle.clone();
                }
                if common_owned
                    && self.common_profile_id != 0
                    && let Some(handle) = common.get_live(variant, device)
                {
                    self.reused_handles = self.reused_handles.saturating_add(1);
                    self.reused_handle_bytes = self.reused_handle_bytes.saturating_add(bytes);
                    self.reused_common_handles = self.reused_common_handles.saturating_add(1);
                    self.reused_common_bytes = self.reused_common_bytes.saturating_add(bytes);
                    handed = 0;
                    self.exact_by_variant.insert(variant, handle.clone());
                    self.exact_by_image
                        .insert(identity, (Arc::downgrade(&image), handle.clone()));
                    return handle;
                }
                let weak = Arc::downgrade(&image);
                let handle = upload_shared_image(device, queue, image);
                self.exact_by_image.insert(identity, (weak, handle.clone()));
                if common_owned && self.common_profile_id != 0 {
                    common.by_variant.insert(variant, handle.clone());
                }
                self.exact_by_variant.insert(variant, handle.clone());
                handle
            });
            self.handed_bytes += handed;
            self.note_step(step.elapsed(), handed);
            self.exact_at += 1;
            self.done = self.done.saturating_add(1);
            stepped = true;
            self.sync_stage();
        }
        while self.probe_at < self.probes.len() {
            if stepped && capped(self.done, self.handed_bytes) {
                return false;
            }
            let image = self.probes[self.probe_at].take();
            let bytes = image.as_ref().map(image_bytes).unwrap_or(0);
            self.handed_bytes += bytes;
            let step = std::time::Instant::now();
            self.probe_handles[self.probe_at] = image.map(|mut image| {
                if let Some(mode) = probe_debug_mode() {
                    paint_probe_debug(&mut image, mode);
                }
                upload_native_image(device, queue, image)
            });
            self.note_step(step.elapsed(), bytes);
            self.probe_at += 1;
            self.done = self.done.saturating_add(1);
            stepped = true;
            self.sync_stage();
        }
        while self.lightmap_at < self.lightmaps.len() {
            if stepped && capped(self.done, self.handed_bytes) {
                return false;
            }
            let page = self.lightmaps[self.lightmap_at].take();
            let bytes = page.as_ref().map_or(0, lightmap_page_bytes);
            let step = std::time::Instant::now();
            self.lightmap_handles[self.lightmap_at] = page.map(|lightmap| {
                diag::info!(
                    World,
                    "world lightmap[{}]: secondary={} 2x{}x{} mask={} {}x{}",
                    self.lightmap_at,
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
                        .map(|image| upload_native_image(device, queue, image)),
                    secondary: lightmap
                        .secondary_image
                        .map(|image| upload_native_image(device, queue, image)),
                    secondary_b: lightmap
                        .secondary_b_image
                        .map(|image| upload_native_image(device, queue, image)),
                    ambient_diagnostic: render_frame::geometry_diagnostic_enabled()
                        .then(|| upload_native_image(device, queue, lightmap.ambient_image)),
                    directional_diagnostic: render_frame::geometry_diagnostic_enabled()
                        .then(|| upload_native_image(device, queue, lightmap.directional_image)),
                    sun_mask_diagnostic: render_frame::geometry_diagnostic_enabled()
                        .then(|| upload_native_image(device, queue, lightmap.sun_mask_image)),
                }
            });
            // A lightmap page is the indivisible budget unit. Account for
            // its active uploads, not the skipped diagnostic textures.
            self.handed_bytes += bytes;
            self.note_step(step.elapsed(), bytes);
            if self.lightmap_handles[self.lightmap_at].is_some() {
                self.done = self.done.saturating_add(1);
            }
            self.lightmap_at += 1;
            stepped = true;
            self.sync_stage();
        }
        if !self.common_texels_released && self.common_profile_id != 0 {
            self.common_texels_released = true;
            let uploaded = common
                .by_variant
                .iter()
                .filter(|(_, handle)| handle.belongs_to(device.wgpu_device()))
                .map(|(&variant, _)| variant)
                .collect();
            let freed = assets::release_common_uploaded_texels(self.common_profile_id, &uploaded);
            diag::trim_allocator_memory();
            diag::info!(
                World,
                "common GPU images: released {:.1}MiB CPU texels",
                freed as f64 / (1024.0 * 1024.0)
            );
        }
        if let Some(stage) = self.upload_stage.take() {
            stage.set_completed(u64::from(self.done));
            stage.set_bytes(self.handed_bytes);
            stage.done();
        }
        true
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

fn upload_native_image(
    device: &NativeDevice,
    queue: &NativeQueue,
    texture: TextureData,
) -> TextureHandle {
    gpu_core::texture::NativeTexture::upload(
        device.wgpu_device(),
        queue,
        gpu_core::texture::TextureUpload {
            descriptor: texture.texture_descriptor,
            data: texture.data,
            data_order: texture.data_order,
            view: texture.texture_view_descriptor,
            sampler: texture.sampler,
            retain_cpu: texture.retain_cpu || std::env::var_os("IW4L_FILM_CAPTURE").is_some(),
        },
    )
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
    device: &NativeDevice,
    queue: &NativeQueue,
    texture: Arc<TextureData>,
) -> TextureHandle {
    gpu_core::texture::NativeTexture::upload_shared(
        device.wgpu_device(),
        queue,
        gpu_core::texture::TextureUpload {
            descriptor: texture.texture_descriptor.clone(),
            data: texture
                .data
                .as_ref()
                .map(|_| SharedImageTexels(texture.clone())),
            data_order: texture.data_order,
            view: texture.texture_view_descriptor.clone(),
            sampler: texture.sampler.clone(),
            retain_cpu: texture.retain_cpu || std::env::var_os("IW4L_FILM_CAPTURE").is_some(),
        },
    )
}
