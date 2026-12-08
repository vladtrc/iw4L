use crate::contracts::NativeDevice;
use std::sync::{Arc, Mutex};

use crate::resources::pipeline::VertexLayout as VertexBufferLayout;
use async_task::Task;
use futures_lite::future;
use std::collections::HashMap;
use wgpu::{
    ColorTargetState, DepthStencilState, FragmentState, MultisampleState,
    PipelineCompilationOptions, PipelineLayoutDescriptor, PrimitiveState, RenderPipelineDescriptor,
    ShaderModule, ShaderModuleDescriptor, ShaderSource, VertexState,
};

use super::{PASS_VERTEX_ENTRY, ValidatedPassWgsl};

#[derive(Clone, PartialEq, Eq, Hash)]
struct CanonicalPipelineKey {
    wgsl_hash: [u8; 32],
    wgsl_len: usize,
    fragment_entry: String,
    vertex_buffers: Vec<VertexBufferLayout>,
    targets: Vec<Option<ColorTargetState>>,
    primitive: PrimitiveState,
    depth_stencil: DepthStencilState,
    multisample: MultisampleState,
    layout: wgpu::PipelineLayout,
}

impl CanonicalPipelineKey {
    fn from_source_and_plan(source: &ValidatedPassWgsl, plan: &ExactPipelinePlan) -> Self {
        Self {
            wgsl_hash: source.source_digest(),
            wgsl_len: source.source().len(),
            fragment_entry: plan.fragment_entry.clone(),
            vertex_buffers: plan.vertex_buffers.clone(),
            targets: plan.targets.clone(),
            primitive: plan.primitive,
            depth_stencil: plan.depth_stencil.clone(),
            multisample: plan.multisample,
            layout: plan.layout.clone(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct ModuleKey {
    wgsl_hash: [u8; 32],
    wgsl_len: usize,
}

pub(super) type ExactModuleSource = Arc<ValidatedPassWgsl>;

pub(super) struct ExactPipelinePlan {
    pub(super) label: String,
    pub(super) fragment_entry: String,
    pub(super) vertex_buffers: Vec<VertexBufferLayout>,
    pub(super) targets: Vec<Option<ColorTargetState>>,
    pub(super) primitive: PrimitiveState,
    pub(super) depth_stencil: DepthStencilState,
    pub(super) multisample: MultisampleState,
    pub(super) layout: wgpu::PipelineLayout,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub(super) struct ExactPipelineSlot(u32);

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

    layouts: Mutex<HashMap<crate::resources::pipeline::BindingLayout, wgpu::BindGroupLayout>>,
    material_layouts: Mutex<[Option<wgpu::PipelineLayout>; 2]>,

    portal_masks: Mutex<
        HashMap<
            (wgpu::TextureFormat, u32),
            Arc<super::colour_submit::portal_scene::PortalMaskPipelines>,
        >,
    >,
}

impl ExactPipelineRegistry {
    pub(super) fn bind_group_layout(
        &self,
        device: &NativeDevice,
        descriptor: &crate::resources::pipeline::BindingLayout,
    ) -> wgpu::BindGroupLayout {
        self.layouts
            .lock()
            .expect("exact pipeline layout cache is never poisoned")
            .entry(descriptor.clone())
            .or_insert_with_key(|descriptor| descriptor.create(device.wgpu_device()))
            .clone()
    }

    pub(super) fn texture_bind_group_layout(
        &self,
        device: &NativeDevice,
        descriptor: &crate::resources::pipeline::BindingLayout,
    ) -> wgpu::BindGroupLayout {
        self.layouts
            .lock()
            .expect("exact pipeline layout cache is never poisoned")
            .entry(descriptor.clone())
            .or_insert_with(|| {
                super::texture_table::create_layout(device.wgpu_device(), descriptor)
            })
            .clone()
    }

    pub(super) fn material_pipeline_layout(
        &self,
        device: &NativeDevice,
        clipped: bool,
    ) -> wgpu::PipelineLayout {
        let mut cache = self.material_layouts.lock().expect("material layout cache");
        cache[usize::from(clipped)]
            .get_or_insert_with(|| {
                let [constants, textures] = super::colour_submit::shared_material_layouts();
                let constants = self.bind_group_layout(device, constants);
                let textures = self.texture_bind_group_layout(device, textures);
                let exit = clipped.then(|| {
                    super::colour_submit::portal_scene::exit_plane_layout(device.wgpu_device())
                });
                let mut layouts = vec![Some(&constants), Some(&textures)];
                if let Some(exit) = &exit {
                    layouts.push(Some(exit));
                }
                device
                    .wgpu_device()
                    .create_pipeline_layout(&PipelineLayoutDescriptor {
                        label: Some("shared material pipeline layout"),
                        bind_group_layouts: &layouts,
                        immediate_size: 0,
                    })
            })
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

    pub(super) fn request(
        &mut self,
        key: super::colour_submit::ExactColourPipelineKey,
        source: ExactModuleSource,
        plan: ExactPipelinePlan,
    ) -> ExactPipelineSlot {
        if let Some(slot) = self.by_key.get(&key).copied() {
            return slot;
        }
        let canonical = CanonicalPipelineKey::from_source_and_plan(&source, &plan);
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
            let bytes =
                asset_transport::cooked_bundle::MappedCache::open("vk_pipeline_cache", &key);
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

    fn install_build(&mut self, build: PortBuild) {
        self.modules_built += 1;
        self.pipeline_cache_dirty = true;
        for (slot, pipeline) in build.pipelines {
            self.slots[slot.0 as usize] = SlotState::Ready(pipeline);
        }
    }

    /// A target-format/settings change outside loading is an admission
    /// barrier, not permission to publish a partial draw list.
    pub(super) fn finish_pending(&mut self) {
        while let Some(task) = self.jobs.pop() {
            let build = future::block_on(task);
            self.install_build(build);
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
    let digest: String = module
        .wgsl_hash
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let label = format!("iw4_exact_colour/{digest}/{}", module.wgsl_len);

    let shader = {
        let wgsl = source.source();
        create_exact_shader_module(device, &label, wgsl)
    };
    let pipelines = {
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

/// Use the validated wgpu shader path for every backend. The cooker owns
/// source preparation; native shader compilation and validation belong to
/// the device, not a second application-managed backend bytecode cache.
fn create_exact_shader_module(device: &wgpu::Device, label: &str, wgsl: &str) -> ShaderModule {
    device.create_shader_module(ShaderModuleDescriptor {
        label: Some(label),
        source: ShaderSource::Wgsl(std::borrow::Cow::Borrowed(wgsl)),
    })
}

fn build_pipeline(
    device: &wgpu::Device,
    shader: &ShaderModule,
    plan: &ExactPipelinePlan,
    cache: Option<&wgpu::PipelineCache>,
) -> wgpu::RenderPipeline {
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
        layout: Some(&plan.layout),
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
