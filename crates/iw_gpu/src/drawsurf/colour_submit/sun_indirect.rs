use super::{PreparedExactDraw, gpu_cull::extract_frustum_planes};
use glam::Mat4;
use render_frame::NativeDevice;
use wgpu::util::{BufferInitDescriptor, DeviceExt};
use wgpu::*;

const WGSL: &str = r#"
struct Params {
    planes: array<vec4<f32>, 12>,
    count: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
}
struct Row {
    lo: vec4<f32>,
    hi: vec4<f32>,
    draw: vec4<u32>,
}
struct Indirect {
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
}
@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> rows: array<Row>;
@group(0) @binding(2) var<storage, read_write> commands: array<Indirect>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= params.count) { return; }
    let row = rows[id.x];
    var visible = row.draw.y != 0u;
    if (row.hi.w > 0.0) {
        for (var i = 0u; i < 6u; i++) {
            let p = params.planes[row.draw.w * 6u + i];
            let corner = select(row.lo.xyz, row.hi.xyz, p.xyz >= vec3<f32>(0.0));
            if (dot(p.xyz, corner) + p.w < -1.0) { visible = false; }
        }
    }
    commands[id.x] = Indirect(row.draw.y, select(0u, 1u, visible), row.draw.x, 0, row.draw.z);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Row {
    lo: [f32; 4],
    hi: [f32; 4],
    draw: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    planes: [[f32; 4]; 12],
    count: u32,
    pad: [u32; 3],
}

struct Pipeline {
    layout: BindGroupLayout,
    pipeline: ComputePipeline,
    uniform: Buffer,
}

#[derive(Default)]
pub(super) struct SunIndirect {
    pipeline: Option<Pipeline>,
    rows: Option<Buffer>,
    commands: Option<Buffer>,
    bind: Option<BindGroup>,
    capacity: usize,
    count: usize,
    key: Option<[u64; 3]>,
    offsets: [u32; 2],
    printed: bool,
}

pub(super) struct SunDrawList<'a> {
    pub(super) world: &'a [PreparedExactDraw],
    pub(super) smodel: &'a [PreparedExactDraw],
    pub(super) revision: u64,
    pub(super) clip: Mat4,
}

pub(super) struct SunIndirectViews<'a> {
    pub(super) buffer: &'a Buffer,
    pub(super) offsets: [u32; 2],
}

impl SunIndirect {
    pub(super) fn dispatch<'a>(
        &'a mut self,
        lists: [Option<SunDrawList<'_>>; 2],
        generation: u64,
        device: &NativeDevice,
        encoder: &mut CommandEncoder,
    ) -> Option<SunIndirectViews<'a>> {
        if !std::env::var("IW4L_GPU_SUN_CULL").is_ok_and(|value| value == "1")
            || !device
                .features()
                .contains(Features::INDIRECT_FIRST_INSTANCE)
        {
            return None;
        }
        if lists.iter().all(Option::is_none) {
            return None;
        }
        let key = [
            generation,
            lists[0].as_ref().map_or(0, |list| list.revision),
            lists[1].as_ref().map_or(0, |list| list.revision),
        ];
        let mut planes = [[0.0; 4]; 12];
        for (partition, list) in lists.iter().enumerate() {
            if let Some(list) = list {
                planes[partition * 6..partition * 6 + 6]
                    .copy_from_slice(&extract_frustum_planes(list.clip));
            }
        }
        if self.key != Some(key) {
            let mut rows = Vec::new();
            let mut offsets = [0; 2];
            let mut bounded = 0usize;
            for (partition, list) in lists.iter().enumerate() {
                offsets[partition] = u32::try_from(rows.len()).ok()?;
                if let Some(list) = list {
                    for draw in list.world.iter().chain(list.smodel) {
                        let (lo, hi) = if let Some((lo, hi)) = draw.cull_bounds {
                            bounded += 1;
                            // Keep caster animation and numerical edge uncertainty conservative.
                            (
                                [lo[0] - 16.0, lo[1] - 16.0, lo[2] - 16.0, 0.0],
                                [hi[0] + 16.0, hi[1] + 16.0, hi[2] + 16.0, 1.0],
                            )
                        } else {
                            ([0.0; 4], [0.0; 4])
                        };
                        rows.push(Row {
                            lo,
                            hi,
                            draw: [
                                draw.start,
                                draw.count,
                                draw.constant_base?,
                                partition as u32,
                            ],
                        });
                    }
                }
            }
            if rows.is_empty() {
                return None;
            }
            let cap = rows.len().max(128).next_power_of_two();
            let limit = device.limits().max_storage_buffer_binding_size;
            if cap as u64 * std::mem::size_of::<Row>() as u64 > limit {
                return None;
            }
            if self.capacity < cap || self.rows.is_none() {
                self.capacity = cap;
                self.rows = Some(device.create_buffer(&BufferDescriptor {
                    label: Some("sun_cull_rows"),
                    size: cap as u64 * std::mem::size_of::<Row>() as u64,
                    usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
                self.commands = Some(device.create_buffer(&BufferDescriptor {
                    label: Some("sun_indirect_commands"),
                    size: cap as u64 * 20,
                    usage: BufferUsages::STORAGE | BufferUsages::INDIRECT | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
                self.bind = None;
            }
            let input = device.create_buffer_init(&BufferInitDescriptor {
                label: Some("sun_cull_rows_upload"),
                contents: bytemuck::cast_slice(&rows),
                usage: BufferUsages::COPY_SRC,
            });
            encoder.copy_buffer_to_buffer(&input, 0, self.rows.as_ref()?, 0, input.size());
            self.offsets = offsets;
            self.count = rows.len();
            self.key = Some(key);
            if !self.printed {
                diag::info!(
                    World,
                    "sun GPU cull: {} resident draws ({} bounded), two cascade lanes",
                    rows.len(),
                    bounded
                );
                self.printed = true;
            }
        }
        let pipeline = self.pipeline.get_or_insert_with(|| make_pipeline(device));
        let uniform = Params {
            planes,
            count: self.count as u32,
            pad: [0; 3],
        };
        let input = device.create_buffer_init(&BufferInitDescriptor {
            label: Some("sun_cull_params_upload"),
            contents: bytemuck::bytes_of(&uniform),
            usage: BufferUsages::COPY_SRC,
        });
        encoder.copy_buffer_to_buffer(&input, 0, &pipeline.uniform, 0, input.size());
        if self.bind.is_none() {
            self.bind = Some(device.create_bind_group(&BindGroupDescriptor {
                label: Some("sun_cull_bind"),
                layout: &pipeline.layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: pipeline.uniform.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: self.rows.as_ref()?.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: self.commands.as_ref()?.as_entire_binding(),
                    },
                ],
            }));
        }
        {
            let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
                label: Some("sun_cull_cascades"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline.pipeline);
            pass.set_bind_group(0, self.bind.as_ref()?, &[]);
            pass.dispatch_workgroups((self.count as u32).div_ceil(64), 1, 1);
        }
        Some(SunIndirectViews {
            buffer: self.commands.as_ref()?,
            offsets: self.offsets,
        })
    }
}

fn make_pipeline(device: &NativeDevice) -> Pipeline {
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
        label: Some("sun_cull_layout"),
        entries: &[
            entry(0, BufferBindingType::Uniform),
            entry(1, BufferBindingType::Storage { read_only: true }),
            entry(2, BufferBindingType::Storage { read_only: false }),
        ],
    });
    let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: Some("sun_cull_pipeline_layout"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let shader = device.create_shader_module(ShaderModuleDescriptor {
        label: Some("sun_cull_cascades"),
        source: ShaderSource::Wgsl(WGSL.into()),
    });
    let pipeline = device.create_compute_pipeline(&ComputePipelineDescriptor {
        label: Some("sun_cull_cascades"),
        layout: Some(&pipeline_layout),
        module: &shader,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let uniform = device.create_buffer(&BufferDescriptor {
        label: Some("sun_cull_params"),
        size: std::mem::size_of::<Params>() as u64,
        usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    Pipeline {
        layout,
        pipeline,
        uniform,
    }
}
