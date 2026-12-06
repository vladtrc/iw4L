use super::{ExactTessBind, PreparedExactDraw, d3d_zfunc_to_reverse_z, gpu_cull::DrawCullBounds};
use glam::Mat4;
use render_frame::{NativeDevice, NativeQueue, scene_depth::SceneDepthTexture};
use wgpu::*;

const REDUCE: &str = r#"
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var output: texture_storage_2d<r32float, write>;
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dst = textureDimensions(output);
    if any(gid.xy >= dst) { return; }
    let size = vec2<i32>(textureDimensions(source));
    let at = vec2<i32>(gid.xy) * 2;
    var nearest = 1.0;
    for (var y = 0; y < 2; y += 1) {
        for (var x = 0; x < 2; x += 1) {
            nearest = min(nearest, textureLoad(source, min(at + vec2<i32>(x, y), size - 1), 0).r);
        }
    }
    textureStore(output, vec2<i32>(gid.xy), vec4<f32>(nearest, 0.0, 0.0, 0.0));
}
"#;

const OCCLUDE: &str = r#"
struct Params {
    clip: mat4x4<f32>,
    viewport: vec4<f32>,
    depth_range: vec2<f32>,
    draw_count: u32,
    first: u32,
}
struct Bounds { lo: vec4<f32>, hi: vec4<f32> }
struct Draw {
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
}
@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> bounds: array<Bounds>;
@group(0) @binding(2) var<storage, read_write> draws: array<Draw>;
@group(0) @binding(3) var hiz: texture_2d<f32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = params.first + gid.x;
    if i >= params.draw_count || draws[i].instance_count == 0u || bounds[i].hi.w == 0.0 { return; }
    let b = bounds[i];
    var lo = vec2<f32>(1e8);
    var hi = vec2<f32>(-1e8);
    var closest = 0.0;
    for (var corner = 0u; corner < 8u; corner += 1u) {
        let p = vec3<f32>(
            select(b.lo.x, b.hi.x, (corner & 1u) != 0u),
            select(b.lo.y, b.hi.y, (corner & 2u) != 0u),
            select(b.lo.z, b.hi.z, (corner & 4u) != 0u));
        let clip = params.clip * vec4<f32>(p, 1.0);
        if !(clip.w > 0.00001 && clip.z >= 0.0 && clip.z <= clip.w) { return; }
        let ndc = clip.xyz / clip.w;
        if !(abs(ndc.x) < 1e8 && abs(ndc.y) < 1e8) { return; }
        let pixel = (ndc.xy * vec2<f32>(0.5, -0.5) + 0.5) * params.viewport.zw + params.viewport.xy;
        lo = min(lo, pixel);
        hi = max(hi, pixel);
        closest = max(closest, ndc.z);
    }
    let vmin = params.viewport.xy;
    let vmax = vmin + params.viewport.zw - 1.0;
    lo = max(floor(lo) - 1.0, vmin);
    hi = min(ceil(hi) + 1.0, vmax);
    if any(lo > hi) { return; }
    let span = max(hi.x - lo.x + 1.0, hi.y - lo.y + 1.0);
    let mip = min(u32(ceil(log2(max(span, 1.0)))), textureNumLevels(hiz) - 1u);
    let scale = exp2(f32(mip));
    let size = vec2<i32>(textureDimensions(hiz, mip));
    let first = clamp(vec2<i32>(lo / scale), vec2<i32>(0), size - 1);
    let last = clamp(vec2<i32>(hi / scale), vec2<i32>(0), size - 1);
    var depth = 1.0;
    for (var y = first.y; y <= last.y; y += 1) {
        for (var x = first.x; x <= last.x; x += 1) {
            depth = min(depth, textureLoad(hiz, vec2<i32>(x, y), i32(mip)).r);
        }
    }
    let draw_depth = params.depth_range.x + closest * (params.depth_range.y - params.depth_range.x);
    if depth > draw_depth + 0.00001 {
        draws[i].instance_count = 0u;
    }
}
"#;

fn copy_depth_source(multisampled: bool) -> String {
    let (ty, load) = if multisampled {
        ("texture_depth_multisampled_2d",
         "var d = 1.0; for (var sample = 0u; sample < textureNumSamples(source); sample += 1u) { d = min(d, textureLoad(source, at, i32(sample))); }")
    } else {
        ("texture_depth_2d", "let d = textureLoad(source, at, 0);")
    };
    format!(r#"
@group(0) @binding(0) var source: {ty};
@group(0) @binding(1) var output: texture_storage_2d<r32float, write>;
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {{
    let dst = textureDimensions(output);
    if any(gid.xy >= dst) {{ return; }}
    let at = vec2<i32>(gid.xy);
    if any(gid.xy >= textureDimensions(source)) {{
        textureStore(output, at, vec4<f32>(0.0)); return;
    }}
    {load}
    textureStore(output, at, vec4<f32>(d, 0.0, 0.0, 0.0));
}}
"#)
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    clip: [[f32; 4]; 4],
    viewport: [f32; 4],
    depth_range: [f32; 2],
    count: u32,
    first: u32,
}

struct Compute {
    layout: BindGroupLayout,
    pipeline: ComputePipeline,
}
impl Compute {
    fn new(dev: &Device, label: &'static str, entries: &[BindGroupLayoutEntry], source: &str) -> Self {
        let layout = dev.create_bind_group_layout(&BindGroupLayoutDescriptor { label: Some(label), entries });
        let module = dev.create_shader_module(ShaderModuleDescriptor { label: Some(label), source: ShaderSource::Wgsl(source.into()) });
        let pipeline_layout = dev.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some(label), bind_group_layouts: &[Some(&layout)], immediate_size: 0,
        });
        let pipeline = dev.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some(label), layout: Some(&pipeline_layout), module: &module,
            entry_point: Some("main"), compilation_options: Default::default(), cache: None,
        });
        Self { layout, pipeline }
    }
}
fn binding(index: u32, ty: BindingType) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry { binding: index, visibility: ShaderStages::COMPUTE, ty, count: None }
}
fn sample(ty: TextureSampleType, multisampled: bool) -> BindingType {
    BindingType::Texture { sample_type: ty, view_dimension: TextureViewDimension::D2, multisampled }
}
fn store() -> BindingType {
    BindingType::StorageTexture { access: StorageTextureAccess::WriteOnly, format: TextureFormat::R32Float, view_dimension: TextureViewDimension::D2 }
}
fn buffer(ty: BufferBindingType) -> BindingType {
    BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None }
}
fn byte_buffer(dev: &Device, label: &'static str, size: u64, usage: BufferUsages) -> Buffer {
    dev.create_buffer(&BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
}

struct Pyramid {
    size: [u32; 2],
    _texture: Texture,
    full: TextureView,
    levels: Vec<TextureView>,
    reductions: Vec<BindGroup>,
}

struct Resources {
    depth: [Compute; 2],
    reduce: Compute,
    occlude: Compute,
    params: Buffer,
}

#[derive(Default)]
pub(super) struct HiZCuller {
    device: Option<NativeDevice>,
    resources: Option<Resources>,
    pyramid: Option<Pyramid>,
    bounds: Option<Buffer>,
    bounds_capacity: usize,
    bounds_revision: Option<u64>,
    depth_bind: Option<(TextureView, BindGroup)>,
    occlude_bind: Option<(Buffer, BindGroup)>,
}

pub(super) fn enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("IW4L_GPU_HIZ").is_some_and(|value| value == "1"))
}

pub(super) fn split(draws: &[PreparedExactDraw]) -> Option<usize> {
    if !enabled() { return None; }
    let count = draws.iter().filter(|draw| !draw.after_scene_resolve).count();
    if count < 32 { return None; }
    draws.iter().enumerate().filter(|(_, draw)| !draw.after_scene_resolve)
        .nth(count / 3).map(|(index, _)| index)
}

fn bounds(draw: &PreparedExactDraw) -> DrawCullBounds {
    let state = draw.state.apply_change_state_1_host();
    let range = render_frame::reverse_z_viewport_depth(render_frame::GFX_DEPTH_RANGE_SCENE);
    if draw.after_scene_resolve
        || !matches!(draw.tess, ExactTessBind::World)
        || draw.slice_clip.is_some() || (draw.depth_min, draw.depth_max) != range
        || !state.depth_test_enable || state.stencil & 0x40 != 0
        || state.polyoffset_level != 0
        || !matches!(d3d_zfunc_to_reverse_z(state.depth_func), CompareFunction::Greater | CompareFunction::GreaterEqual | CompareFunction::Equal)
        || draw.state.apply_change_state_0_host(false).blend.blend_state().is_some()
    {
        return DrawCullBounds::UNBOUNDED;
    }
    draw.cull_bounds.map_or(DrawCullBounds::UNBOUNDED, |(lo, hi)| {
        DrawCullBounds::from_aabb(lo.map(|v| v - 0.5), hi.map(|v| v + 0.5))
    })
}

impl HiZCuller {
    fn ensure(&mut self, device: &NativeDevice) {
        if self.device.as_ref().is_some_and(|old| old.wgpu_device() == device.wgpu_device()) { return; }
        *self = Self::default();
        let dev = device.wgpu_device();
        let depth = std::array::from_fn(|i| Compute::new(dev, "hiz_depth", &[
            binding(0, sample(TextureSampleType::Depth, i != 0)), binding(1, store()),
        ], &copy_depth_source(i != 0)));
        let reduce = Compute::new(dev, "hiz_reduce", &[
            binding(0, sample(TextureSampleType::Float { filterable: false }, false)), binding(1, store()),
        ], REDUCE);
        let occlude = Compute::new(dev, "hiz_occlude", &[
            binding(0, buffer(BufferBindingType::Uniform)),
            binding(1, buffer(BufferBindingType::Storage { read_only: true })),
            binding(2, buffer(BufferBindingType::Storage { read_only: false })),
            binding(3, sample(TextureSampleType::Float { filterable: false }, false)),
        ], OCCLUDE);
        let params = byte_buffer(dev, "hiz_params", std::mem::size_of::<Params>() as u64, BufferUsages::UNIFORM | BufferUsages::COPY_DST);
        self.resources = Some(Resources { depth, reduce, occlude, params });
        self.device = Some(device.clone());
    }

    fn ensure_pyramid(&mut self, device: &Device, size: [u32; 2]) {
        if self.pyramid.as_ref().is_some_and(|p| p.size == size) { return; }
        let resources = self.resources.as_ref().expect("Hi-Z resources");
        let n = size[0].max(size[1]).ilog2() + 1;
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("hiz_reverse_z"), size: Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: n, sample_count: 1, dimension: TextureDimension::D2,
            format: TextureFormat::R32Float, usage: TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        });
        let full = texture.create_view(&TextureViewDescriptor::default());
        let levels: Vec<_> = (0..n).map(|level| texture.create_view(&TextureViewDescriptor {
            base_mip_level: level, mip_level_count: Some(1), ..Default::default()
        })).collect();
        let reductions = levels.windows(2).map(|pair| device.create_bind_group(&BindGroupDescriptor {
            label: Some("hiz_reduce"), layout: &resources.reduce.layout,
            entries: &[
                BindGroupEntry { binding: 0, resource: BindingResource::TextureView(&pair[0]) },
                BindGroupEntry { binding: 1, resource: BindingResource::TextureView(&pair[1]) },
            ],
        })).collect();
        self.pyramid = Some(Pyramid { size, _texture: texture, full, levels, reductions });
        self.depth_bind = None;
        self.occlude_bind = None;
    }

    pub(super) fn dispatch(
        &mut self, draws: &[PreparedExactDraw], revision: u64, first: usize, clip: Mat4,
        viewport: [f32; 4], depth: &SceneDepthTexture, indirect: &Buffer,
        device: &NativeDevice, queue: &NativeQueue, encoder: &mut CommandEncoder,
    ) {
        if first >= draws.len() { return; }
        self.ensure(device);
        let dev = device.wgpu_device();
        let size = [depth.texture.width().next_power_of_two(), depth.texture.height().next_power_of_two()];
        if size.iter().any(|&dim| dim > dev.limits().max_texture_dimension_2d) { return; }
        self.ensure_pyramid(dev, size);
        let resources = self.resources.as_ref().expect("Hi-Z resources");
        let pyramid = self.pyramid.as_ref().expect("Hi-Z pyramid");
        let multisampled = usize::from(depth.texture.sample_count() > 1);
        let copy = &resources.depth[multisampled];
        if self.depth_bind.as_ref().is_none_or(|(view, _)| view != depth.view()) {
            self.depth_bind = Some((depth.view().clone(), dev.create_bind_group(&BindGroupDescriptor {
                label: Some("hiz_depth"), layout: &copy.layout,
                entries: &[
                    BindGroupEntry { binding: 0, resource: BindingResource::TextureView(depth.view()) },
                    BindGroupEntry { binding: 1, resource: BindingResource::TextureView(&pyramid.levels[0]) },
                ],
            })));
        }
        if draws.len() > self.bounds_capacity {
            self.bounds_capacity = draws.len().next_power_of_two();
            self.bounds = Some(byte_buffer(dev, "hiz_bounds", (self.bounds_capacity * std::mem::size_of::<DrawCullBounds>()) as u64,
                BufferUsages::STORAGE | BufferUsages::COPY_DST));
            self.bounds_revision = None;
            self.occlude_bind = None;
        }
        let bounds_buffer = self.bounds.as_ref().expect("Hi-Z bounds");
        if self.bounds_revision != Some(revision) {
            let mut monotone_depth = true;
            let rows: Vec<_> = draws.iter().enumerate().map(|(index, draw)| {
                if index < first || draw.after_scene_resolve {
                    return DrawCullBounds::UNBOUNDED;
                }
                let state = draw.state.apply_change_state_1_host();
                if state.depth_write && (!state.depth_test_enable || !matches!(
                    d3d_zfunc_to_reverse_z(state.depth_func),
                    CompareFunction::Greater | CompareFunction::GreaterEqual | CompareFunction::Equal
                )) {
                    // A later depth writer that can lower reverse-Z invalidates
                    // the prefix's occlusion proof for every following draw.
                    monotone_depth = false;
                }
                if monotone_depth { bounds(draw) } else { DrawCullBounds::UNBOUNDED }
            }).collect();
            if self.bounds_revision.is_none() {
                diag::info!(World, "Hi-Z: {} eligible static draws of {}", rows.iter().filter(|row| row.aabb_max[3] > 0.0).count(), rows.len());
            }
            queue.write_buffer(bounds_buffer, 0, bytemuck::cast_slice(&rows));
            self.bounds_revision = Some(revision);
        }
        let range = render_frame::reverse_z_viewport_depth(render_frame::GFX_DEPTH_RANGE_SCENE);
        let params = Params { clip: clip.to_cols_array_2d(), viewport, depth_range: [range.0, range.1],
            count: draws.len() as u32, first: first as u32 };
        queue.write_buffer(&resources.params, 0, bytemuck::bytes_of(&params));
        if self.occlude_bind.as_ref().is_none_or(|(old, _)| old != indirect) {
            self.occlude_bind = Some((indirect.clone(), dev.create_bind_group(&BindGroupDescriptor {
                label: Some("hiz_occlusion"), layout: &resources.occlude.layout,
                entries: &[
                    BindGroupEntry { binding: 0, resource: resources.params.as_entire_binding() },
                    BindGroupEntry { binding: 1, resource: bounds_buffer.as_entire_binding() },
                    BindGroupEntry { binding: 2, resource: indirect.as_entire_binding() },
                    BindGroupEntry { binding: 3, resource: BindingResource::TextureView(&pyramid.full) },
                ],
            })));
        }
        {
            let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor { label: Some("hiz_depth"), timestamp_writes: None });
            pass.set_pipeline(&copy.pipeline);
            pass.set_bind_group(0, &self.depth_bind.as_ref().expect("depth binding").1, &[]);
            pass.dispatch_workgroups(size[0].div_ceil(8), size[1].div_ceil(8), 1);
        }
        // Separate passes make each mip's storage writes visible to the next read.
        for (index, bind) in pyramid.reductions.iter().enumerate() {
            let level = index as u32 + 1;
            let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor { label: Some("hiz_reduce"), timestamp_writes: None });
            pass.set_pipeline(&resources.reduce.pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.dispatch_workgroups((size[0] >> level).max(1).div_ceil(8), (size[1] >> level).max(1).div_ceil(8), 1);
        }
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor { label: Some("hiz_occlude"), timestamp_writes: None });
        pass.set_pipeline(&resources.occlude.pipeline);
        pass.set_bind_group(0, &self.occlude_bind.as_ref().expect("Hi-Z occlusion binding").1, &[]);
        pass.dispatch_workgroups(((draws.len() - first) as u32).div_ceil(64), 1, 1);
    }
}
