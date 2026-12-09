use super::PreparedExactDraw;
use super::indirect::{ExactIndirectDraws, IndirectBatch};
use crate::contracts::{NativeDevice, NativeQueue};
use glam::Mat4;
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingType, Buffer, BufferBindingType, BufferDescriptor, BufferUsages,
    CommandEncoder, ComputePassDescriptor, ComputePipeline, ComputePipelineDescriptor,
    PipelineLayoutDescriptor, ShaderModuleDescriptor, ShaderSource, ShaderStages,
};

const COMPACT: &str = r#"
struct Draw {
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
}
struct DrawGroup { first: u32, count: u32 }
struct Params { group_count: u32, pad0: u32, pad1: u32, pad2: u32 }
@group(0) @binding(0) var<storage, read> source: array<Draw>;
@group(0) @binding(1) var<storage, read> groups: array<DrawGroup>;
@group(0) @binding(2) var<storage, read_write> compacted: array<Draw>;
@group(0) @binding(3) var<storage, read_write> counts: array<u32>;
@group(0) @binding(4) var<uniform> params: Params;

@compute @workgroup_size(64)
fn compact(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= params.group_count { return; }
    let group = groups[gid.x];
    var n = 0u;
    for (var i = 0u; i < group.count; i += 1u) {
        let draw = source[group.first + i];
        if draw.instance_count != 0u && draw.index_count != 0u {
            compacted[group.first + n] = draw;
            n += 1u;
        }
    }
    counts[group.first] = n;
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
struct Group {
    first: u32,
    count: u32,
}

fn same_group(a: &PreparedExactDraw, b: &PreparedExactDraw, distinct_srgb: bool) -> bool {
    a.pipeline == b.pipeline
        && a.tess == b.tess
        && a.portal_tag == b.portal_tag
        && a.texture_chunk == b.texture_chunk
        && a.depth_min == b.depth_min
        && a.depth_max == b.depth_max
        && a.after_scene_resolve == b.after_scene_resolve
        && (!distinct_srgb || a.state.srgb_write_enable() == b.state.srgb_write_enable())
        && a.slice_clip.as_deref() == b.slice_clip.as_deref()
}

fn groups(draws: &[PreparedExactDraw], distinct_srgb: bool, rows: &mut Vec<Group>) {
    rows.clear();
    let mut previous: Option<&PreparedExactDraw> = None;
    for draw in draws {
        let Some(slot) = draw.indirect_arg.filter(|_| draw.count != 0) else {
            previous = None;
            continue;
        };
        if let Some(group) = rows.last_mut()
            && previous.is_some_and(|prev| same_group(prev, draw, distinct_srgb))
            && group.first + group.count == slot
        {
            group.count += 1;
        } else {
            rows.push(Group {
                first: slot,
                count: 1,
            });
        }
        previous = Some(draw);
    }
}

#[derive(Clone, Copy)]
pub(super) struct CompactedIndirect<'a> {
    args: &'a Buffer,
    counts: &'a Buffer,
    groups: &'a [Group],
}

impl CompactedIndirect<'_> {
    pub(super) fn issue(&self, pass: &mut wgpu::RenderPass<'_>, batch: IndirectBatch) -> bool {
        let Ok(index) = self
            .groups
            .binary_search_by_key(&batch.first(), |group| group.first)
        else {
            return false;
        };
        if self.groups[index].count != batch.count() {
            return false;
        }
        pass.multi_draw_indexed_indirect_count(
            self.args,
            ExactIndirectDraws::byte_offset(batch.first()),
            self.counts,
            u64::from(batch.first()) * 4,
            batch.count(),
        );
        true
    }
}

struct Resources {
    layout: BindGroupLayout,
    pipeline: ComputePipeline,
    params: Buffer,
}

#[derive(Default)]
pub(super) struct GpuIndirectCompactor {
    device: Option<NativeDevice>,
    resources: Option<Resources>,
    group_rows: Vec<Group>,
    group_scratch: Vec<Group>,
    groups: Option<Buffer>,
    args: Option<Buffer>,
    counts: Option<Buffer>,
    capacity: usize,
    group_capacity: usize,
    bind: Option<(Buffer, BindGroup)>,
    revision: Option<u64>,
    last: Option<(u64, [u32; 16], Buffer)>,
}

fn buffer(device: &wgpu::Device, label: &'static str, size: u64, usage: BufferUsages) -> Buffer {
    device.create_buffer(&BufferDescriptor {
        label: Some(label),
        size,
        usage,
        mapped_at_creation: false,
    })
}

impl GpuIndirectCompactor {
    fn ensure(&mut self, device: &NativeDevice) {
        if self
            .device
            .as_ref()
            .is_some_and(|old| old.wgpu_device() == device.wgpu_device())
        {
            return;
        }
        *self = Self::default();
        let dev = device.wgpu_device();
        let entries = std::array::from_fn::<_, 5, _>(|index| BindGroupLayoutEntry {
            binding: index as u32,
            visibility: ShaderStages::COMPUTE,
            ty: BindingType::Buffer {
                ty: if index == 4 {
                    BufferBindingType::Uniform
                } else {
                    BufferBindingType::Storage {
                        read_only: index <= 1,
                    }
                },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
        let layout = dev.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("retained_indirect_compact"),
            entries: &entries,
        });
        let module = dev.create_shader_module(ShaderModuleDescriptor {
            label: Some("retained_indirect_compact"),
            source: ShaderSource::Wgsl(COMPACT.into()),
        });
        let pipeline_layout = dev.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("retained_indirect_compact"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = dev.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some("retained_indirect_compact"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("compact"),
            compilation_options: Default::default(),
            cache: None,
        });
        let params = buffer(
            dev,
            "retained_indirect_params",
            16,
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        self.resources = Some(Resources {
            layout,
            pipeline,
            params,
        });
        self.device = Some(device.clone());
    }

    pub(super) fn dispatch(
        &mut self,
        draws: &[PreparedExactDraw],
        revision: u64,
        distinct_srgb: bool,
        source: &Buffer,
        clip: Mat4,
        device: &NativeDevice,
        queue: &NativeQueue,
        encoder: &mut CommandEncoder,
    ) -> bool {
        if draws.is_empty() {
            return false;
        }
        self.ensure(device);
        let matrix = clip.to_cols_array().map(f32::to_bits);
        if self
            .last
            .as_ref()
            .is_some_and(|(old, view, src)| *old == revision && *view == matrix && src == source)
        {
            return true;
        }
        let dev = device.wgpu_device();
        let mut groups_changed = false;
        if self.revision != Some(revision) {
            groups(draws, distinct_srgb, &mut self.group_scratch);
            groups_changed = self.group_rows != self.group_scratch;
            if groups_changed {
                std::mem::swap(&mut self.group_rows, &mut self.group_scratch);
            }
            if self.revision.is_none() {
                diag::info!(
                    World,
                    "retained indirect count: {} groups, {} candidate draws",
                    self.group_rows.len(),
                    draws.len()
                );
            }
            self.revision = Some(revision);
        }
        if self.group_rows.is_empty() {
            return false;
        }
        let n = draws.len();
        if n > self.capacity {
            self.capacity = n.next_power_of_two();
            let usage = BufferUsages::INDIRECT | BufferUsages::STORAGE;
            self.args = Some(buffer(
                dev,
                "retained_indirect_args",
                self.capacity as u64 * 20,
                usage,
            ));
            self.counts = Some(buffer(
                dev,
                "retained_indirect_counts",
                self.capacity as u64 * 4,
                usage,
            ));
            self.bind = None;
        }
        let mut upload_groups = groups_changed;
        if self.group_rows.len() > self.group_capacity {
            self.group_capacity = self.group_rows.len().next_power_of_two();
            self.groups = Some(buffer(
                dev,
                "retained_indirect_groups",
                self.group_capacity as u64 * 8,
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            ));
            self.bind = None;
            upload_groups = true;
        }
        let resources = self.resources.as_ref().expect("compaction pipeline");
        let rows = self.groups.as_ref().expect("compaction groups");
        if upload_groups {
            queue.write_buffer(rows, 0, bytemuck::cast_slice(&self.group_rows));
            queue.write_buffer(
                &resources.params,
                0,
                bytemuck::cast_slice(&[self.group_rows.len() as u32, 0, 0, 0]),
            );
        }
        if self.bind.as_ref().is_none_or(|(old, _)| old != source) {
            let args = self.args.as_ref().expect("compacted args");
            let counts = self.counts.as_ref().expect("compacted counts");
            let buffers = [source, rows, args, counts, &resources.params];
            let entries = std::array::from_fn::<_, 5, _>(|index| BindGroupEntry {
                binding: index as u32,
                resource: buffers[index].as_entire_binding(),
            });
            let bind = dev.create_bind_group(&BindGroupDescriptor {
                label: Some("retained_indirect_compact"),
                layout: &resources.layout,
                entries: &entries,
            });
            self.bind = Some((source.clone(), bind));
        }
        let (_, bind) = self.bind.as_ref().expect("compaction bindings");
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("retained_indirect_compact"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&resources.pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.dispatch_workgroups((self.group_rows.len() as u32).div_ceil(64), 1, 1);
        self.last = Some((revision, matrix, source.clone()));
        true
    }

    pub(super) fn invalidate(&mut self) {
        self.last = None;
    }

    pub(super) fn view(&self) -> Option<CompactedIndirect<'_>> {
        Some(CompactedIndirect {
            args: self.args.as_ref()?,
            counts: self.counts.as_ref()?,
            groups: &self.group_rows,
        })
    }
}
