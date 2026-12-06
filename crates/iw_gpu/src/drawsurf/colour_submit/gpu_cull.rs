use super::PreparedExactDraw;
use glam::Mat4;
use render_frame::NativeDevice;
use wgpu::util::{BufferInitDescriptor, DeviceExt};
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingType, Buffer, BufferBindingType, BufferDescriptor, BufferUsages,
    CommandEncoder, ComputePassDescriptor, ComputePipeline, ComputePipelineDescriptor,
    PipelineLayoutDescriptor, ShaderModuleDescriptor, ShaderSource, ShaderStages,
};

const CULL_WGSL: &str = r#"
struct CullParams {
    planes: array<vec4<f32>, 38>,
    camera_count: u32,
    sun_count: u32,
    sun_plane0: u32,
    sun_plane1: u32,
}
struct CullBounds {
    aabb_min: vec4<f32>,
    aabb_max: vec4<f32>,
}
struct SunRow {
    bounds: CullBounds,
    draw: vec4<u32>,
}
struct DrawIndexedIndirect {
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
}
@group(0) @binding(0) var<uniform> params: CullParams;
@group(0) @binding(1) var<storage, read> camera_bounds: array<CullBounds>;
@group(0) @binding(2) var<storage, read_write> camera_args: array<DrawIndexedIndirect>;
@group(0) @binding(3) var<storage, read> sun_rows: array<SunRow>;
@group(0) @binding(4) var<storage, read_write> sun_args: array<DrawIndexedIndirect>;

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
        let b = camera_bounds[idx];
        var keep = visible(b, 0u, 6u, 0.0);
        if (b.aabb_max.w <= 0.0) {
            keep = camera_args[idx].index_count != 0u;
        }
        camera_args[idx].instance_count = select(0u, 1u, keep);
        return;
    }
    let idx = gid.x - params.camera_count;
    if (idx >= params.sun_count) { return; }
    let row = sun_rows[idx];
    let plane_count = select(params.sun_plane0, params.sun_plane1, row.draw.w == 1u);
    let first_plane = 6u + row.draw.w * 16u;
    var keep = row.draw.y != 0u;
    if (row.bounds.aabb_max.w > 0.0) {
        // Static BSP candidates replace the old CPU authored DPVS plane
        // test. Smodel rows are already selected by their CPU LOD lane.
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
    sun_args[idx] = DrawIndexedIndirect(row.draw.y, select(0u, 1u, keep), row.draw.x, 0, row.draw.z);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CullParamsUniform {
    planes: [[f32; 4]; 38],
    camera_count: u32,
    sun_count: u32,
    sun_plane_counts: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SunRow {
    bounds: DrawCullBounds,
    draw: [u32; 4],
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
    pub(super) draws: &'a [PreparedExactDraw],
    pub(super) revision: u64,
    pub(super) args: &'a Buffer,
    pub(super) clip: Mat4,
}

pub(super) struct SunDrawList<'a> {
    pub(super) world: &'a [PreparedExactDraw],
    pub(super) smodel: &'a [PreparedExactDraw],
    pub(super) revision: u64,
    pub(super) clip: Mat4,
    pub(super) authored_planes: render_frame::SunShadowClipPlanes,
}

pub(super) struct SunCull<'a> {
    pub(super) lists: [Option<SunDrawList<'a>>; 2],
    pub(super) generation: u64,
}

pub(super) struct SunIndirectViews<'a> {
    pub(super) buffer: &'a Buffer,
    pub(super) offsets: [u32; 2],
}

struct CullPipeline {
    layout: BindGroupLayout,
    pipeline: ComputePipeline,
    uniform: Buffer,
    dummy_camera_args: Buffer,
    camera_bounds: Buffer,
    sun_rows: Buffer,
    sun_args: Buffer,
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
    authored: [Option<render_frame::SunShadowClipPlanes>; 2],
}

#[derive(Default)]
pub(super) struct GpuFrustumCuller {
    pipeline: Option<CullPipeline>,
    device: Option<NativeDevice>,
    camera_cap: usize,
    camera_bounds_scratch: Vec<DrawCullBounds>,
    camera_bounds_hash: u64,
    camera_bounds_len: usize,
    camera_bounds_revision: Option<u64>,
    last_camera: Option<(u64, [u32; 16], Buffer)>,
    sun_cap: usize,
    sun_count: usize,
    sun_offsets: [u32; 2],
    sun_key: Option<SunRowsKey>,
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
fn upload(
    device: &NativeDevice,
    encoder: &mut CommandEncoder,
    target: &Buffer,
    bytes: &[u8],
) {
    if bytes.is_empty() { return; }
    let input = device.create_buffer_init(&BufferInitDescriptor {
        label: Some("frustum_cull_upload"),
        contents: bytes,
        usage: BufferUsages::COPY_SRC,
    });
    encoder.copy_buffer_to_buffer(&input, 0, target, 0, bytes.len() as u64);
}

impl GpuFrustumCuller {
    fn ensure_pipeline(&mut self, device: &NativeDevice) {
        if self.device.as_ref().is_some_and(|old| old.wgpu_device() == device.wgpu_device()) {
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
        let dummy_camera_args = storage(device, "camera_cull_empty_args", 20, BufferUsages::empty());
        let camera_bounds = storage(device, "camera_cull_bounds", std::mem::size_of::<DrawCullBounds>() as u64, BufferUsages::empty());
        let sun_rows = storage(device, "sun_cull_rows", std::mem::size_of::<SunRow>() as u64, BufferUsages::empty());
        let sun_args = storage(device, "sun_indirect_commands", 20, BufferUsages::INDIRECT);
        self.camera_cap = 1;
        self.sun_cap = 1;
        self.pipeline = Some(CullPipeline {
            layout, pipeline, uniform, dummy_camera_args, camera_bounds, sun_rows, sun_args,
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
        self.camera_bounds_scratch.clear();
        let mut hash = 0xcbf29ce484222325u64;
        for draw in camera.draws {
            let b = draw.cull_bounds.map_or(DrawCullBounds::UNBOUNDED, |(min, max)| {
                DrawCullBounds::from_aabb(min, max)
            });
            for &word in bytemuck::cast_slice::<DrawCullBounds, u32>(std::slice::from_ref(&b)) {
                hash ^= u64::from(word);
                hash = hash.wrapping_mul(0x100000001b3);
            }
            self.camera_bounds_scratch.push(b);
        }
        let needed = self.camera_bounds_scratch.len();
        let pipe = self.pipeline.as_mut().expect("cull pipeline");
        let reallocated = needed > self.camera_cap;
        if reallocated {
            self.camera_cap = needed.max(256).next_power_of_two();
            pipe.camera_bounds = storage(device, "camera_cull_bounds",
                (self.camera_cap * std::mem::size_of::<DrawCullBounds>()) as u64, BufferUsages::empty());
            self.cached_bg = None;
        }
        if reallocated || self.camera_bounds_hash != hash || self.camera_bounds_len != needed {
            upload(device, encoder, &pipe.camera_bounds, bytemuck::cast_slice(&self.camera_bounds_scratch));
            self.camera_bounds_hash = hash;
            self.camera_bounds_len = needed;
        }
        self.camera_bounds_revision = Some(camera.revision);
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
            revisions: sun.lists.each_ref().map(|list| list.as_ref().map(|list| list.revision)),
        };
        if self.sun_key != Some(key) {
            let mut rows = Vec::new();
            let mut offsets = [0; 2];
            for (partition, list) in sun.lists.iter().enumerate() {
                offsets[partition] = u32::try_from(rows.len()).ok()?;
                if let Some(list) = list {
                    for draw in list.world.iter().chain(list.smodel) {
                        let bounds = draw.cull_bounds.map_or(DrawCullBounds::UNBOUNDED, |(lo, hi)| {
                            let mut bounds = DrawCullBounds::from_aabb(lo, hi);
                            bounds.aabb_min[3] = if draw.tess == super::ExactTessBind::World { 1.0 } else { 0.0 };
                            bounds
                        });
                        rows.push(SunRow {
                            bounds,
                            draw: [draw.start, draw.count, draw.constant_base?, partition as u32],
                        });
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
                pipe.sun_rows = storage(device, "sun_cull_rows",
                    cap as u64 * std::mem::size_of::<SunRow>() as u64, BufferUsages::empty());
                pipe.sun_args = storage(device, "sun_indirect_commands", cap as u64 * 20, BufferUsages::INDIRECT);
                self.cached_bg = None;
            }
            upload(device, encoder, &pipe.sun_rows, bytemuck::cast_slice(&rows));
            self.sun_offsets = offsets;
            self.sun_count = rows.len();
            self.sun_key = Some(key);
            self.last_sun = None;
        }
        Some(SunStamp {
            rows: key,
            clips: sun.lists.each_ref().map(|list| list.as_ref().map(|list| list.clip.to_cols_array().map(f32::to_bits))),
            authored: sun.lists.each_ref().map(|list| list.as_ref().map(|list| list.authored_planes)),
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
        if camera.is_none() && sun.as_ref().is_none_or(|sun| sun.lists.iter().all(Option::is_none)) {
            return None;
        }
        self.ensure_pipeline(device);
        let mut uniform = CullParamsUniform {
            planes: [[0.0; 4]; 38],
            camera_count: 0,
            sun_count: 0,
            sun_plane_counts: [0; 2],
        };
        if let Some(camera) = camera.as_ref() {
            let matrix = camera.clip.to_cols_array().map(f32::to_bits);
            if self.last_camera.as_ref().is_none_or(|(rev, clip, args)| {
                *rev != camera.revision || *clip != matrix || args != camera.args
            }) {
                self.prepare_camera(camera, device, encoder);
                uniform.camera_count = camera.draws.len() as u32;
                uniform.planes[..6].copy_from_slice(&extract_frustum_planes(camera.clip));
                self.last_camera = Some((camera.revision, matrix, camera.args.clone()));
            }
        }
        let sun_stamp = sun.as_ref().and_then(|sun| self.prepare_sun(sun, device, encoder));
        if let Some(stamp) = sun_stamp {
            if self.last_sun != Some(stamp) {
                uniform.sun_count = self.sun_count as u32;
                for (partition, list) in sun.as_ref().expect("sun stamp").lists.iter().enumerate() {
                    if let Some(list) = list {
                        let start = 6 + partition * 16;
                        uniform.planes[start..start + 6].copy_from_slice(&extract_frustum_planes(list.clip));
                        let authored = list.authored_planes.as_slice();
                        uniform.planes[start + 6..start + 6 + authored.len()].copy_from_slice(authored);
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
            let camera_args = camera.as_ref().map_or(&pipe.dummy_camera_args, |camera| camera.args);
            if self.cached_bg.as_ref().is_none_or(|(buf, _)| buf != camera_args) {
                let bind_group = device.create_bind_group(&BindGroupDescriptor {
                    label: Some("iw4_camera_sun_cull_bind"),
                    layout: &pipe.layout,
                    entries: &[
                        BindGroupEntry { binding: 0, resource: pipe.uniform.as_entire_binding() },
                        BindGroupEntry { binding: 1, resource: pipe.camera_bounds.as_entire_binding() },
                        BindGroupEntry { binding: 2, resource: camera_args.as_entire_binding() },
                        BindGroupEntry { binding: 3, resource: pipe.sun_rows.as_entire_binding() },
                        BindGroupEntry { binding: 4, resource: pipe.sun_args.as_entire_binding() },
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
        })
    }
}
