use crate::contracts::NativeDevice;
use std::sync::{Arc, Mutex};

use crate::resources::pipeline::VertexLayout as VertexBufferLayout;
use async_task::Task;
use frame::collections::HashMap;
use futures_lite::future;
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
        let queued: Vec<_> = self.queued.drain().collect();
        let mut stage_sources: Vec<String> = Vec::new();
        let mut stage_index: HashMap<String, usize> = HashMap::default();
        let mut intern = |src: String| -> usize {
            if let Some(&idx) = stage_index.get(&src) {
                idx
            } else {
                let idx = stage_sources.len();
                stage_index.insert(src.clone(), idx);
                stage_sources.push(src);
                idx
            }
        };
        // First collect all fragment entries needed per unique full PS source so
        // each PS ShaderModule retains only the entry points actually referenced
        // by pipelines in this flush instead of all 10 alpha-test/depth wrappers.
        let mut parsed: Vec<(
            Option<(String, String)>,
            ExactModuleSource,
            Vec<(ExactPipelineSlot, ExactPipelinePlan)>,
        )> = Vec::with_capacity(queued.len());
        let mut ps_needed_entries: HashMap<String, Vec<String>> = HashMap::default();
        for (_module, (source, plans)) in queued {
            let split = split_pass_wgsl(source.source());
            if let Some((_, ref ps_src)) = split {
                let entry_list = ps_needed_entries.entry(ps_src.clone()).or_default();
                for (_, plan) in &plans {
                    if !entry_list.contains(&plan.fragment_entry) {
                        entry_list.push(plan.fragment_entry.clone());
                    }
                }
            }
            parsed.push((split, source, plans));
        }
        let mut ps_trimmed: HashMap<String, usize> = HashMap::default();
        let mut port_stages: Vec<(usize, usize, Vec<(ExactPipelineSlot, ExactPipelinePlan)>)> =
            Vec::with_capacity(parsed.len());
        for (split, source, plans) in parsed {
            let (vs_idx, ps_idx) = if let Some((vs_src, ps_src)) = split {
                let vs_idx = intern(vs_src);
                let ps_idx = if let Some(&idx) = ps_trimmed.get(&ps_src) {
                    idx
                } else {
                    let needed = ps_needed_entries
                        .get(&ps_src)
                        .map(Vec::as_slice)
                        .unwrap_or(&[]);
                    let trimmed = prune_fragment_entries(&ps_src, needed);
                    let idx = intern(trimmed);
                    ps_trimmed.insert(ps_src, idx);
                    idx
                };
                (vs_idx, ps_idx)
            } else {
                let idx = intern(source.source().to_owned());
                (idx, idx)
            };
            port_stages.push((vs_idx, ps_idx, plans));
        }
        drop(ps_needed_entries);
        drop(ps_trimmed);
        drop(stage_index);
        self.modules_built += stage_sources.len();
        let wgpu_device = device.wgpu_device();
        let module_tasks: Vec<_> = stage_sources
            .into_iter()
            .enumerate()
            .map(|(idx, src)| {
                let device = wgpu_device.clone();
                frame::workers::spawn_load(async move {
                    let label = format!("iw4_exact_stage/{idx}/{}", src.len());
                    Arc::new(create_exact_shader_module(&device, &label, &src))
                })
            })
            .collect();
        let modules: Vec<Arc<ShaderModule>> =
            module_tasks.into_iter().map(future::block_on).collect();

        for (vs_idx, ps_idx, plans) in port_stages {
            let device = wgpu_device.clone();
            let vs = Arc::clone(&modules[vs_idx]);
            let ps = Arc::clone(&modules[ps_idx]);
            self.jobs.push(frame::workers::spawn_load(async move {
                let pipelines = plans
                    .into_iter()
                    .map(|(slot, plan)| (slot, build_pipeline(&device, &vs, &ps, &plan)))
                    .collect();
                PortBuild { pipelines }
            }));
        }
    }

    fn install_build(&mut self, build: PortBuild) {
        for (slot, pipeline) in build.pipelines {
            self.slots[slot.0 as usize] = SlotState::Ready(pipeline);
        }
    }

    pub(super) fn poll_pending(&mut self) {
        let mut index = 0;
        while index < self.jobs.len() {
            if self.jobs[index].is_finished() {
                let task = self.jobs.swap_remove(index);
                self.install_build(future::block_on(task));
            } else {
                index += 1;
            }
        }
    }

    /// A target-format/settings change outside loading is an admission
    /// barrier, not permission to publish a partial draw list.
    pub(super) fn finish_pending(&mut self) {
        if self.jobs.is_empty() {
            return;
        }
        let _wait = perf::span!("finish_exact_pipelines", "iw4l.render");
        while let Some(task) = self.jobs.pop() {
            let build = future::block_on(task);
            self.install_build(build);
        }
    }

    pub fn complete_warmup(&mut self) {
        if self.slots.is_empty() {
            return;
        }
        if self.queued.is_empty() && self.jobs.is_empty() {
            self.queued = HashMap::default();
            self.jobs = Vec::new();
        }
        diag::info!(
            World,
            "exact pipeline canonical collapse: keys={} unique_pipelines={} deduped={} modules={}",
            self.by_key.len(),
            self.slots.len(),
            self.deduped_pipelines,
            self.modules_built,
        );
    }

    pub(super) fn module_n(&self) -> usize {
        self.modules_built
    }

    pub(super) fn building_n(&self) -> usize {
        self.jobs.len()
    }
}

fn split_pass_wgsl(wgsl: &str) -> Option<(String, String)> {
    let vs_start = wgsl.find("\n@vertex\n")?;
    let after_vs = &wgsl[vs_start..];
    let ps_rel = [
        "\nfn sm3_portal_discard(",
        "\nfn sm3_pixel_main(",
        "\nfn dx_pixel_main(",
        "\nstruct Sm3ColourDepth ",
        "\nstruct DxColourDepth ",
        "\n@fragment\n",
    ]
    .into_iter()
    .filter_map(|marker| after_vs.find(marker))
    .min()?;
    let header = &wgsl[..vs_start];
    let vs_part = &after_vs[..ps_rel];
    let ps_part = &after_vs[ps_rel..];
    if ps_part.contains("VertexOut") || ps_part.contains("clip_distances") {
        return None;
    }
    let mut vs_src = String::with_capacity(header.len() + vs_part.len());
    vs_src.push_str(header);
    vs_src.push_str(vs_part);

    let mut ps_header = header.replace("enable clip_distances;\n", "");
    for marker in ["\nstruct Sm3VertexOut {", "\nstruct DxVertexOut {"] {
        if let Some(start) = ps_header.find(marker)
            && let Some(end) = ps_header[start..].find("\n}")
        {
            ps_header.replace_range(start..start + end + 2, "");
        }
    }
    let mut ps_src = String::with_capacity(ps_header.len() + ps_part.len());
    ps_src.push_str(&ps_header);
    ps_src.push_str(ps_part);
    Some((vs_src, ps_src))
}

fn prune_fragment_entries(ps_src: &str, needed: &[String]) -> String {
    if needed.is_empty() {
        return ps_src.to_owned();
    }
    let Some(first_frag) = ps_src.find("\n@fragment\n") else {
        return ps_src.to_owned();
    };
    let prefix = &ps_src[..first_frag];
    let tail = &ps_src[first_frag..];
    let mut out = String::with_capacity(prefix.len() + 256 * needed.len());
    out.push_str(prefix);
    let mut kept = 0usize;
    for block in tail.split("\n@fragment\n").skip(1) {
        let Some(after_fn) = block.strip_prefix("fn ") else {
            return ps_src.to_owned();
        };
        let Some(name_end) = after_fn.find('(') else {
            return ps_src.to_owned();
        };
        let name = &after_fn[..name_end];
        if needed.iter().any(|entry| entry == name) {
            out.push_str("\n@fragment\n");
            out.push_str(block);
            kept += 1;
        }
    }
    if kept == needed.len() {
        out
    } else {
        ps_src.to_owned()
    }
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
    vertex_shader: &ShaderModule,
    fragment_shader: &ShaderModule,
    plan: &ExactPipelinePlan,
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
            module: vertex_shader,
            entry_point: Some(PASS_VERTEX_ENTRY),
            buffers: &buffers,
            compilation_options: compilation_options.clone(),
        },
        fragment: Some(FragmentState {
            module: fragment_shader,
            entry_point: Some(&plan.fragment_entry),
            targets: &plan.targets,
            compilation_options,
        }),
        primitive: plan.primitive,
        depth_stencil: Some(plan.depth_stencil.clone()),
        multisample: plan.multisample,
        multiview_mask: None,
        cache: None,
    })
}
