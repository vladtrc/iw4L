use render_contracts::NativeDevice;
use std::sync::{Arc, Mutex};

use async_task::Task;
use futures_lite::future;
use gpu_core::pipeline::VertexLayout as VertexBufferLayout;
use std::collections::HashMap;
use wgpu::{
    ColorTargetState, DepthStencilState, FragmentState, MultisampleState,
    PipelineCompilationOptions, PipelineLayoutDescriptor, PrimitiveState, RenderPipelineDescriptor,
    ShaderModule, ShaderModuleDescriptor, ShaderSource, VertexState,
};

use super::{PASS_VERTEX_ENTRY, ValidatedPassWgsl};

#[derive(Clone, PartialEq, Eq, Hash)]
struct CanonicalPipelineKey {
    wgsl_hash: u64,
    wgsl_len: usize,
    fragment_entry: String,
    vertex_buffers: Vec<VertexBufferLayout>,
    targets: Vec<Option<ColorTargetState>>,
    primitive: PrimitiveState,
    depth_stencil: DepthStencilState,
    multisample: MultisampleState,
    constants_layout: wgpu::BindGroupLayout,
    textures_layout: wgpu::BindGroupLayout,
    exit_clip_layout: Option<wgpu::BindGroupLayout>,
}

impl CanonicalPipelineKey {
    fn from_source_and_plan(wgsl: &str, plan: &ExactPipelinePlan) -> Self {
        Self {
            wgsl_hash: asset_transport::fnv1a64(wgsl.as_bytes()),
            wgsl_len: wgsl.len(),
            fragment_entry: plan.fragment_entry.clone(),
            vertex_buffers: plan.vertex_buffers.clone(),
            targets: plan.targets.clone(),
            primitive: plan.primitive,
            depth_stencil: plan.depth_stencil.clone(),
            multisample: plan.multisample,
            constants_layout: plan.constants_layout.clone(),
            textures_layout: plan.textures_layout.clone(),
            exit_clip_layout: plan.exit_clip_layout.clone(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct ModuleKey {
    wgsl_hash: u64,
    wgsl_len: usize,
}

#[derive(Clone)]
pub(super) enum ExactModuleSource {
    Port(Arc<ValidatedPassWgsl>),
    CachedLighting(Arc<str>),
    Clipped(Arc<ValidatedPassWgsl>),
}

impl ExactModuleSource {
    fn wgsl(&self) -> &str {
        match self {
            Self::Port(module) | Self::Clipped(module) => &module.source,
            Self::CachedLighting(source) => source,
        }
    }
}

pub(super) struct ExactPipelinePlan {
    pub(super) label: String,
    pub(super) fragment_entry: String,
    pub(super) vertex_buffers: Vec<VertexBufferLayout>,
    pub(super) targets: Vec<Option<ColorTargetState>>,
    pub(super) primitive: PrimitiveState,
    pub(super) depth_stencil: DepthStencilState,
    pub(super) multisample: MultisampleState,
    pub(super) constants_layout: wgpu::BindGroupLayout,
    pub(super) textures_layout: wgpu::BindGroupLayout,
    pub(super) exit_clip_layout: Option<wgpu::BindGroupLayout>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub(super) struct ExactPipelineSlot(u32);

impl ExactPipelineSlot {
    pub(crate) const fn index(self) -> u32 {
        self.0
    }
}

enum SlotState {
    Building,
    Ready(wgpu::RenderPipeline),
}

struct PortBuild {
    pipelines: Vec<(ExactPipelineSlot, wgpu::RenderPipeline)>,
}

#[derive(Default)]
pub(super) struct ExactPipelineRegistry {
    slots: Vec<SlotState>,
    by_key: HashMap<super::colour_submit::ExactColourPipelineKey, ExactPipelineSlot>,
    by_canonical: HashMap<CanonicalPipelineKey, ExactPipelineSlot>,
    modules_built: usize,
    deduped_pipelines: usize,
    pipeline_cache: Option<wgpu::PipelineCache>,
    pipeline_cache_key: Option<String>,
    pipeline_cache_dirty: bool,
    pipeline_cache_saved_once: bool,
    pipeline_cache_write_done: Mutex<Option<std::sync::mpsc::Receiver<()>>>,

    queued: HashMap<
        ModuleKey,
        (
            ExactModuleSource,
            Vec<(ExactPipelineSlot, ExactPipelinePlan)>,
        ),
    >,
    jobs: Vec<Task<PortBuild>>,

    layouts: Mutex<HashMap<gpu_core::pipeline::BindingLayout, wgpu::BindGroupLayout>>,

    discovered: Mutex<Vec<super::colour_submit::ExactColourPipelineKey>>,

    portal_masks: Mutex<
        HashMap<
            (wgpu::TextureFormat, u32),
            Arc<super::colour_submit::portal_scene::PortalMaskPipelines>,
        >,
    >,
    pub(super) portal_fallback: Mutex<super::colour_submit::portal_scene::PortalFallbackGpu>,
    pub(super) portal_queries: Mutex<super::colour_submit::portal_scene::PortalQueryGpu>,
    pub(super) render_bundles: Mutex<super::colour_submit::encode::ColourRenderBundleCache>,
}

impl ExactPipelineRegistry {
    pub(super) fn bind_group_layout(
        &self,
        device: &NativeDevice,
        descriptor: &gpu_core::pipeline::BindingLayout,
    ) -> wgpu::BindGroupLayout {
        self.layouts
            .lock()
            .expect("exact pipeline layout cache is never poisoned")
            .entry(descriptor.clone())
            .or_insert_with_key(|descriptor| descriptor.create(device.wgpu_device()))
            .clone()
    }

    pub(super) fn portal_masks(
        &self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        samples: u32,
    ) -> Arc<super::colour_submit::portal_scene::PortalMaskPipelines> {
        self.portal_masks
            .lock()
            .expect("portal mask cache")
            .entry((format, samples))
            .or_insert_with(|| {
                Arc::new(
                    super::colour_submit::portal_scene::PortalMaskPipelines::new(
                        device, format, samples,
                    ),
                )
            })
            .clone()
    }

    pub(super) fn discover(&self, key: super::colour_submit::ExactColourPipelineKey) {
        self.discovered
            .lock()
            .expect("exact pipeline discovery list is never poisoned")
            .push(key);
    }

    pub(super) fn take_discovered(&mut self) -> Vec<super::colour_submit::ExactColourPipelineKey> {
        std::mem::take(
            &mut *self
                .discovered
                .lock()
                .expect("exact pipeline discovery list is never poisoned"),
        )
    }

    pub(super) fn slot(
        &self,
        key: &super::colour_submit::ExactColourPipelineKey,
    ) -> Option<ExactPipelineSlot> {
        self.by_key.get(key).copied()
    }

    pub(super) fn ready(&self, slot: ExactPipelineSlot) -> Option<&wgpu::RenderPipeline> {
        match self.slots.get(slot.0 as usize) {
            Some(SlotState::Ready(pipeline)) => Some(pipeline),
            _ => None,
        }
    }

    pub(super) fn is_ready(&self, slot: ExactPipelineSlot) -> bool {
        matches!(self.slots.get(slot.0 as usize), Some(SlotState::Ready(_)))
    }

    pub(super) fn request(
        &mut self,
        key: super::colour_submit::ExactColourPipelineKey,
        source: ExactModuleSource,
        plan: ExactPipelinePlan,
    ) -> ExactPipelineSlot {
        if let Some(slot) = self.by_key.get(&key).copied() {
            return slot;
        }
        let wgsl = source.wgsl();
        let canonical = CanonicalPipelineKey::from_source_and_plan(wgsl, &plan);
        if let Some(existing) = self.by_canonical.get(&canonical).copied() {
            self.by_key.insert(key, existing);
            self.deduped_pipelines = self.deduped_pipelines.saturating_add(1);
            return existing;
        }
        let module = ModuleKey {
            wgsl_hash: canonical.wgsl_hash,
            wgsl_len: canonical.wgsl_len,
        };
        let slot = ExactPipelineSlot(
            u32::try_from(self.slots.len()).expect("exact pipeline slot count fits u32"),
        );
        self.slots.push(SlotState::Building);
        self.by_key.insert(key, slot);
        self.by_canonical.insert(canonical, slot);

        self.queued
            .entry(module)
            .or_insert_with(|| (source, Vec::new()))
            .1
            .push((slot, plan));
        slot
    }

    pub(super) fn flush(&mut self, device: &NativeDevice) {
        if self.queued.is_empty() {
            return;
        }

        let gpu = device.wgpu_device();
        if self.pipeline_cache.is_none() && gpu.features().contains(wgpu::Features::PIPELINE_CACHE)
        {
            let key = "exact_v1".to_owned();
            let bytes = asset_transport::cache_get("vk_pipeline_cache", &key);
            // SAFETY: cache bytes are from wgpu's get_data; wgpu validates the backend header.
            self.pipeline_cache = Some(unsafe {
                gpu.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                    label: Some("iw4_exact_pipeline_cache"),
                    data: bytes.as_deref(),
                    fallback: true,
                })
            });
            self.pipeline_cache_key = Some(key);
        }
        for (module, (source, plans)) in self.queued.drain() {
            let cache = self.pipeline_cache.clone();
            let device = device.wgpu_device().clone();
            self.jobs.push(frame::workers::spawn_load(async move {
                build_port(&device, module, source, plans, cache.as_ref())
            }));
        }
    }

    pub(super) fn poll(&mut self) {
        let mut index = 0;
        while index < self.jobs.len() {
            let Some(build) = future::block_on(future::poll_once(&mut self.jobs[index])) else {
                index += 1;
                continue;
            };

            drop(self.jobs.swap_remove(index));
            self.modules_built += 1;
            self.pipeline_cache_dirty = true;
            for (slot, pipeline) in build.pipelines {
                self.slots[slot.0 as usize] = SlotState::Ready(pipeline);
            }
        }
    }

    pub fn persist_pipeline_cache(&mut self) {
        // Warmup has consumed the transient module-source and task queues.
        // Keep only the live pipeline registry and cache, not warmup capacity.
        if self.queued.is_empty() && self.jobs.is_empty() {
            self.queued = HashMap::new();
            self.jobs = Vec::new();
        }
        if self.pipeline_cache_saved_once || !self.pipeline_cache_dirty {
            return;
        }
        diag::info!(
            World,
            "exact pipeline canonical collapse: keys={} unique_pipelines={} deduped={} modules={}",
            self.by_key.len(),
            self.slots.len(),
            self.deduped_pipelines,
            self.modules_built,
        );
        self.pipeline_cache_saved_once = true;
        if let (Some(cache), Some(key)) = (&self.pipeline_cache, &self.pipeline_cache_key)
            && let Some(data) = cache.get_data()
        {
            let key = key.clone();
            let (done, completion) = std::sync::mpsc::channel();
            *self
                .pipeline_cache_write_done
                .get_mut()
                .expect("cache write completion") = Some(completion);
            // Runtime persistence never waits for the filesystem. Keep only a
            // completion receiver so shutdown can order its final cache write.
            std::thread::spawn(move || {
                let _ = asset_transport::cache_put("vk_pipeline_cache", &key, &data);
                let _ = done.send(());
            });
            self.pipeline_cache_dirty = false;
        }
    }

    pub(super) fn module_n(&self) -> usize {
        self.modules_built
    }

    pub(super) fn building_n(&self) -> usize {
        self.jobs.len()
    }
}

impl Drop for ExactPipelineRegistry {
    fn drop(&mut self) {
        // Do not let an older warmup snapshot overwrite the final cache.
        if let Some(done) = self
            .pipeline_cache_write_done
            .get_mut()
            .expect("cache write completion")
            .take()
        {
            let _ = done.recv();
        }
        if self.pipeline_cache_dirty
            && let (Some(cache), Some(key)) = (&self.pipeline_cache, &self.pipeline_cache_key)
            && let Some(data) = cache.get_data()
        {
            let _ = asset_transport::cache_put("vk_pipeline_cache", key, &data);
        }
    }
}

fn build_port(
    device: &wgpu::Device,
    module: ModuleKey,
    source: ExactModuleSource,
    plans: Vec<(ExactPipelineSlot, ExactPipelinePlan)>,
    cache: Option<&wgpu::PipelineCache>,
) -> PortBuild {
    let label = format!(
        "iw4_exact_colour/{:016x}/{}",
        module.wgsl_hash, module.wgsl_len
    );

    let shader = {
        let _alloc = diag::alloc_scope(diag::AllocTag::Shaders);
        let wgsl = source.wgsl();
        create_exact_shader_module(device, &label, wgsl)
    };
    let pipelines = {
        let _alloc = diag::alloc_scope(diag::AllocTag::Pipelines);
        plans
            .into_iter()
            .map(|(slot, plan)| (slot, build_pipeline(device, &shader, &plan, cache)))
            .collect()
    };
    // Drop `shader` immediately: `wgpu::RenderPipeline` does not need the
    // CPU-side `ShaderModule` / Naga IR kept alive after pipeline creation.
    drop(shader);
    PortBuild { pipelines }
}

/// Compile WGSL to SPIR-V on the load worker and upload a raw `vk::ShaderModule`
/// via `PASSTHROUGH_SHADERS` when supported. This avoids `wgpu-core`/`wgpu-hal`
/// retaining a full `naga::Module` + `ModuleInfo` (~500 KiB per module) inside
/// every live `RenderPipeline` for the entire duration of the match.
fn create_exact_shader_module(device: &wgpu::Device, label: &str, wgsl: &str) -> ShaderModule {
    if device
        .features()
        .contains(wgpu::Features::PASSTHROUGH_SHADERS)
        && let Some((words, entry_points)) = compile_wgsl_to_spirv(wgsl)
    {
        let eps: Vec<wgpu::PassthroughShaderEntryPoint<'_>> = entry_points
            .iter()
            .map(|name| wgpu::PassthroughShaderEntryPoint {
                name: std::borrow::Cow::Borrowed(name.as_str()),
                workgroup_size: (0, 0, 0),
            })
            .collect();
        // SAFETY: `words` is freshly produced by `wgpu::naga` from our
        // validated WGSL source with Vulkan-compatible options.
        return unsafe {
            device.create_shader_module_passthrough(wgpu::ShaderModuleDescriptorPassthrough {
                label: Some(label),
                entry_points: std::borrow::Cow::Borrowed(&eps),
                spirv: Some(std::borrow::Cow::Borrowed(&words)),
                ..Default::default()
            })
        };
    }
    device.create_shader_module(ShaderModuleDescriptor {
        label: Some(label),
        source: ShaderSource::Wgsl(std::borrow::Cow::Borrowed(wgsl)),
    })
}

const SPV_CACHE_FORMAT: u32 = 1;
const SPV_CACHE_MAGIC: &[u8; 8] = b"IWLSPV1\n";

fn spv_cache_key(wgsl: &str) -> String {
    let mut hash = asset_transport::fnv1a64(&SPV_CACHE_FORMAT.to_le_bytes());
    hash = asset_transport::fnv1a64_more(hash, &(wgsl.len() as u64).to_le_bytes());
    hash = asset_transport::fnv1a64_more(hash, wgsl.as_bytes());
    format!("{hash:016x}")
}

fn decode_spv_cache(bytes: &[u8]) -> Option<(Vec<u32>, Vec<String>)> {
    if bytes.len() < SPV_CACHE_MAGIC.len() + 12 || &bytes[..8] != SPV_CACHE_MAGIC {
        return None;
    }
    let mut pos = 8;
    let read_u32 = |p: &mut usize| -> Option<u32> {
        let slice = bytes.get(*p..*p + 4)?;
        *p += 4;
        Some(u32::from_le_bytes(slice.try_into().ok()?))
    };
    if read_u32(&mut pos)? != SPV_CACHE_FORMAT {
        return None;
    }
    let ep_count = read_u32(&mut pos)? as usize;
    let mut entry_points = Vec::with_capacity(ep_count);
    for _ in 0..ep_count {
        let len = read_u32(&mut pos)? as usize;
        let name_bytes = bytes.get(pos..pos + len)?;
        pos += len;
        entry_points.push(std::str::from_utf8(name_bytes).ok()?.to_owned());
    }
    let word_count = read_u32(&mut pos)? as usize;
    let word_bytes = bytes.get(pos..pos + word_count.checked_mul(4)?)?;
    if pos + word_bytes.len() != bytes.len() {
        return None;
    }
    let words = word_bytes
        .chunks_exact(4)
        .map(|chunk| u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect();
    Some((words, entry_points))
}

fn encode_spv_cache(words: &[u32], entry_points: &[String]) -> Vec<u8> {
    let ep_bytes: usize = entry_points.iter().map(|s| 4 + s.len()).sum();
    let mut out = Vec::with_capacity(SPV_CACHE_MAGIC.len() + 12 + ep_bytes + words.len() * 4);
    out.extend_from_slice(SPV_CACHE_MAGIC);
    out.extend_from_slice(&SPV_CACHE_FORMAT.to_le_bytes());
    out.extend_from_slice(&(entry_points.len() as u32).to_le_bytes());
    for ep in entry_points {
        out.extend_from_slice(&(ep.len() as u32).to_le_bytes());
        out.extend_from_slice(ep.as_bytes());
    }
    out.extend_from_slice(&(words.len() as u32).to_le_bytes());
    out.extend_from_slice(bytemuck::cast_slice(words));
    out
}

fn compile_wgsl_to_spirv(wgsl: &str) -> Option<(Vec<u32>, Vec<String>)> {
    let key = spv_cache_key(wgsl);
    if let Some(bytes) = asset_transport::cache_get("spv", &key)
        && let Some(cached) = decode_spv_cache(&bytes)
    {
        return Some(cached);
    }
    let module = wgpu::naga::front::wgsl::parse_str(wgsl).ok()?;
    let info = wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::empty(),
        wgpu::naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .ok()?;
    let entry_points: Vec<String> = module
        .entry_points
        .iter()
        .map(|ep| ep.name.clone())
        .collect();
    // Match `wgpu-hal`'s Vulkan `spv::Options` (`FORCE_POINT_SIZE`, no
    // `ADJUST_COORDINATE_SPACE` since Vulkan uses negative viewport height).
    let options = wgpu::naga::back::spv::Options {
        lang_version: (1, 3),
        flags: wgpu::naga::back::spv::WriterFlags::FORCE_POINT_SIZE,
        ..Default::default()
    };
    let words = wgpu::naga::back::spv::write_vec(&module, &info, &options, None).ok()?;
    let encoded = encode_spv_cache(&words, &entry_points);
    let _ = asset_transport::cache_put("spv", &key, &encoded);
    Some((words, entry_points))
}

fn build_pipeline(
    device: &wgpu::Device,
    shader: &ShaderModule,
    plan: &ExactPipelinePlan,
    cache: Option<&wgpu::PipelineCache>,
) -> wgpu::RenderPipeline {
    let mut layouts = vec![Some(&plan.constants_layout), Some(&plan.textures_layout)];
    if let Some(exit) = plan.exit_clip_layout.as_ref() {
        layouts.push(Some(exit));
    }
    let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: Some(&plan.label),
        bind_group_layouts: &layouts,
        immediate_size: 0,
    });
    let buffers: Vec<Option<wgpu::VertexBufferLayout>> = plan
        .vertex_buffers
        .iter()
        .map(|buffer| Some(buffer.as_wgpu()))
        .collect();
    let compilation_options = PipelineCompilationOptions {
        constants: &[],
        zero_initialize_workgroup_memory: false,
    };
    device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some(&plan.label),
        layout: Some(&layout),
        vertex: VertexState {
            module: shader,
            entry_point: Some(PASS_VERTEX_ENTRY),
            buffers: &buffers,
            compilation_options: compilation_options.clone(),
        },
        fragment: Some(FragmentState {
            module: shader,
            entry_point: Some(&plan.fragment_entry),
            targets: &plan.targets,
            compilation_options,
        }),
        primitive: plan.primitive,
        depth_stencil: Some(plan.depth_stencil.clone()),
        multisample: plan.multisample,
        multiview_mask: None,
        cache,
    })
}
