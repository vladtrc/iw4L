//! Resident constant spans are seeded once; this compute pass writes only
//! the referenced code rows from a compact, shared numeric value table.
use crate::contracts::{NativeDevice, NativeQueue};
use frame::collections::HashMap;
use std::sync::Arc;
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingType, Buffer, BufferBindingType, BufferDescriptor, BufferUsages,
    CommandEncoder, ComputePassDescriptor, ComputePipeline, ComputePipelineDescriptor,
    PipelineLayoutDescriptor, ShaderModuleDescriptor, ShaderSource, ShaderStages,
};

const WGSL: &str = r#"
struct Params { count: u32, pad0: u32, pad1: u32, pad2: u32 }
struct Patch { destination: u32, source: u32 }
@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> patches: array<Patch>;
@group(0) @binding(2) var<storage, read> values: array<vec4<u32>>;
@group(0) @binding(3) var<storage, read_write> arena: array<vec4<u32>>;

@compute @workgroup_size(64)
fn patch_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= params.count { return; }
    let job = patches[gid.x];
    let destination = job.destination;
    if destination < arrayLength(&arena) && job.source < arrayLength(&values) {
        arena[destination] = values[job.source];
    }
}
"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ConstantSourceKey {
    pub owner: u64,
    pub index: u16,
    pub row: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum ConstantValueSource {
    Direct(ConstantSourceKey),
    MaterialColor { owner: u64, rows: Arc<[u16]> },
}

#[derive(Default)]
pub(super) struct ConstantPatchBatch {
    commands: Vec<[u32; 2]>,
    sources: Vec<ConstantValueSource>,
    values: Vec<[u32; 4]>,
    indices: HashMap<ConstantValueSource, u32>,
    revision: u64,
}

impl ConstantPatchBatch {
    pub(super) fn begin_program(&mut self) {
        self.commands.clear();
        self.sources.clear();
        self.indices.clear();
        self.revision = self.revision.wrapping_add(1);
    }

    /// Compile an immutable destination to a shared owner/code-row address.
    pub(super) fn push(&mut self, destination: u32, key: ConstantSourceKey) {
        self.push_source(destination, ConstantValueSource::Direct(key));
    }

    pub(super) fn push_material_color(&mut self, destination: u32, owner: u64, rows: Arc<[u16]>) {
        self.push_source(
            destination,
            ConstantValueSource::MaterialColor { owner, rows },
        );
    }

    fn push_source(&mut self, destination: u32, key: ConstantValueSource) {
        let source = *self.indices.entry(key.clone()).or_insert_with(|| {
            let id = u32::try_from(self.sources.len()).expect("constant source count");
            self.sources.push(key);
            id
        });
        self.commands.push([destination, source]);
    }

    pub(super) fn update_values(
        &mut self,
        mut lookup: impl FnMut(ConstantSourceKey) -> Option<[u32; 4]>,
    ) {
        self.values.clear();
        self.values.extend(self.sources.iter().map(|key| {
            match key {
                ConstantValueSource::Direct(key) => {
                    lookup(*key).expect("admitted resident constant source")
                }
                ConstantValueSource::MaterialColor { owner, rows } => rows
                    .iter()
                    .rev()
                    .find_map(|&row| {
                        let words = lookup(ConstantSourceKey {
                            owner: *owner,
                            index: 0x24,
                            row,
                        })
                        .expect("admitted resident color source");
                        super::super::admitted::uber_material_color_valid(words).then_some(words)
                    })
                    .unwrap_or([1.0f32.to_bits(); 4]),
            }
        }));
    }
}

struct PatchPipeline {
    layout: BindGroupLayout,
    pipeline: ComputePipeline,
    uniform: Buffer,
    commands: Buffer,
    values: Buffer,
    command_cap: usize,
    value_cap: usize,
    binding: Option<(Buffer, BindGroup)>,
    uploaded_revision: Option<u64>,
}

#[derive(Default)]
pub(super) struct GpuConstantPatches {
    pipeline: Option<PatchPipeline>,
    count: u32,
}

fn storage(device: &NativeDevice, label: &'static str, bytes: u64) -> Buffer {
    device.create_buffer(&BufferDescriptor {
        label: Some(label),
        size: bytes,
        usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl PatchPipeline {
    fn new(device: &NativeDevice) -> Self {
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
            label: Some("resident_constant_patch_layout"),
            entries: &[
                entry(0, BufferBindingType::Uniform),
                entry(1, BufferBindingType::Storage { read_only: true }),
                entry(2, BufferBindingType::Storage { read_only: true }),
                entry(3, BufferBindingType::Storage { read_only: false }),
            ],
        });
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("resident_constant_patch_shader"),
            source: ShaderSource::Wgsl(WGSL.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("resident_constant_patch_pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some("resident_constant_patch_pipeline"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("patch_main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let uniform = device.create_buffer(&BufferDescriptor {
            label: Some("resident_constant_patch_params"),
            size: 16,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            layout,
            pipeline,
            uniform,
            commands: storage(device, "resident_constant_patch_commands", 8),
            values: storage(device, "resident_constant_patch_values", 16),
            command_cap: 1,
            value_cap: 1,
            binding: None,
            uploaded_revision: None,
        }
    }
}

impl GpuConstantPatches {
    pub(super) fn upload(
        &mut self,
        batch: &ConstantPatchBatch,
        arena: &Buffer,
        device: &NativeDevice,
        queue: &NativeQueue,
    ) {
        self.count = u32::try_from(batch.commands.len()).expect("constant patch count");
        if self.count == 0 {
            return;
        }
        assert!(
            batch
                .commands
                .iter()
                .all(
                    |&[destination, source]| u64::from(destination) < arena.size() / 16
                        && (source as usize) < batch.values.len()
                ),
            "constant patch range"
        );
        let p = self.pipeline.get_or_insert_with(|| {
            diag::info!(
                World,
                "resident GPU constant patches: rows={} shared_values={}",
                batch.commands.len(),
                batch.values.len()
            );
            PatchPipeline::new(device)
        });
        if batch.commands.len() > p.command_cap {
            p.command_cap = batch.commands.len().next_power_of_two();
            p.commands = storage(
                device,
                "resident_constant_patch_commands",
                p.command_cap as u64 * 8,
            );
            p.binding = None;
            p.uploaded_revision = None;
        }
        if batch.values.len() > p.value_cap {
            p.value_cap = batch.values.len().next_power_of_two();
            p.values = storage(
                device,
                "resident_constant_patch_values",
                p.value_cap as u64 * 16,
            );
            p.binding = None;
        }
        queue.write_buffer(&p.uniform, 0, bytemuck::cast_slice(&[self.count, 0, 0, 0]));
        if p.uploaded_revision != Some(batch.revision) {
            queue.write_buffer(&p.commands, 0, bytemuck::cast_slice(&batch.commands));
            p.uploaded_revision = Some(batch.revision);
        }
        queue.write_buffer(&p.values, 0, bytemuck::cast_slice(&batch.values));
        if p.binding.as_ref().is_none_or(|(held, _)| held != arena) {
            let binding = device.create_bind_group(&BindGroupDescriptor {
                label: Some("resident_constant_patch_bind"),
                layout: &p.layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: p.uniform.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: p.commands.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: p.values.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 3,
                        resource: arena.as_entire_binding(),
                    },
                ],
            });
            p.binding = Some((arena.clone(), binding));
        }
    }

    pub(super) fn encode(&self, encoder: &mut CommandEncoder) {
        if self.count == 0 {
            return;
        }
        let p = self
            .pipeline
            .as_ref()
            .expect("resident constant patch pipeline");
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("resident_constant_patch"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&p.pipeline);
        pass.set_bind_group(
            0,
            &p.binding.as_ref().expect("resident constant patch bind").1,
            &[],
        );
        pass.dispatch_workgroups(self.count.div_ceil(64), 1, 1);
    }
}
