use super::PreparedExactDraw;
use crate::contracts::NativeDevice;
use glam::Mat4;
use wgpu::util::{BufferInitDescriptor, DeviceExt};
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingType, Buffer, BufferBindingType, BufferDescriptor, BufferUsages,
    CommandEncoder, ComputePassDescriptor, ComputePipeline, ComputePipelineDescriptor,
    PipelineLayoutDescriptor, ShaderModuleDescriptor, ShaderSource, ShaderStages,
};

const CULL_WGSL: &str = r#"
struct CullParams {
    planes: array<vec4<f32>, 48>,
    camera_count: u32,
    sun_count: u32,
    sun_plane0: u32,
    sun_plane1: u32,
    sun_eye: vec4<f32>,
    sun_lod_scale: vec4<f32>,
    camera_eye: vec4<f32>,
    camera_lod_scale: vec4<f32>,
    camera_model_plane_count: vec4<u32>,
}
struct CullBounds {
    aabb_min: vec4<f32>,
    aabb_max: vec4<f32>,
}
struct CameraVariant {
    bounds: CullBounds,
    span: vec4<u32>,
}
struct CameraRow {
    bounds: CullBounds,
    authored_model: CullBounds,
    lod: vec4<u32>,
    variants: array<CameraVariant, 4>,
}
struct SunRow {
    bounds: CullBounds,
    authored_model: CullBounds,
    draw: vec4<u32>,
    lod: vec4<u32>,
}
struct LodScan {
    control: vec4<u32>,
    transform: vec4<f32>,
}
struct LodOwner {
    origin: vec4<f32>,
    cull_origin: vec4<f32>,
    thresholds: vec4<f32>,
    metric: vec4<f32>,
    control: vec4<u32>,
    scans: array<LodScan, 2>,
}
struct SunGroup { first: u32, count: u32 }
struct DrawIndexedIndirect {
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
}
@group(0) @binding(0) var<uniform> params: CullParams;
@group(0) @binding(1) var<storage, read> camera_bounds: array<CameraRow>;
@group(0) @binding(2) var<storage, read_write> camera_args: array<DrawIndexedIndirect>;
@group(0) @binding(3) var<storage, read> sun_rows: array<SunRow>;
@group(0) @binding(4) var<storage, read_write> sun_args: array<DrawIndexedIndirect>;
@group(0) @binding(5) var<storage, read> sun_groups: array<SunGroup>;
@group(0) @binding(6) var<storage, read_write> sun_counts: array<u32>;
@group(0) @binding(7) var<storage, read> lod_owners: array<LodOwner>;

fn visible(b: CullBounds, first_plane: u32, plane_count: u32, margin: f32) -> bool {
    if (b.aabb_max.w <= 0.0) { return true; }
    for (var i = 0u; i < plane_count; i++) {
        let p = params.planes[first_plane + i];
        let corner = select(b.aabb_min.xyz, b.aabb_max.xyz, p.xyz >= vec3<f32>(0.0));
        if (dot(p.xyz, corner) + p.w < margin) { return false; }
    }
    return true;
}

// Independent camera and cascade lanes share one scheduling domain. No lane
// writes another lane's argument buffer, including when one lane is cached.
@compute @workgroup_size(64)
fn cull_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x < params.camera_count) {
        let idx = gid.x;
        let row = camera_bounds[idx];
        var b = row.bounds;
        var keep = true;
        if params.camera_lod_scale.z != 0.0 && row.lod.x != 0xffffffffu {
            let lod = model_lod(row.lod.x, params.camera_eye, params.camera_lod_scale, false);
            keep = authored_visible(row.authored_model, 38u, params.camera_model_plane_count.x);
            if row.lod.z != 0u {
                if lod < 4u {
                    let variant = row.variants[lod];
                    camera_args[idx].index_count = variant.span.y;
                    camera_args[idx].first_index = variant.span.x;
                    b = variant.bounds;
                    keep = keep && variant.span.y != 0u;
                } else {
                    camera_args[idx].index_count = 0u;
                    keep = false;
                }
            } else {
                keep = keep && lod == row.lod.y;
            }
        }
        keep = keep && visible(b, 0u, 6u, 0.0);
        if b.aabb_max.w <= 0.0 {
            keep = keep && camera_args[idx].index_count != 0u;
        }
        camera_args[idx].instance_count = select(0u, 1u, keep);
        return;
    }
    let idx = gid.x - params.camera_count;
    if (idx >= params.sun_count) { return; }
    let group = sun_groups[idx];
    var count = 0u;
    for (var i = 0u; i < group.count; i++) {
        let row = sun_rows[group.first + i];
        if (sun_visible(row)) {
            sun_args[group.first + count] = DrawIndexedIndirect(row.draw.y, 1u, row.draw.x, 0, row.draw.z);
            count += 1u;
        }
    }
    sun_counts[group.first] = count;
}

fn distance_sq(v: vec3<f32>) -> f32 {
    return v.x * v.x + v.y * v.y + v.z * v.z;
}

fn selected_lod(owner: LodOwner, raw: f32) -> u32 {
    var d = raw;
    switch owner.control.x {
        case 1u: { d = raw / owner.metric.x; }
        case 2u: { d = raw * owner.metric.x; }
        case 3u: { d = bitcast<f32>(0x7f800000u); }
        default: {}
    }
    for (var j = 0u; j < 2u; j++) {
        let scan = owner.scans[j];
        var x = d;
        switch scan.control.z {
            case 1u: { x = d * scan.transform.x; }
            case 2u: { x = d * scan.transform.x + scan.transform.y; }
            case 3u: { x = scan.transform.z * (d * scan.transform.x + scan.transform.y); }
            default: {}
        }
        for (var i = scan.control.x; i < min(scan.control.y, 4u); i++) {
            if x < owner.thresholds[i] { return i; }
        }
    }
    return owner.control.y;
}

fn model_lod(slot: u32, eye: vec4<f32>, scale: vec4<f32>, sun: bool) -> u32 {
    if slot >= u32(scale.w) { return 0xffffffffu; }
    if eye.w == 0.0 { return 0u; }
    let owner = lod_owners[slot];
    if owner.control.z != 0u {
        var d2 = distance_sq(select(owner.origin.xyz, owner.cull_origin.xyz, sun) - eye.xyz);
        if scale.y > 0.0 {
            d2 = d2 * scale.x * scale.x;
        }
        let cull = f32(owner.control.z);
        if cull * cull <= d2 { return 0xffffffffu; }
    }
    return selected_lod(owner, sqrt(distance_sq(eye.xyz - owner.origin.xyz)));
}

fn lod_visible(lod: vec4<u32>, eye: vec4<f32>, scale: vec4<f32>, sun: bool) -> bool {
    return scale.z == 0.0 || lod.x == 0xffffffffu || model_lod(lod.x, eye, scale, sun) == lod.y;
}

fn authored_visible(bounds: CullBounds, first: u32, count: u32) -> bool {
    if bounds.aabb_max.w <= 0.0 { return true; }
    for (var i = 0u; i < count; i++) {
        let p = params.planes[first + i];
        let dist = dot(p.xyz, bounds.aabb_min.xyz) + p.w;
        let radius = dot(abs(p.xyz), bounds.aabb_max.xyz);
        if dist + radius <= 0.0 { return false; }
    }
    return true;
}

fn sun_visible(row: SunRow) -> bool {
    let plane_count = select(params.sun_plane0, params.sun_plane1, row.draw.w == 1u);
    let first_plane = 6u + row.draw.w * 16u;
    if row.draw.y == 0u || !lod_visible(row.lod, params.sun_eye, params.sun_lod_scale, true) { return false; }
    var keep = authored_visible(row.authored_model, first_plane + 6u, plane_count - 6u);
    if (row.bounds.aabb_max.w > 0.0) {
        // Static BSP candidates replace the old CPU authored DPVS plane test.
        if (row.bounds.aabb_min.w > 0.0) {
            for (var i = 6u; i < plane_count; i++) {
                let p = params.planes[first_plane + i];
                let corner = select(row.bounds.aabb_min.xyz, row.bounds.aabb_max.xyz, p.xyz >= vec3<f32>(0.0));
                if (dot(p.xyz, corner) + p.w <= 0.0) { keep = false; }
            }
        }
        // Keep the shadow-map frustum's established conservative margin.
        let expanded = CullBounds(
            vec4<f32>(row.bounds.aabb_min.xyz - vec3<f32>(16.0), 0.0),
            vec4<f32>(row.bounds.aabb_max.xyz + vec3<f32>(16.0), 1.0));
        keep = keep && visible(expanded, first_plane, 6u, -1.0);
    }
    return keep;
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CullParamsUniform {
    planes: [[f32; 4]; 48],
    camera_count: u32,
    sun_count: u32,
    sun_plane_counts: [u32; 2],
    sun_eye: [f32; 4],
    sun_lod_scale: [f32; 4],
    camera_eye: [f32; 4],
    camera_lod_scale: [f32; 4],
    camera_model_plane_count: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CameraVariant {
    bounds: DrawCullBounds,
    span: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CameraRow {
    bounds: DrawCullBounds,
    authored_model: DrawCullBounds,
    lod: [u32; 4],
    variants: [CameraVariant; 4],
}

impl CameraRow {
    fn from_draw(draw: &PreparedExactDraw) -> Self {
        let b = draw
            .cull_bounds
            .map_or(DrawCullBounds::UNBOUNDED, |(min, max)| {
                DrawCullBounds::from_aabb(min, max)
            });
        CameraRow {
            bounds: b,
            authored_model: draw
                .model_authored_bounds
                .map_or(DrawCullBounds::UNBOUNDED, |b| {
                    DrawCullBounds::from_aabb(b.mid(), b.half())
                }),
            lod: draw.model_lod.map_or([u32::MAX, 0, 0, 0], |(slot, lod)| {
                [
                    slot,
                    u32::from(lod),
                    u32::from(draw.camera_lod_variants.is_some()),
                    0,
                ]
            }),
            variants: std::array::from_fn(|i| {
                let variant = draw
                    .camera_lod_variants
                    .as_ref()
                    .map(|v| v[i])
                    .unwrap_or_default();
                CameraVariant {
                    bounds: variant
                        .bounds
                        .map_or(DrawCullBounds::UNBOUNDED, |(lo, hi)| {
                            DrawCullBounds::from_aabb(lo, hi)
                        }),
                    span: [variant.start, variant.count, 0, 0],
                }
            }),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SunRow {
    bounds: DrawCullBounds,
    authored_model: DrawCullBounds,
    draw: [u32; 4],
    lod: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuLodScan {
    control: [u32; 4],
    transform: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuLodOwner {
    origin: [f32; 4],
    cull_origin: [f32; 4],
    thresholds: [f32; 4],
    metric: [f32; 4],
    control: [u32; 4],
    scans: [GpuLodScan; 2],
}

impl From<crate::contracts::ModelLodOwner> for GpuLodOwner {
    fn from(owner: crate::contracts::ModelLodOwner) -> Self {
        use crate::contracts::{LodMetric, LodTransform};
        let (mode, factor) = match owner.program.metric {
            LodMetric::Raw => (0, 1.0),
            LodMetric::Divide(v) => (1, v),
            LodMetric::Multiply(v) => (2, v),
            LodMetric::Infinite => (3, 0.0),
        };
        let vec3 = |v: [f32; 3]| [v[0], v[1], v[2], 0.0];
        Self {
            origin: vec3(owner.origin),
            cull_origin: vec3(owner.cull_origin),
            thresholds: owner.program.thresholds,
            metric: [factor, 0.0, 0.0, 0.0],
            control: [
                mode,
                owner.program.fallback.map_or(u32::MAX, u32::from),
                u32::from(owner.cull_distance),
                0,
            ],
            scans: owner.program.scans.map(|scan| {
                let Some(scan) = scan else {
                    return GpuLodScan {
                        control: [0; 4],
                        transform: [0.0; 4],
                    };
                };
                let (mode, scale, bias, post) = match scan.transform {
                    LodTransform::Identity => (0, 1.0, 0.0, 1.0),
                    LodTransform::Multiply(s) => (1, s, 0.0, 1.0),
                    LodTransform::Affine(s, b) => (2, s, b, 1.0),
                    LodTransform::AffinePost(s, b, p) => (3, s, b, p),
                };
                GpuLodScan {
                    control: [u32::from(scan.start), u32::from(scan.end), mode, 0],
                    transform: [scale, bias, post, 0.0],
                }
            }),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct SunGroup {
    pub(super) first: u32,
    pub(super) count: u32,
}

fn same_sun_group(a: &PreparedExactDraw, b: &PreparedExactDraw) -> bool {
    a.pipeline == b.pipeline
        && a.tess == b.tess
        && a.ring_epoch == b.ring_epoch
        && a.texture_chunk == b.texture_chunk
        && (a.depth_min, a.depth_max) == (b.depth_min, b.depth_max)
        && a.slice_clip.as_deref() == b.slice_clip.as_deref()
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct DrawCullBounds {
    pub(super) aabb_min: [f32; 4],
    pub(super) aabb_max: [f32; 4],
}

impl DrawCullBounds {
    pub(super) const UNBOUNDED: Self = Self {
        aabb_min: [0.0; 4],
        aabb_max: [0.0; 4],
    };

    pub(super) fn from_aabb(min: [f32; 3], max: [f32; 3]) -> Self {
        Self {
            aabb_min: [min[0], min[1], min[2], 0.0],
            aabb_max: [max[0], max[1], max[2], 1.0],
        }
    }
}

pub(super) fn extract_frustum_planes(clip_from_world: Mat4) -> [[f32; 4]; 6] {
    let m = clip_from_world.to_cols_array_2d();
    let r0 = [m[0][0], m[1][0], m[2][0], m[3][0]];
    let r1 = [m[0][1], m[1][1], m[2][1], m[3][1]];
    let r2 = [m[0][2], m[1][2], m[2][2], m[3][2]];
    let r3 = [m[0][3], m[1][3], m[2][3], m[3][3]];
    let normalize = |p: [f32; 4]| -> [f32; 4] {
        let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        if len > 1e-6 {
            [p[0] / len, p[1] / len, p[2] / len, p[3] / len]
        } else {
            [0.0, 0.0, 0.0, 1.0]
        }
    };
    let add = |a: [f32; 4], b: [f32; 4]| [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]];
    let sub = |a: [f32; 4], b: [f32; 4]| [a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3]];
    [
        normalize(add(r3, r0)), // left
        normalize(sub(r3, r0)), // right
        normalize(add(r3, r1)), // bottom
        normalize(sub(r3, r1)), // top
        normalize(sub(r3, r2)), // near (reverse-Z)
        normalize(r2),          // far  (reverse-Z)
    ]
}

pub(super) struct CameraCull<'a> {
    pub(super) bounds_delta_from: Option<u64>,
    pub(super) changed_bounds: &'a [usize],
    pub(super) draws: &'a [PreparedExactDraw],
    pub(super) revision: u64,
    pub(super) args: &'a Buffer,
    pub(super) clip: Mat4,
    pub(super) lod: Option<&'a crate::contracts::ModelLodFrame>,
    pub(super) authored_planes: &'a [[f32; 4]],
}

pub(super) struct SunDrawList<'a> {
    pub(super) world: &'a [PreparedExactDraw],
    pub(super) dynamic: &'a [PreparedExactDraw],
    pub(super) smodel: &'a [PreparedExactDraw],
    pub(super) revision: u64,
    pub(super) clip: Mat4,
    pub(super) authored_planes: crate::contracts::SunShadowClipPlanes,
}

pub(super) struct SunCull<'a> {
    pub(super) lists: [Option<SunDrawList<'a>>; 2],
    pub(super) generation: u64,
    pub(super) lod: Option<&'a crate::contracts::ModelLodFrame>,
}

pub(super) struct SunIndirectViews<'a> {
    pub(super) buffer: &'a Buffer,
    pub(super) offsets: [u32; 2],
    pub(super) counts: &'a Buffer,
    pub(super) groups: [&'a [SunGroup]; 2],
}

struct CullPipeline {
    layout: BindGroupLayout,
    pipeline: ComputePipeline,
    uniform: Buffer,
    dummy_camera_args: Buffer,
    camera_bounds: Buffer,
    sun_rows: Buffer,
    sun_args: Buffer,
    sun_groups: Buffer,
    sun_counts: Buffer,
    lod_owners: Buffer,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SunRowsKey {
    generation: u64,
    revisions: [Option<u64>; 2],
}

#[derive(Clone, Copy, PartialEq)]
struct SunStamp {
    rows: SunRowsKey,
    clips: [Option<[u32; 16]>; 2],
    authored: [Option<crate::contracts::SunShadowClipPlanes>; 2],
    lod: Option<(u64, Option<[u32; 3]>, Option<u32>)>,
}

#[derive(Default)]
pub(super) struct GpuFrustumCuller {
    pipeline: Option<CullPipeline>,
    device: Option<NativeDevice>,
    camera_cap: usize,
    camera_bounds_scratch: Vec<CameraRow>,
    camera_dirty_ranges: Vec<std::ops::Range<usize>>,
    camera_bounds_revision: Option<u64>,
    last_camera: Option<(
        u64,
        [u32; 16],
        Buffer,
        Option<(u64, Option<[u32; 3]>, Option<u32>)>,
        Vec<[f32; 4]>,
    )>,
    sun_cap: usize,
    sun_groups: Vec<SunGroup>,
    sun_group_offsets: [usize; 2],
    sun_offsets: [u32; 2],
    sun_key: Option<SunRowsKey>,
    lod_source: Option<std::sync::Arc<Vec<crate::contracts::ModelLodOwner>>>,
    lod_cap: usize,
    lod_revision: u64,
    last_sun: Option<SunStamp>,
    cached_bg: Option<(Buffer, BindGroup)>,
}

fn storage(device: &NativeDevice, label: &'static str, bytes: u64, extra: BufferUsages) -> Buffer {
    device.create_buffer(&BufferDescriptor {
        label: Some(label),
        size: bytes,
        usage: BufferUsages::STORAGE | BufferUsages::COPY_DST | extra,
        mapped_at_creation: false,
    })
}

/// Encode the upload in the same command buffer as its consumer. In the
/// exceptional shadow-refusal path the camera may be republished after the
/// first dispatch; queue writes would otherwise overwrite the first uniform.
fn upload(device: &NativeDevice, encoder: &mut CommandEncoder, target: &Buffer, bytes: &[u8]) {
    upload_at(device, encoder, target, 0, bytes);
}

fn upload_at(
    device: &NativeDevice,
    encoder: &mut CommandEncoder,
    target: &Buffer,
    offset: u64,
    bytes: &[u8],
) {
    if bytes.is_empty() {
        return;
    }
    let input = device.create_buffer_init(&BufferInitDescriptor {
        label: Some("frustum_cull_upload"),
        contents: bytes,
        usage: BufferUsages::COPY_SRC,
    });
    encoder.copy_buffer_to_buffer(&input, 0, target, offset, bytes.len() as u64);
}

impl GpuFrustumCuller {
    fn ensure_pipeline(&mut self, device: &NativeDevice) {
        if self
            .device
            .as_ref()
            .is_some_and(|old| old.wgpu_device() == device.wgpu_device())
        {
            return;
        }
        *self = Self::default();
        let entry = |binding, ty| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::COMPUTE,
            ty: BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("iw4_camera_sun_cull_layout"),
            entries: &[
                entry(0, BufferBindingType::Uniform),
                entry(1, BufferBindingType::Storage { read_only: true }),
                entry(2, BufferBindingType::Storage { read_only: false }),
                entry(3, BufferBindingType::Storage { read_only: true }),
                entry(4, BufferBindingType::Storage { read_only: false }),
                entry(5, BufferBindingType::Storage { read_only: true }),
                entry(6, BufferBindingType::Storage { read_only: false }),
                entry(7, BufferBindingType::Storage { read_only: true }),
            ],
        });
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("iw4_camera_sun_cull_wgsl"),
            source: ShaderSource::Wgsl(CULL_WGSL.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("iw4_camera_sun_cull_pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some("iw4_camera_sun_cull_pipeline"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("cull_main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let uniform = device.create_buffer(&BufferDescriptor {
            label: Some("iw4_camera_sun_cull_uniform"),
            size: std::mem::size_of::<CullParamsUniform>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Bind valid, non-aliasing residents even when a lane has zero work.
        let dummy_camera_args =
            storage(device, "camera_cull_empty_args", 20, BufferUsages::empty());
        let camera_bounds = storage(
            device,
            "camera_cull_bounds",
            std::mem::size_of::<CameraRow>() as u64,
            BufferUsages::empty(),
        );
        let sun_rows = storage(
            device,
            "sun_cull_rows",
            std::mem::size_of::<SunRow>() as u64,
            BufferUsages::empty(),
        );
        let sun_args = storage(device, "sun_indirect_commands", 20, BufferUsages::INDIRECT);
        let sun_groups = storage(
            device,
            "sun_cull_groups",
            std::mem::size_of::<SunGroup>() as u64,
            BufferUsages::empty(),
        );
        let sun_counts = storage(device, "sun_indirect_counts", 4, BufferUsages::INDIRECT);
        let lod_owners = storage(
            device,
            "model_lod_owners",
            std::mem::size_of::<GpuLodOwner>() as u64,
            BufferUsages::empty(),
        );
        self.lod_cap = 1;
        self.camera_cap = 1;
        self.sun_cap = 1;
        self.pipeline = Some(CullPipeline {
            layout,
            pipeline,
            uniform,
            dummy_camera_args,
            camera_bounds,
            sun_rows,
            sun_args,
            sun_groups,
            sun_counts,
            lod_owners,
        });
        self.device = Some(device.clone());
    }

    pub(super) fn invalidate_visibility(&mut self) {
        self.last_camera = None;
    }

    fn prepare_camera(
        &mut self,
        camera: &CameraCull<'_>,
        device: &NativeDevice,
        encoder: &mut CommandEncoder,
    ) {
        if self.camera_bounds_revision == Some(camera.revision) {
            return;
        }
        let needed = camera.draws.len();

        let pipe = self.pipeline.as_mut().expect("cull pipeline");
        let reallocated = needed > self.camera_cap;
        if reallocated {
            self.camera_cap = needed.max(256).next_power_of_two();
            pipe.camera_bounds = storage(
                device,
                "camera_cull_bounds",
                (self.camera_cap * std::mem::size_of::<CameraRow>()) as u64,
                BufferUsages::empty(),
            );
            self.cached_bg = None;
        }
        let full = reallocated
            || self.camera_bounds_revision.is_none()
            || self.camera_bounds_revision != camera.bounds_delta_from;
        let ranges = &mut self.camera_dirty_ranges;
        ranges.clear();
        if full {
            ranges.push(0..needed);
        } else {
            for &i in camera.changed_bounds {
                // Bridge at most one page to avoid a GPU copy command for each tiny hole.
                if let Some(last) = ranges.last_mut()
                    && i - last.end <= 4096 / std::mem::size_of::<CameraRow>()
                {
                    last.end = i + 1;
                } else {
                    ranges.push(i..i + 1);
                }
            }
        }
        let staging = &mut self.camera_bounds_scratch;
        staging.clear();
        for range in ranges.iter() {
            staging.extend(camera.draws[range.clone()].iter().map(CameraRow::from_draw));
        }
        if !staging.is_empty() {
            let buffer = device.create_buffer_init(&BufferInitDescriptor {
                label: Some("camera_bounds_upload"),
                contents: bytemuck::cast_slice(staging),
                usage: BufferUsages::COPY_SRC,
            });
            let stride = std::mem::size_of::<CameraRow>() as u64;
            let mut offset = 0;
            for range in ranges.iter() {
                let bytes = range.len() as u64 * stride;
                encoder.copy_buffer_to_buffer(
                    &buffer,
                    offset,
                    &pipe.camera_bounds,
                    range.start as u64 * stride,
                    bytes,
                );
                offset += bytes;
            }
        }
        self.camera_bounds_revision = Some(camera.revision);
    }

    fn prepare_lod(
        &mut self,
        lod: &crate::contracts::ModelLodFrame,
        device: &NativeDevice,
        encoder: &mut CommandEncoder,
    ) -> Option<()> {
        if self
            .lod_source
            .as_ref()
            .is_some_and(|old| std::sync::Arc::ptr_eq(old, &lod.owners))
        {
            return Some(());
        }
        let cap = lod.owners.len().max(1).next_power_of_two();
        let bytes = cap as u64 * std::mem::size_of::<GpuLodOwner>() as u64;
        if bytes > u64::from(device.limits().max_storage_buffer_binding_size) {
            return None;
        }
        let pipe = self.pipeline.as_mut().expect("cull pipeline");
        if cap > self.lod_cap {
            self.lod_cap = cap;
            pipe.lod_owners = storage(device, "model_lod_owners", bytes, BufferUsages::empty());
            self.cached_bg = None;
        }
        let owners: Vec<GpuLodOwner> = lod.owners.iter().copied().map(Into::into).collect();
        upload(
            device,
            encoder,
            &pipe.lod_owners,
            bytemuck::cast_slice(&owners),
        );
        self.lod_source = Some(std::sync::Arc::clone(&lod.owners));
        self.lod_revision = self.lod_revision.wrapping_add(1);
        Some(())
    }

    fn prepare_sun(
        &mut self,
        sun: &SunCull<'_>,
        device: &NativeDevice,
        encoder: &mut CommandEncoder,
    ) -> Option<SunStamp> {
        if sun.lists.iter().all(Option::is_none) {
            return None;
        }
        let key = SunRowsKey {
            generation: sun.generation,
            revisions: sun
                .lists
                .each_ref()
                .map(|list| list.as_ref().map(|list| list.revision)),
        };
        if self.sun_key != Some(key) {
            let mut rows = Vec::new();
            let mut groups = Vec::<SunGroup>::new();
            let mut offsets = [0; 2];
            let mut group_offsets = [0; 2];
            for (partition, list) in sun.lists.iter().enumerate() {
                offsets[partition] = u32::try_from(rows.len()).ok()?;
                group_offsets[partition] = groups.len();
                if let Some(list) = list {
                    // Each GPU group must share every bound render state.
                    for lane in [list.world, list.dynamic, list.smodel] {
                        let mut previous = None;
                        for draw in lane {
                            let first = u32::try_from(rows.len()).ok()?;
                            if previous.is_some_and(|prev| same_sun_group(prev, draw))
                                && let Some(group) = groups.last_mut()
                            {
                                group.count += 1;
                            } else {
                                groups.push(SunGroup { first, count: 1 });
                            }
                            previous = Some(draw);
                            let bounds =
                                draw.cull_bounds
                                    .map_or(DrawCullBounds::UNBOUNDED, |(lo, hi)| {
                                        let mut bounds = DrawCullBounds::from_aabb(lo, hi);
                                        bounds.aabb_min[3] =
                                            if draw.tess == super::ExactTessBind::World {
                                                1.0
                                            } else {
                                                0.0
                                            };
                                        bounds
                                    });
                            let authored_model = draw
                                .model_authored_bounds
                                .map_or(DrawCullBounds::UNBOUNDED, |b| {
                                    DrawCullBounds::from_aabb(b.mid(), b.half())
                                });
                            rows.push(SunRow {
                                bounds,
                                authored_model,
                                draw: [
                                    draw.start,
                                    draw.count,
                                    draw.constant_base?,
                                    partition as u32,
                                ],
                                lod: draw.model_lod.map_or([u32::MAX, 0, 0, 0], |(slot, lod)| {
                                    [slot, u32::from(lod), 0, 0]
                                }),
                            });
                        }
                    }
                }
            }
            if rows.is_empty() {
                return None;
            }
            let cap = rows.len().max(128).next_power_of_two();
            let limit = u64::from(device.limits().max_storage_buffer_binding_size);
            if cap as u64 * std::mem::size_of::<SunRow>() as u64 > limit {
                return None;
            }
            let pipe = self.pipeline.as_mut().expect("cull pipeline");
            if self.sun_cap < cap {
                self.sun_cap = cap;
                pipe.sun_rows = storage(
                    device,
                    "sun_cull_rows",
                    cap as u64 * std::mem::size_of::<SunRow>() as u64,
                    BufferUsages::empty(),
                );
                pipe.sun_args = storage(
                    device,
                    "sun_indirect_commands",
                    cap as u64 * 20,
                    BufferUsages::INDIRECT,
                );
                pipe.sun_groups = storage(
                    device,
                    "sun_cull_groups",
                    cap as u64 * std::mem::size_of::<SunGroup>() as u64,
                    BufferUsages::empty(),
                );
                pipe.sun_counts = storage(
                    device,
                    "sun_indirect_counts",
                    cap as u64 * 4,
                    BufferUsages::INDIRECT,
                );
                self.cached_bg = None;
            }
            upload(device, encoder, &pipe.sun_rows, bytemuck::cast_slice(&rows));
            upload(
                device,
                encoder,
                &pipe.sun_groups,
                bytemuck::cast_slice(&groups),
            );
            self.sun_offsets = offsets;
            self.sun_group_offsets = group_offsets;
            self.sun_groups = groups;
            self.sun_key = Some(key);
            self.last_sun = None;
        }
        let lod = if let Some(lod) = sun.lod {
            self.prepare_lod(lod, device, encoder)?;
            Some((
                self.lod_revision,
                lod.eye.map(|v| v.map(f32::to_bits)),
                lod.scale_last.map(f32::to_bits),
            ))
        } else {
            None
        };
        Some(SunStamp {
            rows: key,
            clips: sun.lists.each_ref().map(|list| {
                list.as_ref()
                    .map(|list| list.clip.to_cols_array().map(f32::to_bits))
            }),
            authored: sun
                .lists
                .each_ref()
                .map(|list| list.as_ref().map(|list| list.authored_planes)),
            lod,
        })
    }

    pub(super) fn dispatch<'a>(
        &'a mut self,
        camera: Option<CameraCull<'_>>,
        sun: Option<SunCull<'_>>,
        device: &NativeDevice,
        encoder: &mut CommandEncoder,
    ) -> Option<SunIndirectViews<'a>> {
        let camera = camera.filter(|camera| !camera.draws.is_empty());
        if camera.is_none() {
            self.invalidate_visibility();
        }
        if camera.is_none()
            && sun
                .as_ref()
                .is_none_or(|sun| sun.lists.iter().all(Option::is_none))
        {
            return None;
        }
        self.ensure_pipeline(device);
        let mut uniform = CullParamsUniform {
            planes: [[0.0; 4]; 48],
            camera_count: 0,
            sun_count: 0,
            sun_plane_counts: [0; 2],
            sun_eye: [0.0; 4],
            sun_lod_scale: [0.0; 4],
            camera_eye: [0.0; 4],
            camera_lod_scale: [0.0; 4],
            camera_model_plane_count: [0; 4],
        };
        if let Some(camera) = camera.as_ref() {
            let matrix = camera.clip.to_cols_array().map(f32::to_bits);
            let lod_stamp = camera.lod.map(|lod| {
                self.prepare_lod(lod, device, encoder)
                    .expect("camera model LOD table exceeds storage limit");
                (
                    self.lod_revision,
                    lod.eye.map(|v| v.map(f32::to_bits)),
                    lod.scale_last.map(f32::to_bits),
                )
            });
            if self
                .last_camera
                .as_ref()
                .is_none_or(|(rev, clip, args, lod, planes)| {
                    *rev != camera.revision
                        || *clip != matrix
                        || args != camera.args
                        || *lod != lod_stamp
                        || planes.as_slice() != camera.authored_planes
                })
            {
                self.prepare_camera(camera, device, encoder);
                uniform.camera_count = camera.draws.len() as u32;
                uniform.planes[..6].copy_from_slice(&extract_frustum_planes(camera.clip));
                if let Some(lod) = camera.lod {
                    if let Some(eye) = lod.eye {
                        uniform.camera_eye = [eye[0], eye[1], eye[2], 1.0];
                    }
                    uniform.camera_lod_scale = [
                        lod.scale_last.unwrap_or(1.0),
                        lod.scale_last.is_some() as u8 as f32,
                        1.0,
                        lod.owners.len() as f32,
                    ];
                    let count = camera.authored_planes.len();
                    assert!(
                        count <= 10,
                        "camera authored plane count exceeds GPU capacity"
                    );
                    uniform.planes[38..38 + count].copy_from_slice(camera.authored_planes);
                    uniform.camera_model_plane_count[0] = count as u32;
                }
                self.last_camera = Some((
                    camera.revision,
                    matrix,
                    camera.args.clone(),
                    lod_stamp,
                    camera.authored_planes.to_vec(),
                ));
            }
        }
        let sun_stamp = sun
            .as_ref()
            .and_then(|sun| self.prepare_sun(sun, device, encoder));
        if let Some(stamp) = sun_stamp {
            if self.last_sun != Some(stamp) {
                uniform.sun_count = self.sun_groups.len() as u32;
                if let Some(lod) = sun.as_ref().and_then(|sun| sun.lod) {
                    if let Some(eye) = lod.eye {
                        uniform.sun_eye = [eye[0], eye[1], eye[2], 1.0];
                    }
                    uniform.sun_lod_scale = [
                        lod.scale_last.unwrap_or(1.0),
                        lod.scale_last.is_some() as u8 as f32,
                        1.0,
                        lod.owners.len() as f32,
                    ];
                }
                for (partition, list) in sun.as_ref().expect("sun stamp").lists.iter().enumerate() {
                    if let Some(list) = list {
                        let start = 6 + partition * 16;
                        uniform.planes[start..start + 6]
                            .copy_from_slice(&extract_frustum_planes(list.clip));
                        let authored = list.authored_planes.as_slice();
                        uniform.planes[start + 6..start + 6 + authored.len()]
                            .copy_from_slice(authored);
                        uniform.sun_plane_counts[partition] = (6 + authored.len()) as u32;
                    }
                }
                self.last_sun = Some(stamp);
            }
        }

        let pipe = self.pipeline.as_ref().expect("cull pipeline");
        let total = uniform.camera_count + uniform.sun_count;
        if total != 0 {
            upload(device, encoder, &pipe.uniform, bytemuck::bytes_of(&uniform));
            let camera_args = camera
                .as_ref()
                .map_or(&pipe.dummy_camera_args, |camera| camera.args);
            if self
                .cached_bg
                .as_ref()
                .is_none_or(|(buf, _)| buf != camera_args)
            {
                let bind_group = device.create_bind_group(&BindGroupDescriptor {
                    label: Some("iw4_camera_sun_cull_bind"),
                    layout: &pipe.layout,
                    entries: &[
                        BindGroupEntry {
                            binding: 0,
                            resource: pipe.uniform.as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 1,
                            resource: pipe.camera_bounds.as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 2,
                            resource: camera_args.as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 3,
                            resource: pipe.sun_rows.as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 4,
                            resource: pipe.sun_args.as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 5,
                            resource: pipe.sun_groups.as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 6,
                            resource: pipe.sun_counts.as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 7,
                            resource: pipe.lod_owners.as_entire_binding(),
                        },
                    ],
                });
                self.cached_bg = Some((camera_args.clone(), bind_group));
            }
            let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
                label: Some("iw4_camera_sun_frustum_cull"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipe.pipeline);
            pass.set_bind_group(0, &self.cached_bg.as_ref().expect("cull bind").1, &[]);
            pass.dispatch_workgroups(total.div_ceil(64), 1, 1);
        }
        sun_stamp.map(|_| SunIndirectViews {
            buffer: &pipe.sun_args,
            offsets: self.sun_offsets,
            counts: &pipe.sun_counts,
            groups: [
                &self.sun_groups[..self.sun_group_offsets[1]],
                &self.sun_groups[self.sun_group_offsets[1]..],
            ],
        })
    }
}
