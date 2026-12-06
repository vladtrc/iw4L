use std::sync::OnceLock;

use glam::Mat4;
use render_frame::{NativeDevice, NativeQueue};
use wgpu::{
    BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingType, Buffer, BufferBindingType, BufferDescriptor, BufferUsages,
    CommandEncoder, ComputePassDescriptor, ComputePipeline, ComputePipelineDescriptor,
    PipelineLayoutDescriptor, ShaderModuleDescriptor, ShaderSource, ShaderStages,
};

const CULL_WGSL: &str = r#"
struct CullParams {
    planes: array<vec4<f32>, 6>,
    draw_count: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

struct CullBounds {
    aabb_min: vec4<f32>,
    aabb_max: vec4<f32>,
}

struct DrawIndexedIndirect {
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
}

@group(0) @binding(0) var<uniform> params: CullParams;
@group(0) @binding(1) var<storage, read> bounds: array<CullBounds>;
@group(0) @binding(2) var<storage, read_write> indirect: array<DrawIndexedIndirect>;

@compute @workgroup_size(64)
fn cull_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= params.draw_count) {
        return;
    }
    let b = bounds[idx];
    if (b.aabb_max.w <= 0.0) {
        indirect[idx].instance_count = select(0u, 1u, indirect[idx].index_count != 0u);
        return;
    }
    let bmin = b.aabb_min.xyz;
    let bmax = b.aabb_max.xyz;
    var visible = true;
    for (var p = 0u; p < 6u; p = p + 1u) {
        let plane = params.planes[p];
        let px = select(bmin.x, bmax.x, plane.x >= 0.0);
        let py = select(bmin.y, bmax.y, plane.y >= 0.0);
        let pz = select(bmin.z, bmax.z, plane.z >= 0.0);
        if (dot(plane.xyz, vec3<f32>(px, py, pz)) + plane.w < 0.0) {
            visible = false;
            break;
        }
    }
    indirect[idx].instance_count = select(0u, 1u, visible);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CullParamsUniform {
    planes: [[f32; 4]; 6],
    draw_count: u32,
    _pad: [u32; 3],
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

pub(super) fn gpu_cull_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("IW4L_GPU_CULL").map_or(true, |v| {
            !matches!(v.trim(), "0" | "false" | "FALSE" | "no" | "off")
        })
    })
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

struct CullPipeline {
    layout: BindGroupLayout,
    pipeline: ComputePipeline,
}

#[derive(Default)]
pub(super) struct GpuFrustumCuller {
    pipeline: Option<CullPipeline>,
    device: Option<NativeDevice>,
    uniform_buf: Option<Buffer>,
    bounds_buf: Option<Buffer>,
    bounds_cap: usize,
    bounds_scratch: Vec<DrawCullBounds>,
    cached_bounds_hash: u64,
    cached_bounds_len: usize,
    cached_bounds_revision: Option<u64>,
    cached_bg: Option<(Buffer, wgpu::BindGroup)>,
    last_dispatch: Option<(u64, [u32; 16], Buffer)>,
}

impl GpuFrustumCuller {
    fn ensure_pipeline(&mut self, device: &NativeDevice) -> &CullPipeline {
        if self
            .device
            .as_ref()
            .is_none_or(|prev| prev.wgpu_device() != device.wgpu_device())
        {
            let dev = device.wgpu_device();
            let layout = dev.create_bind_group_layout(&BindGroupLayoutDescriptor {
                label: Some("iw4_gpu_cull_bgl"),
                entries: &[
                    BindGroupLayoutEntry {
                        binding: 0,
                        visibility: ShaderStages::COMPUTE,
                        ty: BindingType::Buffer {
                            ty: BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    BindGroupLayoutEntry {
                        binding: 1,
                        visibility: ShaderStages::COMPUTE,
                        ty: BindingType::Buffer {
                            ty: BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    BindGroupLayoutEntry {
                        binding: 2,
                        visibility: ShaderStages::COMPUTE,
                        ty: BindingType::Buffer {
                            ty: BufferBindingType::Storage { read_only: false },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });
            let module = dev.create_shader_module(ShaderModuleDescriptor {
                label: Some("iw4_gpu_cull_wgsl"),
                source: ShaderSource::Wgsl(CULL_WGSL.into()),
            });
            let pipeline_layout = dev.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: Some("iw4_gpu_cull_pl"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = dev.create_compute_pipeline(&ComputePipelineDescriptor {
                label: Some("iw4_gpu_cull_pipeline"),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some("cull_main"),
                compilation_options: Default::default(),
                cache: None,
            });
            self.uniform_buf = Some(dev.create_buffer(&BufferDescriptor {
                label: Some("iw4_gpu_cull_uniform"),
                size: std::mem::size_of::<CullParamsUniform>() as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.bounds_buf = None;
            self.bounds_cap = 0;
            self.cached_bounds_hash = 0;
            self.cached_bounds_len = 0;
            self.cached_bounds_revision = None;
            self.cached_bg = None;
            self.last_dispatch = None;
            self.pipeline = Some(CullPipeline { layout, pipeline });
            self.device = Some(device.clone());
        }
        self.pipeline
            .as_ref()
            .expect("gpu cull pipeline initialized")
    }

    pub(super) fn invalidate_visibility(&mut self) {
        self.last_dispatch = None;
    }

    pub(super) fn dispatch(
        &mut self,
        draws: &[super::PreparedExactDraw],
        revision: u64,
        indirect_buffer: &Buffer,
        clip_from_world: Mat4,
        device: &NativeDevice,
        queue: &NativeQueue,
        encoder: &mut CommandEncoder,
    ) {
        if !gpu_cull_enabled() || draws.is_empty() {
            return;
        }
        self.ensure_pipeline(device);
        let matrix = clip_from_world.to_cols_array().map(f32::to_bits);
        if self
            .last_dispatch
            .as_ref()
            .is_some_and(|(rev, clip, buffer)| {
                *rev == revision && *clip == matrix && buffer == indirect_buffer
            })
        {
            return;
        }
        let bounds_changed = self.cached_bounds_revision != Some(revision);
        let mut bounds_hash = self.cached_bounds_hash;
        if bounds_changed {
            self.bounds_scratch.clear();
            bounds_hash = 0xcbf29ce484222325;
            for d in draws {
                let b = d
                    .cull_bounds
                    .map_or(DrawCullBounds::UNBOUNDED, |(min, max)| {
                        DrawCullBounds::from_aabb(min, max)
                    });
                for word in bytemuck::cast_slice::<DrawCullBounds, u32>(std::slice::from_ref(&b)) {
                    bounds_hash ^= u64::from(*word);
                    bounds_hash = bounds_hash.wrapping_mul(0x100000001b3);
                }
                self.bounds_scratch.push(b);
            }
        }
        let needed = self.bounds_scratch.len();
        let mut bounds_reallocated = false;
        if self.bounds_buf.is_none() || needed > self.bounds_cap {
            let cap = needed.max(256).next_power_of_two();
            self.bounds_buf = Some(device.wgpu_device().create_buffer(&BufferDescriptor {
                label: Some("iw4_gpu_cull_bounds"),
                size: (cap * std::mem::size_of::<DrawCullBounds>()) as u64,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.bounds_cap = cap;
            bounds_reallocated = true;
            self.cached_bg = None;
        }

        let uniform = CullParamsUniform {
            planes: extract_frustum_planes(clip_from_world),
            draw_count: needed as u32,
            _pad: [0; 3],
        };
        let uniform_buf = self.uniform_buf.as_ref().expect("uniform buffer");
        let bounds_buf = self.bounds_buf.as_ref().expect("bounds buffer");
        queue.write_buffer(uniform_buf, 0, bytemuck::bytes_of(&uniform));
        if bounds_reallocated
            || self.cached_bounds_hash != bounds_hash
            || self.cached_bounds_len != needed
        {
            queue.write_buffer(bounds_buf, 0, bytemuck::cast_slice(&self.bounds_scratch));
            self.cached_bounds_hash = bounds_hash;
            self.cached_bounds_len = needed;
        }
        self.cached_bounds_revision = Some(revision);

        let pipe = self.pipeline.as_ref().expect("pipeline");
        let bg_valid = self
            .cached_bg
            .as_ref()
            .is_some_and(|(buf, _)| buf == indirect_buffer);
        if !bg_valid {
            let bind_group = device
                .wgpu_device()
                .create_bind_group(&BindGroupDescriptor {
                    label: Some("iw4_gpu_cull_bg"),
                    layout: &pipe.layout,
                    entries: &[
                        BindGroupEntry {
                            binding: 0,
                            resource: uniform_buf.as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 1,
                            resource: bounds_buf.as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 2,
                            resource: indirect_buffer.as_entire_binding(),
                        },
                    ],
                });
            self.cached_bg = Some((indirect_buffer.clone(), bind_group));
        }
        let (_, bind_group) = self.cached_bg.as_ref().expect("gpu cull bind group");

        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("iw4_gpu_frustum_cull"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&pipe.pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.dispatch_workgroups((needed as u32).div_ceil(64), 1, 1);
        self.last_dispatch = Some((revision, matrix, indirect_buffer.clone()));
    }
}
