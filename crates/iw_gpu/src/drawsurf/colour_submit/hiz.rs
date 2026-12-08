use super::{
    ExactColourPipeline, ExactTessBind, PreparedExactDraw, d3d_zfunc_to_reverse_z,
    gpu_cull::DrawCullBounds,
};
use crate::contracts::{
    NativeDevice,
    scene_depth::{SCENE_DEPTH_FORMAT, SceneDepthTexture},
};
use crate::resources::texture::{ColourSurface, DepthTarget};
use asset_material::runtime::{MaterialGenerationId, PortId};
use glam::Mat4;
use std::{collections::HashMap, ops::Range};
mod certificate;
use wgpu::util::{BufferInitDescriptor, DeviceExt};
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
    end: u32,
    first: u32,
    mode: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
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
@group(0) @binding(4) var<storage, read_write> misses: array<u32>;

fn occluded(b: Bounds) -> bool {
    var lo = vec2<f32>(1e8);
    var hi = vec2<f32>(-1e8);
    var closest = 0.0;
    for (var corner = 0u; corner < 8u; corner += 1u) {
        let p = vec3<f32>(
            select(b.lo.x, b.hi.x, (corner & 1u) != 0u),
            select(b.lo.y, b.hi.y, (corner & 2u) != 0u),
            select(b.lo.z, b.hi.z, (corner & 4u) != 0u));
        let clip = params.clip * vec4<f32>(p, 1.0);
        if !(clip.w > 0.00001 && clip.z >= 0.0 && clip.z <= clip.w) { return false; }
        let ndc = clip.xyz / clip.w;
        if !(abs(ndc.x) < 1e8 && abs(ndc.y) < 1e8) { return false; }
        let pixel = (ndc.xy * vec2<f32>(0.5, -0.5) + 0.5) * params.viewport.zw + params.viewport.xy;
        lo = min(lo, pixel);
        hi = max(hi, pixel);
        closest = max(closest, ndc.z);
    }
    let vmin = params.viewport.xy;
    let vmax = vmin + params.viewport.zw - 1.0;
    lo = max(floor(lo) - 1.0, vmin);
    hi = min(ceil(hi) + 1.0, vmax);
    if any(lo > hi) { return false; }
    let span = max(hi.x - lo.x + 1.0, hi.y - lo.y + 1.0);
    // Pyramid level zero conservatively covers 2x2 full-resolution pixels.
    let mip = min(u32(ceil(log2(max(span * 0.5, 1.0)))), textureNumLevels(hiz) - 1u);
    let scale = exp2(f32(mip) + 1.0);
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
    return depth > draw_depth + 0.00001;
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = params.first + gid.x;
    if i >= params.end { return; }
    if params.mode == 0u {
        // Capture only misses whose original frustum command was visible.
        misses[i] = 0u;
        if draws[i].instance_count == 0u || bounds[i].hi.w == 0.0 { return; }
        if occluded(bounds[i]) {
            misses[i] = 1u;
            draws[i].instance_count = 0u;
        }
    } else if misses[i] != 0u {
        // Re-test against the current predicted-visible subset's actual depth.
        // A disocclusion is restored to the original frustum command.
        draws[i].instance_count = select(1u, 0u, occluded(bounds[i]));
    }
}
"#;

fn copy_depth_source(multisampled: bool) -> String {
    let (ty, load) = if multisampled {
        (
            "texture_depth_multisampled_2d",
            "var d = 1.0; for (var sample = 0u; sample < textureNumSamples(source); sample += 1u) { d = min(d, textureLoad(source, at, i32(sample))); }",
        )
    } else {
        ("texture_depth_2d", "let d = textureLoad(source, at, 0);")
    };
    format!(
        r#"
@group(0) @binding(0) var source: {ty};
@group(0) @binding(1) var output: texture_storage_2d<r32float, write>;
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {{
    let dst = textureDimensions(output);
    if any(gid.xy >= dst) {{ return; }}
    let origin = vec2<i32>(gid.xy) * 2;
    let size = vec2<i32>(textureDimensions(source));
    var depth = 1.0;
    for (var y = 0; y < 2; y += 1) {{
        for (var x = 0; x < 2; x += 1) {{
            let at = origin + vec2<i32>(x, y);
            if any(at >= size) {{ depth = 0.0; continue; }}
            {load}
            depth = min(depth, d);
        }}
    }}
    textureStore(output, vec2<i32>(gid.xy), vec4<f32>(depth, 0.0, 0.0, 0.0));
}}
"#
    )
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    clip: [[f32; 4]; 4],
    viewport: [f32; 4],
    depth_range: [f32; 2],
    end: u32,
    first: u32,
    mode: u32,
    pad: [u32; 3],
}

struct Compute {
    layout: BindGroupLayout,
    pipeline: ComputePipeline,
}
impl Compute {
    fn new(
        dev: &Device,
        label: &'static str,
        entries: &[BindGroupLayoutEntry],
        source: &str,
    ) -> Self {
        let layout = dev.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some(label),
            entries,
        });
        let module = dev.create_shader_module(ShaderModuleDescriptor {
            label: Some(label),
            source: ShaderSource::Wgsl(source.into()),
        });
        let pipeline_layout = dev.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = dev.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some(label),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { layout, pipeline }
    }
}
fn binding(index: u32, ty: BindingType) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding: index,
        visibility: ShaderStages::COMPUTE,
        ty,
        count: None,
    }
}
fn sample(ty: TextureSampleType, multisampled: bool) -> BindingType {
    BindingType::Texture {
        sample_type: ty,
        view_dimension: TextureViewDimension::D2,
        multisampled,
    }
}
fn store() -> BindingType {
    BindingType::StorageTexture {
        access: StorageTextureAccess::WriteOnly,
        format: TextureFormat::R32Float,
        view_dimension: TextureViewDimension::D2,
    }
}
fn buffer(ty: BufferBindingType) -> BindingType {
    BindingType::Buffer {
        ty,
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}
fn byte_buffer(dev: &Device, label: &'static str, size: u64, usage: BufferUsages) -> Buffer {
    dev.create_buffer(&BufferDescriptor {
        label: Some(label),
        size,
        usage,
        mapped_at_creation: false,
    })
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

#[derive(Clone, Copy, PartialEq, Eq)]
struct TargetKey {
    width: u32,
    height: u32,
    samples: u32,
    format: TextureFormat,
}

struct ScratchTargets {
    key: TargetKey,
    depth: DepthTarget,
    colour: Texture,
    raw: TextureView,
    srgb: TextureView,
    _effect: Texture,
    effect: TextureView,
}

impl ScratchTargets {
    fn new(device: &Device, key: TargetKey) -> Self {
        let size = Extent3d {
            width: key.width,
            height: key.height,
            depth_or_array_layers: 1,
        };
        let depth = DepthTarget::new(
            device,
            "hiz_occluder_depth",
            key.width,
            key.height,
            key.samples,
            SCENE_DEPTH_FORMAT,
        );
        let srgb_format = key.format.add_srgb_suffix();
        let formats = [srgb_format];
        let colour = device.create_texture(&TextureDescriptor {
            label: Some("hiz_occluder_colour"),
            size,
            mip_level_count: 1,
            sample_count: key.samples,
            dimension: TextureDimension::D2,
            format: key.format,
            usage: TextureUsages::RENDER_ATTACHMENT,
            view_formats: if srgb_format != key.format {
                &formats
            } else {
                &[]
            },
        });
        let raw = colour.create_view(&TextureViewDescriptor::default());
        let srgb = colour.create_view(&TextureViewDescriptor {
            format: Some(srgb_format),
            ..Default::default()
        });
        let effect_texture = device.create_texture(&TextureDescriptor {
            label: Some("hiz_occluder_effect_depth"),
            size,
            mip_level_count: 1,
            sample_count: key.samples,
            dimension: TextureDimension::D2,
            format: super::super::floatz::EFFECT_DEPTH_FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let effect = effect_texture.create_view(&TextureViewDescriptor::default());
        Self {
            key,
            depth,
            colour,
            raw,
            srgb,
            _effect: effect_texture,
            effect,
        }
    }
}

#[derive(Clone, Copy)]
struct History {
    clip: Mat4,
    viewport: [f32; 4],
    key: TargetKey,
    generation: u64,
}

#[derive(Default)]
pub(super) struct HiZCuller {
    device: Option<NativeDevice>,
    resources: Option<Resources>,
    pyramid: Option<Pyramid>,
    scratch: Option<ScratchTargets>,
    history: Option<History>,
    candidate_block: Option<(u64, Option<Range<usize>>)>,
    reported_candidates: Option<bool>,
    certified_generation: Option<MaterialGenerationId>,
    certified_ports: HashMap<PortId, bool>,
    bounds: Option<Buffer>,
    misses: Option<Buffer>,
    capacity: usize,
    bounds_revision: Option<(u64, Range<usize>)>,
    // Actual scene and scratch depth are alternating sources for one resident pyramid.
    depth_binds: [Option<(TextureView, BindGroup)>; 2],
    occlude_bind: Option<(Buffer, BindGroup)>,
}

fn opaque_static(draw: &PreparedExactDraw) -> bool {
    let state = draw.state.apply_change_state_1_host();
    let colour = draw.state.apply_change_state_0_host(false);
    let range = crate::contracts::reverse_z_viewport_depth(crate::contracts::GFX_DEPTH_RANGE_SCENE);
    !draw.after_scene_resolve
        && matches!(draw.tess, ExactTessBind::World | ExactTessBind::Smodel)
        && draw.slice_clip.is_none()
        && draw.portal_tag == 0
        && (draw.depth_min, draw.depth_max) == range
        && state.depth_write
        && state.depth_test_enable
        && state.stencil & 0x40 == 0
        && state.polyoffset_level == 0
        && matches!(
            d3d_zfunc_to_reverse_z(state.depth_func),
            CompareFunction::Greater | CompareFunction::GreaterEqual
        )
        && colour.blend.blend_state().is_none()
        && colour.colour_writes() == ColorWrites::ALL
}

fn bounds(
    draw: &PreparedExactDraw,
    pipeline: &ExactColourPipeline,
    ports: &mut HashMap<PortId, bool>,
) -> DrawCullBounds {
    // The generated matrix-only vertex contract is known not to deform its
    // positions. Exact/custom vertex ports may still serve as rasterized
    // occluders, but must not be removed by a source-geometry AABB.
    let Some(port) = pipeline.get(draw.port) else {
        return DrawCullBounds::UNBOUNDED;
    };
    if draw.cull_bounds.is_none()
        || !*ports
            .entry(draw.port)
            .or_insert_with(|| certificate::matrix_only(&port.port))
    {
        return DrawCullBounds::UNBOUNDED;
    }
    draw.cull_bounds
        .filter(|(lo, hi)| (0..3).all(|i| lo[i].is_finite() && hi[i].is_finite() && lo[i] <= hi[i]))
        .map_or(DrawCullBounds::UNBOUNDED, |(lo, hi)| {
            DrawCullBounds::from_aabb(lo.map(|v| v - 0.5), hi.map(|v| v + 0.5))
        })
}

/// Pick a contiguous block in the early phase where removing strictly-hidden
/// geometry cannot change final colour/depth. Outside the block the original
/// draw order and commands are untouched. Late rows cannot interrupt it.
fn find_opaque_block(
    draws: &[PreparedExactDraw],
    pipeline: &ExactColourPipeline,
    ports: &mut HashMap<PortId, bool>,
) -> (usize, Range<usize>, [usize; 3]) {
    let mut best = (0usize, 0..0);
    let mut counts = [0; 3];
    let mut start = None;
    let mut eligible = 0usize;
    let mut end = 0;
    for (i, draw) in draws.iter().enumerate() {
        if draw.after_scene_resolve {
            continue;
        }
        if opaque_static(draw) {
            start.get_or_insert(i);
            end = i + 1;
            counts[0] += 1;
            counts[1] += usize::from(draw.cull_bounds.is_some());
            let certified = usize::from(bounds(draw, pipeline, ports).aabb_max[3] > 0.0);
            counts[2] += certified;
            eligible += certified;
        } else {
            if let Some(begin) = start.take()
                && eligible > best.0
            {
                best = (eligible, begin..end);
            }
            eligible = 0;
        }
    }
    if let Some(begin) = start
        && eligible > best.0
    {
        best = (eligible, begin..end);
    }
    (best.0, best.1, counts)
}

fn upload(device: &Device, encoder: &mut CommandEncoder, target: &Buffer, bytes: &[u8]) {
    let source = device.create_buffer_init(&BufferInitDescriptor {
        label: Some("hiz_upload"),
        contents: bytes,
        usage: BufferUsages::COPY_SRC,
    });
    encoder.copy_buffer_to_buffer(&source, 0, target, 0, bytes.len() as u64);
}

impl HiZCuller {
    pub(super) fn opaque_block(
        &mut self,
        draws: &[PreparedExactDraw],
        revision: u64,
        pipeline: &ExactColourPipeline,
    ) -> Option<Range<usize>> {
        if let Some((held, range)) = &self.candidate_block
            && *held == revision
        {
            return range.clone();
        }
        if self.certified_generation != Some(pipeline.generation) {
            self.certified_generation = Some(pipeline.generation);
            self.certified_ports.clear();
        }
        let (eligible, range, [opaque, bounded, certified]) =
            find_opaque_block(draws, pipeline, &mut self.certified_ports);
        let enabled = eligible >= 32;
        if self.reported_candidates != Some(enabled) {
            diag::info!(
                World,
                "Hi-Z temporal: {eligible} bounded matrix-only candidates in opaque block of {} / {} camera rows ({opaque} opaque, {bounded} bounded, {certified} certified total), enabled={enabled}",
                range.len(),
                draws.len()
            );
            self.reported_candidates = Some(enabled);
        }
        // The threshold avoids building two pyramids for a handful of rows;
        // it does not split or reorder the actual camera.
        let range = (eligible >= 32).then_some(range);
        self.candidate_block = Some((revision, range.clone()));
        range
    }

    pub(super) fn invalidate_history(&mut self) {
        self.history = None;
    }

    fn ensure(&mut self, device: &NativeDevice) {
        if self
            .device
            .as_ref()
            .is_some_and(|old| old.wgpu_device() == device.wgpu_device())
        {
            return;
        }
        let certified_generation = self.certified_generation;
        let certified_ports = std::mem::take(&mut self.certified_ports);
        *self = Self::default();
        self.certified_generation = certified_generation;
        self.certified_ports = certified_ports;
        let dev = device.wgpu_device();
        let depth = std::array::from_fn(|i| {
            Compute::new(
                dev,
                "hiz_depth",
                &[
                    binding(0, sample(TextureSampleType::Depth, i != 0)),
                    binding(1, store()),
                ],
                &copy_depth_source(i != 0),
            )
        });
        let reduce = Compute::new(
            dev,
            "hiz_reduce",
            &[
                binding(
                    0,
                    sample(TextureSampleType::Float { filterable: false }, false),
                ),
                binding(1, store()),
            ],
            REDUCE,
        );
        let occlude = Compute::new(
            dev,
            "hiz_temporal_occlusion",
            &[
                binding(0, buffer(BufferBindingType::Uniform)),
                binding(1, buffer(BufferBindingType::Storage { read_only: true })),
                binding(2, buffer(BufferBindingType::Storage { read_only: false })),
                binding(
                    3,
                    sample(TextureSampleType::Float { filterable: false }, false),
                ),
                binding(4, buffer(BufferBindingType::Storage { read_only: false })),
            ],
            OCCLUDE,
        );
        let params = byte_buffer(
            dev,
            "hiz_params",
            std::mem::size_of::<Params>() as u64,
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        self.resources = Some(Resources {
            depth,
            reduce,
            occlude,
            params,
        });
        self.device = Some(device.clone());
    }

    fn ensure_pyramid(&mut self, device: &Device, size: [u32; 2]) {
        if self.pyramid.as_ref().is_some_and(|p| p.size == size) {
            return;
        }
        let resources = self.resources.as_ref().expect("Hi-Z resources");
        let n = size[0].max(size[1]).ilog2() + 1;
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("hiz_reverse_z"),
            size: Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: n,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::R32Float,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        });
        let full = texture.create_view(&TextureViewDescriptor::default());
        let levels: Vec<_> = (0..n)
            .map(|level| {
                texture.create_view(&TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let reductions = levels
            .windows(2)
            .map(|pair| {
                device.create_bind_group(&BindGroupDescriptor {
                    label: Some("hiz_reduce"),
                    layout: &resources.reduce.layout,
                    entries: &[
                        BindGroupEntry {
                            binding: 0,
                            resource: BindingResource::TextureView(&pair[0]),
                        },
                        BindGroupEntry {
                            binding: 1,
                            resource: BindingResource::TextureView(&pair[1]),
                        },
                    ],
                })
            })
            .collect();
        self.pyramid = Some(Pyramid {
            size,
            _texture: texture,
            full,
            levels,
            reductions,
        });
        self.depth_binds = [None, None];
        self.occlude_bind = None;
        self.history = None;
    }

    fn key(depth: &SceneDepthTexture, format: TextureFormat) -> TargetKey {
        TargetKey {
            width: depth.texture.width(),
            height: depth.texture.height(),
            samples: depth.texture.sample_count(),
            format,
        }
    }

    /// Set up a previous-depth prediction without touching the real colour/depth
    /// attachments. No history on a resize/first-frame means a normal ordered draw.
    pub(super) fn predict(
        &mut self,
        draws: &[PreparedExactDraw],
        revision: u64,
        range: &Range<usize>,
        pipeline: &ExactColourPipeline,
        generation: u64,
        depth: &SceneDepthTexture,
        format: TextureFormat,
        indirect: &Buffer,
        device: &NativeDevice,
        encoder: &mut CommandEncoder,
    ) -> bool {
        self.ensure(device);
        let key = Self::key(depth, format);
        let Some(history) = self
            .history
            .filter(|history| history.key == key && history.generation == generation)
        else {
            return false;
        };
        let dev = device.wgpu_device();
        let capacity = draws.len().next_power_of_two();
        if capacity as u64 * std::mem::size_of::<DrawCullBounds>() as u64
            > u64::from(dev.limits().max_storage_buffer_binding_size)
        {
            return false;
        }
        if self
            .scratch
            .as_ref()
            .is_none_or(|scratch| scratch.key != key)
        {
            self.scratch = Some(ScratchTargets::new(dev, key));
            self.depth_binds[0] = None;
        }
        if draws.len() > self.capacity {
            self.capacity = capacity;
            self.bounds = Some(byte_buffer(
                dev,
                "hiz_bounds",
                (self.capacity * std::mem::size_of::<DrawCullBounds>()) as u64,
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            ));
            self.misses = Some(byte_buffer(
                dev,
                "hiz_previous_misses",
                (self.capacity * 4) as u64,
                BufferUsages::STORAGE,
            ));
            self.bounds_revision = None;
            self.occlude_bind = None;
        }
        if self.bounds_revision.as_ref() != Some(&(revision, range.clone())) {
            let rows: Vec<_> = draws
                .iter()
                .enumerate()
                .map(|(i, draw)| {
                    if range.contains(&i) && !draw.after_scene_resolve {
                        bounds(draw, pipeline, &mut self.certified_ports)
                    } else {
                        DrawCullBounds::UNBOUNDED
                    }
                })
                .collect();
            upload(
                dev,
                encoder,
                self.bounds.as_ref().expect("hiz bounds"),
                bytemuck::cast_slice(&rows),
            );
            self.bounds_revision = Some((revision, range.clone()));
        }
        self.test(
            range,
            history.clip,
            history.viewport,
            0,
            indirect,
            dev,
            encoder,
        );
        true
    }

    pub(super) fn prepass_targets(&self) -> (SceneDepthTexture, ColourSurface<'_>, &TextureView) {
        let scratch = self
            .scratch
            .as_ref()
            .expect("Hi-Z predict prepared scratch");
        let depth = SceneDepthTexture::from_target(&scratch.depth, Some(0.0), Some(0));
        let colour = ColourSurface::from_cached_views(
            &scratch.colour,
            &scratch.raw,
            &scratch.srgb,
            None,
            Operations {
                load: LoadOp::Clear(Color::TRANSPARENT),
                store: StoreOp::Discard,
            },
        );
        (depth, colour, &scratch.effect)
    }

    /// Store the current scratch occluder depth, then restore every predicted
    /// miss that does not remain strictly hidden. The final camera consumes
    /// the same slot domain in its original order.
    pub(super) fn retest(
        &mut self,
        range: &Range<usize>,
        clip: Mat4,
        viewport: [f32; 4],
        depth: &SceneDepthTexture,
        indirect: &Buffer,
        device: &NativeDevice,
        encoder: &mut CommandEncoder,
    ) {
        let dev = device.wgpu_device();
        self.build_pyramid(depth, 0, dev, encoder);
        self.test(range, clip, viewport, 1, indirect, dev, encoder);
    }

    pub(super) fn capture_history(
        &mut self,
        clip: Mat4,
        viewport: [f32; 4],
        generation: u64,
        depth: &SceneDepthTexture,
        format: TextureFormat,
        device: &NativeDevice,
        encoder: &mut CommandEncoder,
    ) {
        self.ensure(device);
        let dev = device.wgpu_device();
        let key = Self::key(depth, format);
        let size = [
            key.width.div_ceil(2).next_power_of_two(),
            key.height.div_ceil(2).next_power_of_two(),
        ];
        if size
            .iter()
            .any(|&dim| dim > dev.limits().max_texture_dimension_2d)
            || viewport[2] <= 0.0
            || viewport[3] <= 0.0
        {
            self.history = None;
            return;
        }
        self.ensure_pyramid(dev, size);
        self.build_pyramid(depth, 1, dev, encoder);
        self.history = Some(History {
            clip,
            viewport,
            key,
            generation,
        });
    }

    fn build_pyramid(
        &mut self,
        depth: &SceneDepthTexture,
        bind_slot: usize,
        dev: &Device,
        encoder: &mut CommandEncoder,
    ) {
        let resources = self.resources.as_ref().expect("Hi-Z resources");
        let pyramid = self.pyramid.as_ref().expect("Hi-Z pyramid");
        let copy = &resources.depth[usize::from(depth.texture.sample_count() > 1)];
        let slot = &mut self.depth_binds[bind_slot];
        if slot.as_ref().is_none_or(|(view, _)| view != depth.view()) {
            *slot = Some((
                depth.view().clone(),
                dev.create_bind_group(&BindGroupDescriptor {
                    label: Some("hiz_depth"),
                    layout: &copy.layout,
                    entries: &[
                        BindGroupEntry {
                            binding: 0,
                            resource: BindingResource::TextureView(depth.view()),
                        },
                        BindGroupEntry {
                            binding: 1,
                            resource: BindingResource::TextureView(&pyramid.levels[0]),
                        },
                    ],
                }),
            ));
        }
        let size = pyramid.size;
        {
            let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
                label: Some("hiz_depth"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&copy.pipeline);
            pass.set_bind_group(0, &slot.as_ref().expect("depth binding").1, &[]);
            pass.dispatch_workgroups(size[0].div_ceil(8), size[1].div_ceil(8), 1);
        }
        for (index, bind) in pyramid.reductions.iter().enumerate() {
            let level = index as u32 + 1;
            let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
                label: Some("hiz_reduce"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&resources.reduce.pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.dispatch_workgroups(
                (size[0] >> level).max(1).div_ceil(8),
                (size[1] >> level).max(1).div_ceil(8),
                1,
            );
        }
    }

    fn test(
        &mut self,
        range: &Range<usize>,
        clip: Mat4,
        viewport: [f32; 4],
        mode: u32,
        indirect: &Buffer,
        dev: &Device,
        encoder: &mut CommandEncoder,
    ) {
        let resources = self.resources.as_ref().expect("Hi-Z resources");
        let pyramid = self.pyramid.as_ref().expect("Hi-Z pyramid");
        let depth_range =
            crate::contracts::reverse_z_viewport_depth(crate::contracts::GFX_DEPTH_RANGE_SCENE);
        let params = Params {
            clip: clip.to_cols_array_2d(),
            viewport,
            depth_range: [depth_range.0, depth_range.1],
            end: range.end as u32,
            first: range.start as u32,
            mode,
            pad: [0; 3],
        };
        // Previous and current tests use different view matrices in the same encoder.
        upload(dev, encoder, &resources.params, bytemuck::bytes_of(&params));
        if self
            .occlude_bind
            .as_ref()
            .is_none_or(|(old, _)| old != indirect)
        {
            self.occlude_bind = Some((
                indirect.clone(),
                dev.create_bind_group(&BindGroupDescriptor {
                    label: Some("hiz_temporal_occlusion"),
                    layout: &resources.occlude.layout,
                    entries: &[
                        BindGroupEntry {
                            binding: 0,
                            resource: resources.params.as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 1,
                            resource: self
                                .bounds
                                .as_ref()
                                .expect("Hi-Z bounds")
                                .as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 2,
                            resource: indirect.as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 3,
                            resource: BindingResource::TextureView(&pyramid.full),
                        },
                        BindGroupEntry {
                            binding: 4,
                            resource: self
                                .misses
                                .as_ref()
                                .expect("Hi-Z misses")
                                .as_entire_binding(),
                        },
                    ],
                }),
            ));
        }
        let label = if mode == 0 {
            "hiz_predict_previous"
        } else {
            "hiz_retest_current"
        };
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some(label),
            timestamp_writes: None,
        });
        pass.set_pipeline(&resources.occlude.pipeline);
        pass.set_bind_group(
            0,
            &self
                .occlude_bind
                .as_ref()
                .expect("Hi-Z occlusion binding")
                .1,
            &[],
        );
        pass.dispatch_workgroups((range.len() as u32).div_ceil(64), 1, 1);
    }
}
