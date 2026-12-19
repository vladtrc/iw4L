//! Resident static-model placement baking. The source mesh remains in its
//! original GPU buffers; only the placement matrix and ranges cross the CPU.
use crate::contracts::NativeDevice;
use frame::collections::HashMap;
use glam::Mat4;
use std::sync::Arc;
use wgpu::util::{BufferInitDescriptor, DeviceExt};
use wgpu::*;

use super::{ExtractedColourRefs, GpuSubmitRefusal};

const WGSL: &str = r#"
struct Job {
    matrix: mat4x4<f32>,
    fixed0: vec4<i32>,
    fixed1: vec4<i32>,
    fixed2: vec4<i32>,
    src: vec4<u32>,
    dst: vec4<u32>,
}
@group(0) @binding(0) var<storage, read> jobs: array<Job>;
@group(0) @binding(1) var<storage, read> src_vertices: array<u32>;
@group(0) @binding(2) var<storage, read> src_indices: array<u32>;
@group(0) @binding(3) var<storage, read> src_lighting: array<u32>;
@group(0) @binding(4) var<storage, read_write> dst_vertices: array<u32>;
@group(0) @binding(5) var<storage, read_write> dst_indices: array<u32>;
@group(0) @binding(6) var<storage, read_write> dst_lighting: array<u32>;

fn packed_unit(job: Job, packed: u32) -> u32 {
    let scale = i32(packed >> 24u) + 192;
    let v = (vec3<i32>(i32(packed & 255u), i32((packed >> 8u) & 255u),
        i32((packed >> 16u) & 255u)) - vec3<i32>(127)) * scale;
    let out = (job.fixed0.xyz * v.x + job.fixed1.xyz * v.y +
        job.fixed2.xyz * v.z + vec3<i32>(0x3fc00000)) >> vec3<u32>(23u);
    let u = vec3<u32>(out) & vec3<u32>(255u);
    return u.x | (u.y << 8u) | (u.z << 16u) | (64u << 24u);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let job = jobs[id.y];
    let i = id.x;
    if i < job.src.y {
        let src = (job.src.x + i) * 8u;
        let dst = (job.dst.x + i) * 8u;
        let x = bitcast<f32>(src_vertices[src]);
        let y = bitcast<f32>(src_vertices[src + 1u]);
        let z = bitcast<f32>(src_vertices[src + 2u]);
        let p = job.matrix[0].xyz * x + job.matrix[1].xyz * y +
            job.matrix[2].xyz * z + job.matrix[3].xyz;
        dst_vertices[dst] = bitcast<u32>(p.x);
        dst_vertices[dst + 1u] = bitcast<u32>(p.y);
        dst_vertices[dst + 2u] = bitcast<u32>(p.z);
        dst_vertices[dst + 3u] = packed_unit(job, src_vertices[src + 3u]);
        dst_vertices[dst + 4u] = src_vertices[src + 4u];
        dst_vertices[dst + 5u] = src_vertices[src + 5u];
        dst_vertices[dst + 6u] = packed_unit(job, src_vertices[src + 6u]);
        dst_vertices[dst + 7u] = packed_unit(job, src_vertices[src + 7u]);
        if job.dst.z != 0u {
            dst_lighting[job.dst.x + i] = src_lighting[job.src.x + i];
        } else {
            dst_lighting[job.dst.x + i] = 0xff2d2d2du;
        }
    }
    if i < job.src.w {
        dst_indices[job.dst.y + i] = src_indices[job.src.z + i] - job.src.x + job.dst.x;
    }
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Job {
    matrix: [[f32; 4]; 4],
    fixed: [[i32; 4]; 3],
    src: [u32; 4],
    dst: [u32; 4],
}

#[derive(Default)]
pub(super) struct SmodelSkinnedTess {
    spans: HashMap<(u32, u32), (Mat4, (u32, u32))>,
    geometry: Option<Arc<super::ExtractedStaticGeometry>>,
    pending: Vec<Job>,
    vertex: Option<Buffer>,
    vertex_lighting_buffer: Option<Buffer>,
    index: Option<Buffer>,
    verts: u32,
    indices: u32,
    baked_verts: u32,
    baked_indices: u32,
    pipeline: Option<ComputePipeline>,
    neutral: Option<Buffer>,
}

impl SmodelSkinnedTess {
    pub(super) fn append_draw(
        &mut self,
        extracted: ExtractedColourRefs<'_>,
        placement: u32,
        surface: u32,
        world_from_local: Mat4,
    ) -> Result<(u32, u32), GpuSubmitRefusal> {
        let geometry = &extracted.world.static_geometry;
        if !self
            .geometry
            .as_ref()
            .is_some_and(|kept| Arc::ptr_eq(kept, geometry))
        {
            self.spans.clear();
            self.pending.clear();
            self.verts = 0;
            self.indices = 0;
            self.baked_verts = 0;
            self.baked_indices = 0;
            self.vertex = None;
            self.index = None;
            self.vertex_lighting_buffer = None;
            self.geometry = Some(geometry.clone());
        }
        if let Some(&(matrix, span)) = self.spans.get(&(placement, surface))
            && matrix == world_from_local
        {
            return Ok(span);
        }
        let missing = || GpuSubmitRefusal::SmodelSkinnedDestMissing { placement };
        let &(packed_off, packed_n) = geometry
            .smodel_surface_verts
            .get(surface as usize)
            .ok_or(GpuSubmitRefusal::MissingSmodelRange { surface })?;
        let &(index_start, index_count) = geometry
            .smodel_surface_ranges
            .get(surface as usize)
            .ok_or(GpuSubmitRefusal::MissingSmodelRange { surface })?;
        if packed_n == 0 || index_count == 0 {
            return Err(GpuSubmitRefusal::EmptySmodelIndexRange { surface });
        }
        let packed_end = packed_off.checked_add(packed_n).ok_or_else(missing)?;
        let index_end = index_start.checked_add(index_count).ok_or_else(missing)?;
        if packed_end as usize > geometry.smodel_vertices.len()
            || geometry
                .smodel_indices
                .get(index_start as usize..index_end as usize)
                .is_none_or(|indices| {
                    indices
                        .iter()
                        .any(|&index| index < packed_off || index >= packed_end)
                })
        {
            return Err(missing());
        }
        let new_verts = self.verts.checked_add(packed_n).ok_or_else(missing)?;
        let new_indices = self.indices.checked_add(index_count).ok_or_else(missing)?;
        let matrix = world_from_local.to_cols_array_2d();
        let fixed = std::array::from_fn(|column| {
            std::array::from_fn(|row| {
                if row == 3 {
                    0
                } else {
                    (matrix[column][row] * 32768.0).round() as i32
                }
            })
        });
        self.pending.push(Job {
            matrix,
            fixed,
            src: [packed_off, packed_n, index_start, index_count],
            dst: [self.verts, self.indices, 0, 0],
        });
        let span = (self.indices, index_count);
        self.verts = new_verts;
        self.indices = new_indices;
        self.spans
            .insert((placement, surface), (world_from_local, span));
        Ok(span)
    }

    pub(super) fn upload(
        &mut self,
        device: &NativeDevice,
        encoder: &mut CommandEncoder,
        source_vertex: Option<&Buffer>,
        source_index: Option<&Buffer>,
        source_lighting: Option<&Buffer>,
    ) {
        if self.pending.is_empty() {
            return;
        }
        let (Some(source_vertex), Some(source_index)) = (source_vertex, source_index) else {
            return;
        };
        let dev = device.wgpu_device();
        let grow = |slot: &mut Option<Buffer>,
                    total: u32,
                    baked: u32,
                    stride: u64,
                    usage: BufferUsages,
                    label: &'static str,
                    encoder: &mut CommandEncoder| {
            let needed = u64::from(total) * stride;
            if slot.as_ref().is_some_and(|buffer| buffer.size() >= needed) {
                return;
            }
            let buffer = dev.create_buffer(&BufferDescriptor {
                label: Some(label),
                size: needed.next_power_of_two().max(256),
                usage: usage
                    | BufferUsages::STORAGE
                    | BufferUsages::COPY_SRC
                    | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            if let Some(old) = slot.as_ref()
                && baked != 0
            {
                encoder.copy_buffer_to_buffer(old, 0, &buffer, 0, u64::from(baked) * stride);
            }
            *slot = Some(buffer);
        };
        grow(
            &mut self.vertex,
            self.verts,
            self.baked_verts,
            32,
            BufferUsages::VERTEX,
            "static model baked vertices",
            encoder,
        );
        grow(
            &mut self.vertex_lighting_buffer,
            self.verts,
            self.baked_verts,
            4,
            BufferUsages::VERTEX,
            "static model baked lighting",
            encoder,
        );
        grow(
            &mut self.index,
            self.indices,
            self.baked_indices,
            4,
            BufferUsages::INDEX,
            "static model baked indices",
            encoder,
        );
        if self.pipeline.is_none() {
            diag::info!(
                World,
                "resident static placement compute: {} jobs, {} vertices, {} indices",
                self.pending.len(),
                self.verts,
                self.indices
            );
        }
        let pipeline = self.pipeline.get_or_insert_with(|| {
            let shader = dev.create_shader_module(ShaderModuleDescriptor {
                label: Some("static model placement WGSL"),
                source: ShaderSource::Wgsl(WGSL.into()),
            });
            dev.create_compute_pipeline(&ComputePipelineDescriptor {
                label: Some("static model placement"),
                layout: None,
                module: &shader,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let neutral = self.neutral.get_or_insert_with(|| {
            dev.create_buffer_init(&BufferInitDescriptor {
                label: Some("static model neutral lighting"),
                contents: &[45, 45, 45, 255],
                usage: BufferUsages::STORAGE,
            })
        });
        for job in &mut self.pending {
            job.dst[2] = u32::from(source_lighting.is_some());
        }
        let max_jobs = device.limits().max_compute_workgroups_per_dimension as usize;
        for jobs in self.pending.chunks(max_jobs.max(1)) {
            let job_buffer = dev.create_buffer_init(&BufferInitDescriptor {
                label: Some("static model placement jobs"),
                contents: bytemuck::cast_slice(jobs),
                usage: BufferUsages::STORAGE,
            });
            let buffers = [
                &job_buffer,
                source_vertex,
                source_index,
                source_lighting.unwrap_or(neutral),
                self.vertex.as_ref().unwrap(),
                self.index.as_ref().unwrap(),
                self.vertex_lighting_buffer.as_ref().unwrap(),
            ];
            let entries: Vec<_> = buffers
                .iter()
                .enumerate()
                .map(|(binding, buffer)| BindGroupEntry {
                    binding: binding as u32,
                    resource: buffer.as_entire_binding(),
                })
                .collect();
            let group = dev.create_bind_group(&BindGroupDescriptor {
                label: Some("static model placement resources"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            let max_count = jobs
                .iter()
                .map(|job| job.src[1].max(job.src[3]))
                .max()
                .unwrap();
            let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
                label: Some("static model placement bake"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(max_count.div_ceil(64), jobs.len() as u32, 1);
        }
        self.pending.clear();
        self.baked_verts = self.verts;
        self.baked_indices = self.indices;
    }

    pub(super) fn vertex_buffer(&self) -> Option<&Buffer> {
        self.vertex.as_ref()
    }
    pub(super) fn vertex_lighting_buffer(&self) -> Option<&Buffer> {
        self.vertex_lighting_buffer.as_ref()
    }
    pub(super) fn index_buffer(&self) -> Option<&Buffer> {
        self.index.as_ref()
    }
}
