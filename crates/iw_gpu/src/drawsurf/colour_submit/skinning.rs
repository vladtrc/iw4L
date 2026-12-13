use crate::contracts::{NativeDevice, NativeQueue};
use frame::collections::{HashMap, HashSet};
use std::num::NonZeroU64;
use std::sync::{Arc, Weak};

use crate::contracts::skinning::{
    PackedSkinJob, PackedSkinShape, SkinBatchLimits, plan_skin_batches,
};
use crate::resources::commands::CommandBatch;
use wgpu::util::{BufferInitDescriptor, DeviceExt};
use wgpu::*;

const VERTEX_BYTES: u64 = 32;
const PARAMS_BYTES: u64 = 48;
const RING_PAGES: u64 = 3;

struct SkinInstanceRing {
    buffer: Buffer,
    page_bytes: u64,
}

struct Pipeline {
    layout: BindGroupLayout,
    pipeline: ComputePipeline,
}

struct ResidentShape {
    owner: Weak<PackedSkinShape>,
    buffer: Buffer,
    last_used: u64,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Skinned {
    pub(super) jobs: usize,
    pub(super) vertices: usize,
}

#[derive(Default)]
pub(super) struct SkinGpu {
    pipeline: Option<Pipeline>,
    device: Option<NativeDevice>,
    device_generation: u64,
    shapes: HashMap<u64, ResidentShape>,
    frame: u64,
    output_bytes: u64,
    ring: Option<SkinInstanceRing>,
    instance_rows: Vec<u8>,
    retired: Vec<Buffer>,
    retired_bytes: Arc<std::sync::atomic::AtomicU64>,
    last_dispatch: Option<(Buffer, usize, u64, Skinned)>,
    last_rigid_upload: Option<(Buffer, u64)>,
}

fn hash_skin_jobs(jobs: &[PackedSkinJob]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut mix = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(0x100000001b3);
    };
    mix(jobs.len() as u64);
    for job in jobs {
        mix(job.shape.id());
        mix(u64::from(job.destination));
        for f in job.offset {
            mix(u64::from(f.to_bits()));
        }
        mix(job.bones.len() as u64);
        for bone in job.bones.iter() {
            for word in bytemuck::cast_slice::<_, u32>(std::slice::from_ref(bone)) {
                mix(u64::from(*word));
            }
        }
        mix(job.ranges.len() as u64);
        for range in job.ranges.iter() {
            mix(u64::from(range.start));
            mix(u64::from(range.count));
            mix(u64::from(range.rigid));
        }
    }
    h
}

impl SkinGpu {
    pub(super) fn device_generation(&self) -> u64 {
        self.device_generation
    }

    pub(super) fn resident_bytes(&self) -> u64 {
        self.shapes
            .values()
            .map(|shape| shape.buffer.size())
            .sum::<u64>()
            + self.ring.as_ref().map_or(0, |ring| ring.buffer.size())
            + self.output_bytes.saturating_mul(2)
            + self.retired.iter().map(|buffer| buffer.size()).sum::<u64>()
            + self
                .retired_bytes
                .load(std::sync::atomic::Ordering::Acquire)
    }

    pub(super) fn dispatch(
        &mut self,
        jobs: &[PackedSkinJob],
        output: Option<&wgpu::Buffer>,
        vertex_count: usize,
        device: &NativeDevice,
        queue: &NativeQueue,
        pending: &mut CommandBatch,
        budget: u64,
    ) -> Result<Skinned, &'static str> {
        let _prepare = perf::span!("SkinPrepare", "iw4l.render");
        if self
            .device
            .as_ref()
            .is_none_or(|previous| previous.wgpu_device() != device.wgpu_device())
        {
            let generation = self
                .device_generation
                .checked_add(1)
                .expect("skin device generation exhausted");
            *self = Self::default();
            self.device = Some(device.clone());
            self.device_generation = generation;
        }
        self.frame = self.frame.wrapping_add(1);
        let expired: Vec<u64> = self
            .shapes
            .iter()
            .filter(|(_, shape)| shape.owner.strong_count() == 0)
            .map(|(id, _)| *id)
            .collect();
        for id in expired {
            if let Some(shape) = self.shapes.remove(&id) {
                self.retired.push(shape.buffer);
            }
        }
        if jobs.is_empty() {
            self.last_dispatch = None;
            self.last_rigid_upload = None;
            return Ok(Skinned::default());
        }
        let output = output.ok_or("unsupported skin product")?;
        let (jobs, rigid) = if let Some((rigid, dynamic)) = jobs.split_last()
            && rigid.destination == 0
            && rigid.offset == [0.0; 3]
            && rigid.shape.required_bones() == 0
            && rigid.ranges.iter().all(|range| {
                let end = (range.start as usize).saturating_add(range.count as usize);
                range.rigid
                    && end <= rigid.shape.vertices().len()
                    && end as u64 * VERTEX_BYTES <= output.size()
            }) {
            (dynamic, Some(rigid))
        } else {
            (jobs, None)
        };
        if let Some(rigid) = rigid {
            let changed = self
                .last_rigid_upload
                .as_ref()
                .is_none_or(|(buffer, shape)| buffer != output || *shape != rigid.shape.id());
            if changed {
                let vertices = rigid.shape.vertices();
                for range in rigid.ranges.iter().filter(|range| range.count != 0) {
                    let start = range.start as usize;
                    let end = start + range.count as usize;
                    let rows: Vec<_> = vertices[start..end]
                        .iter()
                        .map(|vertex| vertex.packed)
                        .collect();
                    queue.write_buffer(
                        output,
                        start as u64 * VERTEX_BYTES,
                        bytemuck::cast_slice(&rows),
                    );
                }
                self.last_rigid_upload = Some((output.clone(), rigid.shape.id()));
            }
        } else {
            self.last_rigid_upload = None;
        }
        if jobs.is_empty() {
            self.last_dispatch = None;
            self.output_bytes = output.size();
            return Ok(Skinned::default());
        }
        let jobs_hash = hash_skin_jobs(jobs);
        if let Some((prev_buf, prev_verts, prev_hash, prev_skinned)) = self.last_dispatch.as_ref()
            && prev_buf == output
            && *prev_verts == vertex_count
            && *prev_hash == jobs_hash
        {
            return Ok(*prev_skinned);
        }
        self.output_bytes = output.size();
        let limits = device.limits();
        let batches = plan_skin_batches(
            jobs,
            output.size().min(vertex_count as u64 * VERTEX_BYTES),
            SkinBatchLimits {
                storage_bytes: limits.max_storage_buffer_binding_size,
                buffer_bytes: limits.max_buffer_size,
                storage_alignment: u64::from(limits.min_storage_buffer_offset_alignment),
                uniform_alignment: u64::from(limits.min_uniform_buffer_offset_alignment),
                dispatch_groups: limits.max_compute_workgroups_per_dimension,
            },
        )?;
        let needed: HashSet<u64> = batches
            .iter()
            .flat_map(|batch| batch.jobs.iter().map(|index| jobs[*index].shape.id()))
            .collect();
        let unique: HashMap<u64, &PackedSkinShape> = batches
            .iter()
            .flat_map(|batch| {
                batch
                    .jobs
                    .iter()
                    .map(|index| (jobs[*index].shape.id(), jobs[*index].shape.as_ref()))
            })
            .collect();
        let inputs = unique
            .values()
            .map(|shape| shape.vertices().len() as u64 * 64)
            .sum::<u64>();
        if batches.is_empty() {
            return Ok(Skinned::default());
        }
        let storage_alignment = u64::from(limits.min_storage_buffer_offset_alignment).max(4);
        let uniform_alignment = u64::from(limits.min_uniform_buffer_offset_alignment).max(4);
        let alignment = storage_alignment.max(uniform_alignment);
        let mut cursor = 0u64;
        let layouts: Vec<_> = batches
            .iter()
            .map(|batch| {
                let bones = cursor.next_multiple_of(storage_alignment);
                let params = (bones + batch.palette_bytes).next_multiple_of(uniform_alignment);
                cursor = params + batch.parameter_bytes;
                (bones, params)
            })
            .collect();
        let page_bytes = cursor.max(1).next_multiple_of(alignment);
        let required_page = page_bytes
            .max(64 * 1024)
            .next_power_of_two()
            .next_multiple_of(alignment);
        let ring_alloc = if self
            .ring
            .as_ref()
            .is_some_and(|ring| ring.page_bytes >= page_bytes)
        {
            0
        } else {
            required_page
                .checked_mul(RING_PAGES)
                .ok_or("skin ring size overflow")?
        };
        if ring_alloc > limits.max_buffer_size {
            return Err("skin ring exceeds buffer limit");
        }
        if inputs
            .saturating_add(ring_alloc)
            .saturating_add(output.size().saturating_mul(2))
            > budget
        {
            return Err("skin residency budget exhausted");
        }
        while self
            .resident_bytes()
            .saturating_add(inputs)
            .saturating_add(ring_alloc)
            > budget
        {
            let cold = self
                .shapes
                .iter()
                .filter(|(id, _)| !needed.contains(*id))
                .min_by_key(|(_, shape)| shape.last_used)
                .map(|(id, _)| *id);
            let Some(cold) = cold else {
                break;
            };
            if let Some(shape) = self.shapes.remove(&cold) {
                self.retired.push(shape.buffer);
            }
        }
        let additional = unique
            .iter()
            .filter(|(id, _)| !self.shapes.contains_key(*id))
            .map(|(_, shape)| shape.vertices().len() as u64 * 64)
            .sum::<u64>();
        if self
            .resident_bytes()
            .saturating_add(additional)
            .saturating_add(ring_alloc)
            > budget
        {
            return Err("skin residency budget exhausted");
        }
        for (id, shape) in unique {
            let resident = self.shapes.entry(id).or_insert_with(|| ResidentShape {
                owner: Arc::downgrade(
                    &jobs
                        .iter()
                        .find(|job| job.shape.id() == id)
                        .expect("shape owner")
                        .shape,
                ),
                buffer: device.create_buffer_init(&BufferInitDescriptor {
                    label: Some("packed_skin_shape"),
                    contents: bytemuck::cast_slice(shape.vertices()),
                    usage: BufferUsages::STORAGE,
                }),
                last_used: self.frame,
            });
            resident.last_used = self.frame;
        }
        if ring_alloc != 0 {
            let buffer = device.create_buffer(&BufferDescriptor {
                label: Some("skin_instance_ring"),
                size: ring_alloc,
                usage: BufferUsages::STORAGE | BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            if let Some(old) = self.ring.replace(SkinInstanceRing {
                buffer,
                page_bytes: required_page,
            }) {
                self.retired.push(old.buffer);
            }
        }
        let ring = self.ring.as_ref().expect("skin instance ring");
        let page_offset = (self.frame % RING_PAGES) * ring.page_bytes;
        self.instance_rows.clear();
        self.instance_rows.resize(page_bytes as usize, 0);
        let stride =
            PARAMS_BYTES.next_multiple_of(u64::from(limits.min_uniform_buffer_offset_alignment));
        let pipeline = self.pipeline.get_or_insert_with(|| make_pipeline(device));
        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
            label: Some("packed_skin"),
        });
        let mut skinned = Skinned::default();
        for (batch, (bones_offset, params_offset)) in batches.into_iter().zip(layouts) {
            let mut bone_cursor = bones_offset as usize;
            let mut param_cursor = params_offset as usize;
            for &index in &batch.jobs {
                let job = &jobs[index];
                let base = ((bone_cursor - bones_offset as usize) / 64) as u32;
                let bone_bytes: &[u8] = bytemuck::cast_slice(&job.bones);
                self.instance_rows[bone_cursor..bone_cursor + bone_bytes.len()]
                    .copy_from_slice(bone_bytes);
                bone_cursor += bone_bytes.len();
                for range in job.ranges.iter().filter(|range| range.count != 0) {
                    let destination = (u64::from(job.destination) + u64::from(range.start))
                        .checked_sub(batch.output_offset / VERTEX_BYTES)
                        .and_then(|value| u32::try_from(value).ok())
                        .ok_or("invalid skin range")?;
                    let params = [
                        destination,
                        range.count,
                        base,
                        range.start,
                        job.offset[0].to_bits(),
                        job.offset[1].to_bits(),
                        job.offset[2].to_bits(),
                        0,
                        u32::from(range.rigid),
                        0,
                        0,
                        0,
                    ];
                    self.instance_rows[param_cursor..param_cursor + PARAMS_BYTES as usize]
                        .copy_from_slice(bytemuck::cast_slice(&params));
                    param_cursor += stride as usize;
                }
            }
            let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
                label: Some("packed_skin"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline.pipeline);
            let mut slot = 0_u64;
            for index in batch.jobs {
                let job = &jobs[index];
                let shape = &self.shapes[&job.shape.id()];
                let binding = device.create_bind_group(&BindGroupDescriptor {
                    label: Some("packed_skin"),
                    layout: &pipeline.layout,
                    entries: &[
                        BindGroupEntry {
                            binding: 0,
                            resource: shape.buffer.as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 1,
                            resource: BindingResource::Buffer(BufferBinding {
                                buffer: &ring.buffer,
                                offset: page_offset + bones_offset,
                                size: NonZeroU64::new(batch.palette_bytes),
                            }),
                        },
                        BindGroupEntry {
                            binding: 2,
                            resource: BindingResource::Buffer(BufferBinding {
                                buffer: &ring.buffer,
                                offset: page_offset + params_offset,
                                size: NonZeroU64::new(PARAMS_BYTES),
                            }),
                        },
                        BindGroupEntry {
                            binding: 3,
                            resource: BindingResource::Buffer(BufferBinding {
                                buffer: output,
                                offset: batch.output_offset,
                                size: NonZeroU64::new(batch.output_bytes),
                            }),
                        },
                    ],
                });
                for range in job.ranges.iter().filter(|range| range.count != 0) {
                    pass.set_bind_group(0, &binding, &[(slot * stride) as u32]);
                    pass.dispatch_workgroups(range.count.div_ceil(64), 1, 1);
                    slot += 1;
                    skinned.vertices += range.count as usize;
                }
                skinned.jobs += 1;
            }
            drop(pass);
        }
        queue.write_buffer(&ring.buffer, page_offset, &self.instance_rows);
        // Command buffers own the referenced pages through GPU execution.
        pending.push_buffer(encoder.finish());
        self.last_dispatch = Some((output.clone(), vertex_count, jobs_hash, skinned));
        Ok(skinned)
    }
}

pub(super) fn retire_submitted_buffers(skin: &mut SkinGpu, queue: &NativeQueue) {
    let retired = std::mem::take(&mut skin.retired);
    if retired.is_empty() {
        return;
    }
    let bytes = retired.iter().map(|buffer| buffer.size()).sum::<u64>();
    let pending = Arc::clone(&skin.retired_bytes);
    pending.fetch_add(bytes, std::sync::atomic::Ordering::AcqRel);
    queue.on_submitted_work_done(move || {
        drop(retired);
        pending.fetch_sub(bytes, std::sync::atomic::Ordering::AcqRel);
    });
}

fn make_pipeline(device: &NativeDevice) -> Pipeline {
    let storage = |binding, read_only| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::COMPUTE,
        ty: BindingType::Buffer {
            ty: BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("packed_skin"),
        entries: &[
            storage(0, true),
            storage(1, true),
            BindGroupLayoutEntry {
                binding: 2,
                visibility: ShaderStages::COMPUTE,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: NonZeroU64::new(PARAMS_BYTES),
                },
                count: None,
            },
            storage(3, false),
        ],
    });
    let module = device.create_shader_module(ShaderModuleDescriptor {
        label: Some("packed_skin"),
        source: ShaderSource::Wgsl(include_str!("skinning.wgsl").into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: Some("packed_skin"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_compute_pipeline(&ComputePipelineDescriptor {
        label: Some("packed_skin"),
        layout: Some(&pipeline_layout),
        module: &module,
        entry_point: Some("skin_main"),
        compilation_options: Default::default(),
        cache: None,
    });
    Pipeline { layout, pipeline }
}
