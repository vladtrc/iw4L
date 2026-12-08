use crate::contracts::NativeRenderContext as RenderContext;
use crate::contracts::{NativeDevice, NativeQueue};
use crate::contracts::{NativeMsaa, NativeView};
use crate::drawsurf::scene_depth::{SCENE_DEPTH_FORMAT, SceneDepthTexture};
use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::sync::Arc;

use crate::contracts::FrameViewTarget as ViewTarget;
use crate::resources::pipeline::VertexLayout as VertexBufferLayout;
use crate::resources::timing::RecordDiagnostics;
use frame::collections::{HashMap, HashSet};
use glam::prelude::*;
use wgpu::{BindGroup, Buffer};
use wgpu::{
    ColorTargetState, ColorWrites, CompareFunction, DepthBiasState, DepthStencilState, Face,
    FrontFace, MultisampleState, PolygonMode, PrimitiveState, SamplerBindingType, ShaderStages,
    TextureFormat, TextureSampleType, VertexAttribute, VertexFormat, VertexStepMode,
};

use super::ExtractedRenderFrameProducts;
use super::backend::{
    ModelIndexRingCopyRefuse, ModelIndexStream, SmodelRigidFlush, draw_spot_shadow_map,
    draw_sun_shadow_map_forced, prim_args_from_world_flush, prim_args_u32_index_span,
};
use super::exact_pipeline::{
    ExactModuleSource, ExactPipelinePlan, ExactPipelineRegistry, ExactPipelineSlot,
};
use super::floatz::{self, ExactFloatZResolve};
use super::gpu_contract::{
    WgpuBindLayoutEntry, WgpuBindingKind, WgpuShaderVisibility, WgpuVertexFormat,
};
use super::gpu_prepare::{ConstantPackRefusal, PassConstantBuffers, overlay_packed_code_on_banks};
use super::gpu_resources::{
    RuntimeUploadedImageRegistry, SamplerTable, TextureBindRefusal, TextureImageTables,
};
use super::shadowmap_spot_gpu::{
    SHADOWMAP_SPOT_COLOR_FORMAT, SHADOWMAP_SPOT_DEPTH_FORMAT, ShadowmapSpotGpu,
    ensure_shadowmap_spot_targets,
};
use super::shadowmap_sun_gpu::{
    SHADOWMAP_SUN_COLOR_FORMAT, SHADOWMAP_SUN_DEPTH_FORMAT, ShadowmapSunGpu,
    ensure_shadowmap_sun_target,
};
use super::state::{ChangeState0Host, ChangeState1Host, GfxPassState};
use super::texture_table::{
    self, SceneTextureTables, ShadowTextureTable, TableEpoch, TextureTableChunks,
    TextureTableRefusal,
};
use super::{PASS_FRAGMENT_ENTRY, alpha_test_fragment_entry};
use crate::contracts::{BspCameraLane, RetainedDrawItem, RetainedDrawKind};
use crate::contracts::{
    FrameProduct, FrameProductKind, FrameProductStatus, SunShadowPartition, TextureBindIdentity,
};
use crate::contracts::{
    GFX_DEPTH_RANGE_VIEWMODEL, depth_range_type_for_draw, reverse_z_viewport_depth,
};
use crate::diag::render_frame_diag::{GPU_SPAN_COLOUR, GPU_SPAN_SPOT, GPU_SPAN_SUN};
use crate::drawsurf::backend::{MaterialDrawExecutor, MaterialExecView};
use asset_iw4::{D3DCMP_ALWAYS, D3DCMP_EQUAL, D3DCMP_LESS, D3DCMP_LESSEQUAL};
use asset_material::runtime::{
    ExecutablePassView, MaterialExecution, MaterialGenerationId, MaterialRefusal,
    PackedCodeConstantLane, PackedCodeConstants, PortId, PreparedMaterialTable, RuntimeCodeSources,
    RuntimeMaterialCatalog, RuntimeShaderPair, RuntimeShaderStage, TechType,
};

pub const CODE_TEXTURE_FLOATZ: u32 = 0x0f;

pub const CODE_TEXTURE_RESOLVED_POST_SUN: u32 = 9;

pub const CODE_TEXTURE_SHADOWMAP_SUN: u32 = 6;

pub const CODE_TEXTURE_SHADOWMAP_SPOT: u32 = 7;

mod publication;
use publication::ExtractedColourRefs;
pub use publication::{
    ExtractedStaticGeometry, InstalledRenderWorld, PublishedRenderFrame, RenderFrameData,
    RenderWorldData, StaticGeometryIdentity,
};

pub(super) mod encode;
pub(super) mod portal_scene;
mod shadow_encode;
mod shadow_prepare;
pub(super) use shadow_prepare::ShadowSubmitScratch;
use shadow_prepare::{ShadowmapSpotArena, ShadowmapSunArena, SunStaticPreparation};
mod geometry;
use geometry::ExactColourGeometry;
mod gpu_cull;
mod hiz;
mod indirect;
mod indirect_compact;
mod pipeline;
mod prepare_camera;
pub(super) use prepare_camera::ColourSubmitScratch;
mod record;
mod residency;
mod skinning;
mod smodel_skinned;

struct SkinningDispatch<'w> {
    skin: &'w mut skinning::SkinGpu,
    support: &'w crate::SkinSupport,
    failure: &'w mut crate::contracts::SkinFailure,
}

impl SkinningDispatch<'_> {
    fn run(
        &mut self,
        jobs: &[crate::contracts::skinning::PackedSkinJob],
        output: &residency::GpuStream,
        device: &NativeDevice,
        queue: &NativeQueue,
        pending: &mut crate::resources::commands::CommandBatch,
    ) {
        let skinned = self.skin.dispatch(
            jobs,
            output.buffer(),
            output.len(),
            device,
            queue,
            pending,
            self.support.resident_budget,
        );
        let limits = device.limits();
        if self.failure.reason.is_none()
            && let Err(reason) = skinned.as_ref()
        {
            let resident = self.skin.resident_bytes();
            let budget = self.support.resident_budget;
            diag::error!(
                World,
                "skin dispatch refused: {reason}; jobs={} output_vertices={} resident_bytes={resident} budget_bytes={budget}",
                jobs.len(),
                output.len()
            );
            perf::instant!("skin_dispatch_refused", "iw4l.render",
                "reason" => *reason, "jobs" => jobs.len() as u64,
                "output_vertices" => output.len() as u64,
                "resident_bytes" => resident, "budget_bytes" => budget);
            self.failure.reason = Some(*reason);
        }
        self.support.report(
            crate::contracts::skinning::SkinBatchLimits {
                storage_bytes: limits.max_storage_buffer_binding_size,
                buffer_bytes: limits.max_buffer_size,
                storage_alignment: u64::from(limits.min_storage_buffer_offset_alignment),
                uniform_alignment: u64::from(limits.min_uniform_buffer_offset_alignment),
                dispatch_groups: limits.max_compute_workgroups_per_dimension,
            },
            self.skin.device_generation(),
        );
        let skinned = skinned.unwrap_or_else(|_| skinning::Skinned::default());
        perf::counter!("skin_jobs", "iw4l.render", skinned.jobs as f64);
        perf::counter!("skin_vertices", "iw4l.render", skinned.vertices as f64);
        perf::counter!(
            "skin_resident_bytes",
            "iw4l.render",
            self.skin.resident_bytes() as f64
        );
    }
}

fn upload_exact_geometry(
    pending: &mut crate::resources::commands::CommandBatch,
    frame: &PublishedRenderFrame,
    geometry: &mut ExactColourGeometry,
    mut skinning: SkinningDispatch<'_>,
    device: &NativeDevice,
    queue: &NativeQueue,
) {
    let _ = geometry::upload_exact_geometry(frame, geometry, device, queue);
    skinning.run(
        &frame.skin_jobs,
        &geometry.xmodel.vertex,
        device,
        queue,
        pending,
    );
}

pub const NEUTRAL_VERTEX_LIGHTING: [u8; 4] = [45, 45, 45, 255];

#[derive(Default)]
struct ExactColourPipeline {
    generation: MaterialGenerationId,
    ports: Vec<ExactColourPortGpu>,
    by_id: HashMap<PortId, usize>,
}

impl ExactColourPipeline {
    fn get(&self, id: PortId) -> Option<&ExactColourPortGpu> {
        self.by_id.get(&id).map(|&index| &self.ports[index])
    }

    fn rebuild_index(&mut self) {
        self.by_id.clear();
        self.by_id.reserve(self.ports.len());
        for (index, port) in self.ports.iter().enumerate() {
            self.by_id.insert(port.port.id(), index);
        }
    }
}

struct ExactColourPortGpu {
    vertex_buffers: Vec<VertexBufferLayout>,
    port: super::AdmittedExactPort,
}

mod constant_patch;
mod constants;
use constants::{
    ArenaDirty, ArenaPack, GpuConstantArena, MaterialSlotRows, PackedArenaUpdate, PlacedConstants,
    append_constant_span,
};

mod binding;
pub(in crate::drawsurf) use binding::BoundTextureSlots;
use binding::{BoundTextureKey, ColourBindingLanes};
pub(super) use binding::{ExactColourBindingCache, ExactShadowBindingCache};

#[derive(Default)]
pub(super) struct ExactPipelineKickCache {
    current: Vec<ExactPipelineSlot>,
    scheduled: HashSet<ExactColourPipelineKey>,
    generation: Option<MaterialGenerationId>,
    views: Vec<(TextureFormat, u32)>,
    demand_revision: u64,
    mark_materials: Arc<std::collections::HashSet<u16>>,
    sources_released: bool,
    portal_mode: Option<d3d9_sm3::ExitClipMode>,
}

#[derive(Default)]
struct ExactConstantArena {
    generation: MaterialGenerationId,
    gpu: [GpuConstantArena; COLOUR_PREPARE_LANES],
}

const COLOUR_PREPARE_LANES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ExactColourPipelineKey {
    target: TextureFormat,
    depth_format: TextureFormat,
    samples: u32,
    state0: ChangeState0Host,
    state1: ChangeState1Host,

    pub(super) port: PortId,

    mark_mesh: bool,

    forward_z: bool,
    portal_stencil: bool,
    pub(super) exit_clip: Option<d3d9_sm3::ExitClipMode>,
}

fn exact_colour_target_format(target: TextureFormat, srgb_write: bool) -> TextureFormat {
    if srgb_write {
        target.add_srgb_suffix()
    } else {
        target
    }
}

fn exact_fragment_entry(
    target: TextureFormat,
    forward_z: bool,
    depth_to_colour: bool,
    alpha_test: Option<d3d9_sm3::state::AlphaTest>,
) -> String {
    if forward_z && target == TextureFormat::R32Float && !depth_to_colour {
        PASS_FRAGMENT_ENTRY.to_owned()
    } else {
        alpha_test_fragment_entry(alpha_test)
    }
}

fn exact_pipeline_plan(
    ports: &ExactColourPipeline,
    registry: &ExactPipelineRegistry,
    device: &NativeDevice,
    key: ExactColourPipelineKey,
) -> (ExactModuleSource, ExactPipelinePlan) {
    let port = ports
        .get(key.port)
        .expect("ExactColourPipelineKey.port is an admitted PortId");
    let depth_compare = if key.state1.depth_test_enable {
        Some(if key.forward_z {
            d3d_zfunc(key.state1.depth_func)
        } else {
            d3d_zfunc_to_reverse_z(key.state1.depth_func)
        })
    } else {
        Some(CompareFunction::Always)
    };
    let depth_to_colour = port.port.abi().depth_to_colour;
    let source = if let Some(mode) = key.exit_clip {
        let index = usize::from(mode == d3d9_sm3::ExitClipMode::FragmentDiscard);
        port.port.clipped[index]
            .as_ref()
            .and_then(crate::contracts::CompiledShaderVariant::resolve)
            .expect("admitted material supports cooked exit clipping")
    } else {
        port.port.shared_module()
    };
    let effect_depth = !key.forward_z;
    let mut fragment_entry = exact_fragment_entry(
        key.target,
        key.forward_z,
        depth_to_colour,
        key.state0.alpha_test,
    );
    if effect_depth {
        fragment_entry.push_str("_effect_depth");
    }
    let plan = ExactPipelinePlan {
        label: format!(
            "iw4_exact_colour/{:016x}/{}",
            key.port.vertex_program_hash, key.port.vertex_type
        ),
        fragment_entry,
        vertex_buffers: {
            let mut buffers = port.vertex_buffers.clone();

            if key.mark_mesh
                && let Some(buffer) = buffers.first_mut()
            {
                buffer.array_stride = asset_iw4::size::GFX_WORLD_VERTEX as u64;
            }
            buffers
        },
        targets: {
            let mut targets = vec![Some(ColorTargetState {
                format: key.target,

                blend: if key.target == TextureFormat::R32Float {
                    None
                } else {
                    key.state0.blend.blend_state()
                },
                write_mask: if key.target == TextureFormat::R32Float && depth_to_colour {
                    ColorWrites::RED
                } else if key.target == TextureFormat::R32Float {
                    key.state0.colour_writes() & ColorWrites::RED
                } else {
                    key.state0.colour_writes()
                },
            })];
            if effect_depth {
                targets.push(Some(ColorTargetState {
                    format: floatz::EFFECT_DEPTH_FORMAT,
                    blend: None,
                    write_mask: if key.state1.depth_write {
                        ColorWrites::RED
                    } else {
                        ColorWrites::empty()
                    },
                }));
            }
            targets
        },
        primitive: exact_primitive_state(key.state0.cull, key.state0.line_fill),
        depth_stencil: DepthStencilState {
            format: key.depth_format,
            depth_write_enabled: Some(key.state1.depth_write),
            depth_compare,
            stencil: if key.portal_stencil {
                portal_scene::material_stencil(key.state1.stencil)
            } else {
                super::scene_depth::stencil_state(key.state1.stencil)
            },
            bias: if key.forward_z {
                polygon_offset_bias_forward_z(key.state1.polyoffset_level)
            } else {
                polygon_offset_bias(key.state1.polyoffset_level)
            },
        },
        multisample: MultisampleState {
            count: key.samples,
            ..Default::default()
        },
        layout: registry.material_pipeline_layout(device, key.exit_clip.is_some()),
    };
    (source, plan)
}

fn request_exact_pipeline(
    registry: &mut ExactPipelineRegistry,
    ports: &ExactColourPipeline,
    device: &NativeDevice,
    key: ExactColourPipelineKey,
) -> ExactPipelineSlot {
    if let Some(slot) = registry.slot(&key) {
        return slot;
    }
    let (source, plan) = exact_pipeline_plan(ports, registry, device, key);
    registry.request(key, source, plan)
}

fn d3d_zfunc(depth_func_index: u8) -> CompareFunction {
    let d3d = asset_iw4::S_DEPTH_TEST_TABLE
        .get(usize::from(depth_func_index))
        .copied()
        .unwrap_or(D3DCMP_LESSEQUAL);
    match d3d {
        D3DCMP_ALWAYS => CompareFunction::Always,
        D3DCMP_LESS => CompareFunction::Less,
        D3DCMP_EQUAL => CompareFunction::Equal,
        D3DCMP_LESSEQUAL => CompareFunction::LessEqual,
        _ => CompareFunction::LessEqual,
    }
}

fn d3d_zfunc_to_reverse_z(depth_func_index: u8) -> CompareFunction {
    let d3d = asset_iw4::S_DEPTH_TEST_TABLE
        .get(usize::from(depth_func_index))
        .copied()
        .unwrap_or(D3DCMP_LESSEQUAL);
    match d3d {
        D3DCMP_ALWAYS => CompareFunction::Always,
        D3DCMP_LESS => CompareFunction::Greater,
        D3DCMP_EQUAL => CompareFunction::Equal,
        D3DCMP_LESSEQUAL => CompareFunction::GreaterEqual,
        _ => CompareFunction::GreaterEqual,
    }
}

pub(super) fn exact_primitive_state(cull: u8, line_fill: bool) -> PrimitiveState {
    PrimitiveState {
        front_face: FrontFace::Cw,
        cull_mode: match cull {
            1 => Some(Face::Back),
            2 => Some(Face::Front),
            _ => None,
        },
        polygon_mode: if line_fill {
            PolygonMode::Line
        } else {
            PolygonMode::Fill
        },
        ..Default::default()
    }
}

fn polygon_offset_bias(level: u8) -> DepthBiasState {
    let (slope_scale, constant) = asset_iw4::polygon_offset_wgpu_defaults(u32::from(level));
    DepthBiasState {
        constant: -constant,
        slope_scale: -slope_scale,
        clamp: 0.0,
    }
}

fn polygon_offset_bias_forward_z(level: u8) -> DepthBiasState {
    let (slope_scale, constant) = asset_iw4::polygon_offset_wgpu_defaults(u32::from(level));
    DepthBiasState {
        constant,
        slope_scale,
        clamp: 0.0,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum GpuSubmitRefusal {
    PortalSliceCameraMissing,
    NoExactPort { pair: RuntimeShaderPair },
    ConstantPack(ConstantPackRefusal),
    TextureBind(TextureBindRefusal),
    TextureTable(TextureTableRefusal),

    WorldVertex(crate::contracts::WorldVertexRefusal),
    PackedVertex(crate::contracts::PackedVertexRefusal),
    MissingSurfaceRange { surf: u16 },
    MissingSmodelRange { surface: u32 },
    MissingXModelRange { surface: u32 },
    MissingCodeMeshRange { draw: u32 },
    MissingParticleCloudRange { draw: u32 },
    MissingMarkMeshRange { draw: u32 },
    MissingGlassMeshRange { draw: u32 },
    EmptyIndexRange { surf: u16 },
    EmptySmodelIndexRange { surface: u32 },
    EmptyXModelIndexRange { surface: u32 },
    EmptyCodeMeshIndexRange { draw: u32 },
    EmptyParticleCloudIndexRange { draw: u32 },
    EmptyMarkMeshIndexRange { draw: u32 },
    EmptyGlassMeshIndexRange { draw: u32 },
    PipelineMissing,
    SmodelXSurfacePathUnread { placement: u32 },

    SmodelSkinnedDestMissing { placement: u32 },
}

fn exec_tables(
    extracted: ExtractedColourRefs<'_>,
) -> Option<(&RuntimeMaterialCatalog, &PreparedMaterialTable)> {
    Some((
        extracted.world.catalog.as_deref()?,
        extracted.world.prepared.as_deref()?,
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WorldGeometryKey {
    world_products: frame::WorldProducts,
    geometry_generation: MaterialGenerationId,
    world_run_revision: u64,
    colour_world: u64,
    light_world: u64,
    emissive_world: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ColourPlanKey {
    colour_digest: u64,
    light_digest: u64,
    emissive_digest: u64,
    world: WorldGeometryKey,
    smodel_index_count: usize,
    xmodel_topology_revision: u64,
    xmodel_index_count: usize,
    gpu_model_lod: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct CameraLodVariant {
    start: u32,
    count: u32,
    bounds: Option<([f32; 3], [f32; 3])>,
}

struct ColourRowPlan {
    product: u8,
    draw_index: u32,
    world_surface_override: Option<u16>,

    technique: TechType,
    index_span: Option<(u32, u32)>,
    rigid_variants: Option<Arc<[CameraLodVariant; 4]>>,
    rigid_bounds: Option<([f32; 3], [f32; 3])>,
}

#[derive(Clone, Copy)]
struct ColourPlanRowRef {
    product: u8,
    resident: bool,
    index: u32,
    primary: u8,
}

struct ColourPlan {
    key: ColourPlanKey,
    roots: [Option<Arc<FrameProduct>>; 3],
    resident_rows: [Vec<ColourRowPlan>; 3],
    resident_ranges: [Vec<std::ops::Range<usize>>; 3],
    dynamic_rows: Vec<ColourRowPlan>,
    order: Vec<ColourPlanRowRef>,
    lane_ends: [usize; COLOUR_PREPARE_LANES],
    resident_ends: Option<[usize; COLOUR_PREPARE_LANES]>,
    static_lanes: [bool; COLOUR_PREPARE_LANES],
}

impl ColourPlan {
    fn row(&self, id: ColourPlanRowRef) -> &ColourRowPlan {
        if id.resident {
            &self.resident_rows[id.product as usize][id.index as usize]
        } else {
            &self.dynamic_rows[id.index as usize]
        }
    }
}

fn colour_plan_key(
    colour: &FrameProduct,
    light: &FrameProduct,
    emissive: &FrameProduct,
    world: WorldGeometryKey,
    smodel_index_count: usize,
    xmodel_topology_revision: u64,
    xmodel_index_count: usize,
    gpu_model_lod: bool,
) -> ColourPlanKey {
    ColourPlanKey {
        colour_digest: colour.list_digest,
        light_digest: light.list_digest,
        emissive_digest: emissive.list_digest,
        world,
        smodel_index_count,
        xmodel_topology_revision,
        xmodel_index_count,
        gpu_model_lod,
    }
}

fn world_geometry_key(
    colour: &FrameProduct,
    light: &FrameProduct,
    emissive: &FrameProduct,
    world_products: frame::WorldProducts,
    geometry_generation: MaterialGenerationId,
    world_run_revision: u64,
) -> WorldGeometryKey {
    WorldGeometryKey {
        world_products,
        geometry_generation,
        world_run_revision,
        colour_world: colour.world_geometry_id,
        light_world: light.world_geometry_id,
        emissive_world: emissive.world_geometry_id,
    }
}

#[derive(Default)]
struct CameraPrepareState {
    active: bool,
    needs_floatz: bool,
    needs_resolved_scene: bool,
    ready_draws: u32,
    refused_draws: u32,
    pipeline_not_ready: u32,
}

pub fn bind_group_layout_from_entries(
    label: &'static str,
    entries: &[WgpuBindLayoutEntry],
    dynamic_uniforms: bool,
) -> crate::resources::pipeline::BindingLayout {
    let mut built = Vec::with_capacity(entries.len());
    for entry in entries {
        let visibility = match entry.visibility {
            WgpuShaderVisibility::Vertex => ShaderStages::VERTEX,
            WgpuShaderVisibility::Fragment => ShaderStages::FRAGMENT,
            WgpuShaderVisibility::VertexFragment => ShaderStages::VERTEX_FRAGMENT,
        };
        let (ty, count) = match entry.kind {
            WgpuBindingKind::UniformBuffer { min_size } => (
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: dynamic_uniforms,
                    min_binding_size: NonZeroU64::new(min_size),
                },
                None,
            ),
            WgpuBindingKind::ReadOnlyStorageBuffer => (
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(16),
                },
                None,
            ),
            WgpuBindingKind::TextureArray { dimension, count } => (
                wgpu::BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    view_dimension: match dimension {
                        super::SamplerTextureDimension::D2 => wgpu::TextureViewDimension::D2,
                        super::SamplerTextureDimension::Cube => wgpu::TextureViewDimension::Cube,
                        super::SamplerTextureDimension::D3 => wgpu::TextureViewDimension::D3,
                    },
                    multisampled: false,
                },
                Some(texture_table::array_count(count)),
            ),
            WgpuBindingKind::SamplerArray { count } => (
                wgpu::BindingType::Sampler(SamplerBindingType::Filtering),
                Some(texture_table::array_count(count)),
            ),
        };
        built.push(wgpu::BindGroupLayoutEntry {
            binding: u32::from(entry.binding),
            visibility,
            ty,
            count,
        });
    }
    crate::resources::pipeline::BindingLayout::new(label, &built)
}

pub fn vertex_layouts_from_contract(
    layout: &super::gpu_contract::WgpuPassLayout,
) -> Vec<VertexBufferLayout> {
    let last_stream = layout
        .vertex_buffers
        .iter()
        .map(|buffer| buffer.stream)
        .max();
    (0..last_stream.map_or(0, |stream| usize::from(stream) + 1))
        .map(|stream| {
            let Some(buffer) = layout
                .vertex_buffers
                .iter()
                .find(|buffer| usize::from(buffer.stream) == stream)
            else {
                return VertexBufferLayout {
                    array_stride: 0,
                    step_mode: VertexStepMode::Vertex,
                    attributes: Vec::new(),
                };
            };
            VertexBufferLayout {
                array_stride: buffer.array_stride,
                step_mode: VertexStepMode::Vertex,
                attributes: buffer
                    .attributes
                    .iter()
                    .map(|attribute| VertexAttribute {
                        format: match attribute.format {
                            WgpuVertexFormat::Float32x2 => VertexFormat::Float32x2,
                            WgpuVertexFormat::Float16x2 => VertexFormat::Float16x2,
                            WgpuVertexFormat::Float32x3 => VertexFormat::Float32x3,
                            WgpuVertexFormat::Float32x4 => VertexFormat::Float32x4,
                            WgpuVertexFormat::Unorm8x4 => VertexFormat::Unorm8x4,
                            WgpuVertexFormat::Uint8x4 => VertexFormat::Uint8x4,
                        },
                        offset: attribute.offset,
                        shader_location: attribute.location,
                    })
                    .collect(),
            }
        })
        .collect()
}

pub fn colour_ports_static(
    extracted_generation: MaterialGenerationId,
    extracted_port_len: usize,
    cpu_generation: MaterialGenerationId,
    cpu_port_len: usize,
) -> bool {
    extracted_generation == cpu_generation
        && extracted_port_len == cpu_port_len
        && extracted_port_len > 0
}

fn is_viewmodel_colour_draw(kind: &RetainedDrawKind, key: u64) -> bool {
    depth_range_type_for_draw(kind, key) == GFX_DEPTH_RANGE_VIEWMODEL
}

fn sun_shadow_view_missing(view_ready: bool, binds_sun_shadow: bool) -> bool {
    binds_sun_shadow && !view_ready
}

fn publish_this_frame_sun_shadow_view(
    products: &ExtractedRenderFrameProducts,
    uploaded: &mut RuntimeUploadedImageRegistry,
    shadowmap: &mut ShadowmapSunGpu,
    device: &NativeDevice,
) -> bool {
    let sun = products.0.product(FrameProductKind::SunShadow);
    if sun.sun_draw_count() == 0 {
        uploaded.publish_frame_target(|registry| &mut registry.sun_shadow, None);
        return false;
    }

    let (color_view, _resized) = ensure_shadowmap_sun_target(shadowmap, device);
    uploaded.publish_frame_target(|registry| &mut registry.sun_shadow, color_view);
    uploaded.sun_shadow.is_some()
}

fn spot_rt_for_light(products: &ExtractedRenderFrameProducts, light_index: u8) -> Option<u8> {
    products
        .0
        .product(FrameProductKind::SpotShadow)
        .spot_slots
        .iter()
        .find(|slot| slot.emitted.light_index == light_index)
        .map(|slot| slot.emitted.plan.render_target_id)
}

fn spot_shadow_view_missing(
    uploaded: &RuntimeUploadedImageRegistry,
    binds: bool,
    select: Option<u8>,
) -> bool {
    if !binds {
        return false;
    }
    let Some(rt) = select else {
        return true;
    };
    match rt {
        lighting_iw4::GFX_SPOT_SHADOW_RT_LARGE => uploaded.spot_shadow_rt10.is_none(),
        lighting_iw4::GFX_SPOT_SHADOW_RT_SMALL => uploaded.spot_shadow_rt11.is_none(),
        _ => true,
    }
}

fn publish_this_frame_spot_shadow_views(
    products: &ExtractedRenderFrameProducts,
    uploaded: &mut RuntimeUploadedImageRegistry,
    shadowmap: &mut ShadowmapSpotGpu,
    device: &NativeDevice,
) -> bool {
    let spot = products.0.product(FrameProductKind::SpotShadow);
    if spot.spot_slots.is_empty() {
        uploaded.publish_frame_target(|registry| &mut registry.spot_shadow_rt10, None);
        uploaded.publish_frame_target(|registry| &mut registry.spot_shadow_rt11, None);
        return false;
    }
    ensure_shadowmap_spot_targets(shadowmap, device);

    let large = shadowmap
        .color_view(lighting_iw4::GFX_SPOT_SHADOW_RT_LARGE)
        .cloned();
    let small = shadowmap
        .color_view(lighting_iw4::GFX_SPOT_SHADOW_RT_SMALL)
        .cloned();
    uploaded.publish_frame_target(|registry| &mut registry.spot_shadow_rt10, large);
    uploaded.publish_frame_target(|registry| &mut registry.spot_shadow_rt11, small);
    uploaded.spot_shadow_rt10.is_some() || uploaded.spot_shadow_rt11.is_some()
}

fn as_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExactTessBind {
    World,
    Smodel,
    SmodelSkinned,
    XModel,
    CodeMesh,
    ParticleCloud,
    MarkMesh,
    Glass,
}

#[derive(Clone, Copy)]
struct PreparedDrawSource {
    input_vertex_type: u8,
    tess: ExactTessBind,
    start: u32,
    count: u32,
    vertex_type: u8,
    bsp_kind: Option<BspCameraLane>,
    bsp_run_first: u16,
    bsp_first_surf: u16,
    bsp_surf_count: u16,
}

#[derive(PartialEq)]
struct PortalDrawSlice {
    plane: Option<[f64; 4]>,
    aperture: Option<crate::contracts::PortalEntityAperture>,
}

#[derive(Clone)]
struct PreparedExactDraw {
    slice_clip: Option<Arc<BindGroup>>,
    portal_slice: Option<Arc<PortalDrawSlice>>,
    pipeline: ExactPipelineSlot,
    port: PortId,

    constants: Option<Arc<PassConstantBuffers>>,

    constant_base: Option<u32>,
    resident_constant: Option<constants::ResidentConstantSpan>,

    texture_slots: Arc<[u32]>,
    texture_chunk: u32,
    start: u32,
    count: u32,
    tess: ExactTessBind,

    after_scene_resolve: bool,

    depth_min: f32,
    depth_max: f32,

    ring_epoch: u32,

    state: super::state::GfxPassState,

    bsp_kind: Option<BspCameraLane>,
    bsp_run_first: u16,
    bsp_first_surf: u16,
    bsp_surf_count: u16,

    shadow_dependencies: ShadowProductDependencies,

    indirect_arg: Option<u32>,
    cull_bounds: Option<([f32; 3], [f32; 3])>,
    model_authored_bounds: Option<dpvs_iw4::Bounds>,
    model_lod: Option<(u32, u8)>,
    camera_lod_variants: Option<Arc<[CameraLodVariant; 4]>>,
    arena_lane: u8,

    /// Unfolded view plus one; zero is a camera-only draw.
    portal_tag: u8,
}

impl PreparedExactDraw {
    fn same_cull_geometry(&self, other: &Self) -> bool {
        self.cull_bounds == other.cull_bounds
            && self.model_authored_bounds == other.model_authored_bounds
            && self.model_lod == other.model_lod
            && match (&self.camera_lod_variants, &other.camera_lod_variants) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
                (None, None) => true,
                _ => false,
            }
    }

    /// Compare the actual camera command, not frame time or a probabilistic
    /// frame digest. Constant values are independently refreshed by the arena;
    /// only the address, geometry and encoding contract affect this revision.
    fn same_submission(&self, other: &Self) -> bool {
        self.pipeline == other.pipeline
            && self.port == other.port
            && same_packed_constants(self, other)
            && same_texture_slots(self, other)
            && self.start == other.start
            && self.count == other.count
            && self.tess == other.tess
            && self.after_scene_resolve == other.after_scene_resolve
            && self.depth_min == other.depth_min
            && self.depth_max == other.depth_max
            && self.ring_epoch == other.ring_epoch
            && self.state == other.state
            && self.bsp_kind == other.bsp_kind
            && self.bsp_run_first == other.bsp_run_first
            && self.bsp_first_surf == other.bsp_first_surf
            && self.bsp_surf_count == other.bsp_surf_count
            && self.shadow_dependencies.sun == other.shadow_dependencies.sun
            && self.shadow_dependencies.spot == other.shadow_dependencies.spot
            && self.same_cull_geometry(other)
            && self.arena_lane == other.arena_lane
            && self.portal_tag == other.portal_tag
            && self.slice_clip.as_deref() == other.slice_clip.as_deref()
            && self.portal_slice == other.portal_slice
    }

    /// The first instance is the unmodified constant-arena row.
    fn first_instance(&self) -> Option<u32> {
        self.constant_base
    }
}

fn bsp_draw_source(kind: &RetainedDrawKind) -> (Option<BspCameraLane>, u16, u16, u16) {
    match *kind {
        RetainedDrawKind::World {
            surf,
            run,
            bsp_kind: Some(kind),
            bsp_run_first: Some(run_first),
            ..
        } => (Some(kind), run_first, surf, run.max(1)),
        RetainedDrawKind::World {
            bsp_kind: Some(_),
            bsp_run_first: None,
            ..
        } => panic!("BSP world draw is missing its producer run identity"),
        _ => (None, 0, 0, 0),
    }
}

fn execution_binds_code_texture(execution: &MaterialExecution, index: u32) -> bool {
    execution
        .iter_passes()
        .any(|pass| pass.code_samplers.iter().any(|lane| lane.index == index))
}

#[derive(Clone, Copy, Default)]
struct ShadowProductDependencies {
    sun: bool,
    spot: bool,
}

impl ShadowProductDependencies {
    const NONE: Self = Self {
        sun: false,
        spot: false,
    };

    fn merge(&mut self, other: Self) {
        self.sun |= other.sun;
        self.spot |= other.spot;
    }

    fn from_execution(execution: &MaterialExecution) -> Self {
        Self {
            sun: execution_binds_code_texture(execution, CODE_TEXTURE_SHADOWMAP_SUN),
            spot: execution_binds_code_texture(execution, CODE_TEXTURE_SHADOWMAP_SPOT),
        }
    }
}

fn identity_placement_kind(kind: &RetainedDrawKind) -> bool {
    match *kind {
        RetainedDrawKind::CodeMesh { .. }
        | RetainedDrawKind::MarkMesh { .. }
        | RetainedDrawKind::Glass { .. } => true,
        RetainedDrawKind::World {
            world_from_local, ..
        }
        | RetainedDrawKind::Smodel {
            world_from_local, ..
        }
        | RetainedDrawKind::XModel {
            world_from_local, ..
        } => world_from_local == Mat4::IDENTITY,
        _ => false,
    }
}

#[derive(Default)]
struct ConstantBankIntern {
    intern: HashMap<PackedBankKey, (Arc<PassConstantBuffers>, u32)>,
    intern_stamp: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PackedBankKey {
    port: PortId,
    local: usize,
    code: u64,
}

fn packed_bank_key(
    port: PortId,
    local: Option<&Arc<asset_material::runtime::PackedLocalBanks>>,
    code: u64,
) -> PackedBankKey {
    PackedBankKey {
        port,
        local: local.map(|banks| Arc::as_ptr(banks) as usize).unwrap_or(0),
        code,
    }
}

fn intern_packed_bank<E>(
    intern: &mut HashMap<PackedBankKey, (Arc<PassConstantBuffers>, u32)>,
    stamp: u32,
    key: PackedBankKey,
    miss: impl FnOnce() -> Result<Arc<PassConstantBuffers>, E>,
) -> Result<(Arc<PassConstantBuffers>, bool), E> {
    if let Some((existing, seen)) = intern.get_mut(&key) {
        *seen = stamp;
        return Ok((Arc::clone(existing), true));
    }
    let packed = miss()?;
    intern.insert(key, (Arc::clone(&packed), stamp));
    Ok((packed, false))
}

impl ConstantBankIntern {
    fn begin_pack_intern_frame(&mut self) {
        self.intern_stamp = self.intern_stamp.wrapping_add(1);
    }

    fn sweep_pack_intern(&mut self) {
        self.intern
            .retain(|_, (_, seen)| *seen == self.intern_stamp);
    }

    fn pack(
        &mut self,
        port: &super::AdmittedExactPort,
        executable: ExecutablePassView<'_>,
    ) -> Result<Arc<PassConstantBuffers>, ConstantPackRefusal> {
        let key = packed_bank_key(
            executable.port,
            executable.local_banks,
            executable.code_constant_id,
        );
        let (packed, _) = intern_packed_bank(&mut self.intern, self.intern_stamp, key, || {
            port.pack_hit(executable).map(Arc::new)
        })?;
        Ok(packed)
    }
}

impl ExactPrepare<'_> {
    fn bind_hit_textures(
        &mut self,
        executable: ExecutablePassView<'_>,
        surface: super::SurfaceSamplerInputs,
        after_scene_resolve: bool,
    ) -> Result<BoundTextureSlots, GpuSubmitRefusal> {
        let port_gpu = self
            .pipeline_res
            .get(executable.port)
            .expect("exact port was admitted before texture binding");
        let key = BoundTextureKey {
            identity: TextureBindIdentity {
                port: executable.port,
                local: executable
                    .local_samplers
                    .map(|packed| packed.id)
                    .unwrap_or(0),
                code: executable.code_sampler_id,
                surface,
            },
            spot_shadow_select: self.spot_shadow_select,
        };
        let scene_index = texture_table::scene_table_index(
            after_scene_resolve,
            GfxPassState::from_prepared(executable.state).srgb_write_enable(),
        );
        let extracted = self.extracted;
        let uploaded = self.uploaded;
        let sampler_table = self.sampler_table;
        let spot_shadow_select = self.spot_shadow_select;
        let device = self.device;
        let resolve =
            |table: &mut TextureTableChunks| -> Result<BoundTextureSlots, GpuSubmitRefusal> {
                let images = TextureImageTables::new(
                    &extracted.world.image_handles,
                    extracted.world.generation,
                    uploaded,
                )
                .map_err(GpuSubmitRefusal::TextureBind)?;
                let textures = images
                    .resolve(
                        &port_gpu.port,
                        executable,
                        surface,
                        sampler_table,
                        spot_shadow_select,
                    )
                    .map_err(GpuSubmitRefusal::TextureBind)?;
                table
                    .slot_words(device, &textures)
                    .map_err(GpuSubmitRefusal::TextureTable)
            };
        match &mut self.textures {
            PrepareTextureTables::SceneShared {
                shared,
                cached,
                local,
            } => {
                if let Some(slots) = cached[scene_index]
                    .get(&key)
                    .or_else(|| local[scene_index].get(&key))
                {
                    return Ok(slots.clone());
                }
                {
                    let guard = shared
                        .read()
                        .expect("scene texture tables are never poisoned");
                    if let Some(slots) = guard.slots[scene_index].get(&key) {
                        local[scene_index].insert(key, slots.clone());
                        return Ok(slots.clone());
                    }
                }
                let mut guard = shared
                    .write()
                    .expect("scene texture tables are never poisoned");
                if let Some(slots) = guard.slots[scene_index].get(&key) {
                    local[scene_index].insert(key, slots.clone());
                    return Ok(slots.clone());
                }
                let refs = &mut *guard;
                let slots = resolve(&mut refs.tables[scene_index])?;
                refs.slots[scene_index].insert(key, slots.clone());
                local[scene_index].insert(key, slots.clone());
                Ok(slots)
            }
            PrepareTextureTables::Shadow { shared } => {
                {
                    let guard = shared
                        .read()
                        .expect("shadow texture tables are never poisoned");
                    if let Some(slots) = guard.slots.get(&key) {
                        return Ok(slots.clone());
                    }
                }
                let mut guard = shared
                    .write()
                    .expect("shadow texture tables are never poisoned");
                let ShadowTextureState { slots, table } = &mut *guard;
                if let Some(slots) = slots.get(&key) {
                    return Ok(slots.clone());
                }
                let resolved = resolve(table)?;
                slots.insert(key, resolved.clone());
                Ok(resolved)
            }
        }
    }
}

#[derive(Default)]
struct SceneTextureState {
    slots: ColourBindingLanes,
    tables: [TextureTableChunks; 4],
}

struct ShadowTextureState {
    slots: HashMap<BoundTextureKey, BoundTextureSlots>,
    table: TextureTableChunks,
}

enum PrepareTextureTables<'a> {
    SceneShared {
        shared: &'a std::sync::RwLock<SceneTextureState>,
        cached: &'a ColourBindingLanes,
        local: &'a mut ColourBindingLanes,
    },
    Shadow {
        shared: &'a std::sync::RwLock<ShadowTextureState>,
    },
}

struct ExactPrepare<'a> {
    portal_view: Option<u8>,
    slice_plane: Option<[f64; 4]>,
    instance: u16,
    resident_constant_owner: Option<u64>,
    slice_groups: HashMap<[u32; 28], Arc<BindGroup>>,
    extracted: ExtractedColourRefs<'a>,
    geometry: &'a ExactColourGeometry,

    pipeline_res: &'a ExactColourPipeline,
    registry: &'a ExactPipelineRegistry,
    device: &'a NativeDevice,
    uploaded: &'a RuntimeUploadedImageRegistry,

    spot_shadow_select: Option<u8>,
    sampler_table: &'a SamplerTable,

    textures: PrepareTextureTables<'a>,

    arena: Option<&'a mut ArenaPack>,
    bank_intern: ConstantBankIntern,
}

#[derive(Clone, Copy)]
struct ExactPrepareTarget {
    color: TextureFormat,
    samples: u32,
    depth: TextureFormat,
    forward_z: bool,
}

fn colour_row_at<'a>(
    colour: &'a FrameProduct,
    light: &'a FrameProduct,
    emissive: &'a FrameProduct,
    product: u8,
    di: usize,
) -> Option<crate::contracts::products::CameraProductRow<'a>> {
    [colour, light, emissive]
        .get(product as usize)?
        .camera_row_at(di)
}

struct PreparedColourRow<'a> {
    item: &'a RetainedDrawItem,
    world_surf: Option<u16>,
}

impl PreparedColourRow<'_> {
    fn expanded_item(&self) -> Option<RetainedDrawItem> {
        let surf = self.world_surf?;
        let RetainedDrawKind::World {
            surf: first_surf,
            world_from_local,
            bsp_kind,
            bsp_run_first,
            setup_key_changed,
            brush_model,
            ..
        } = self.item.kind
        else {
            return None;
        };
        let mut item = *self.item;
        item.kind = match bsp_kind {
            Some(kind) => RetainedDrawKind::World {
                surf,
                run: 1,
                run_off: 0,
                bsp_kind: Some(kind),
                bsp_run_first: Some(
                    bsp_run_first.expect("BSP world draw is missing its producer run identity"),
                ),
                setup_key_changed: setup_key_changed && surf == first_surf,
                world_from_local: Mat4::IDENTITY,
                brush_model,
            },
            None => match brush_model {
                Some(model) => RetainedDrawKind::brush_world(surf, model, world_from_local),
                None => RetainedDrawKind::world_with_pose(surf, world_from_local),
            },
        };
        Some(item)
    }
}

fn colour_entry_index_span(
    item: &RetainedDrawItem,
    smodel_ranges: &[(u32, u32)],
    xmodel_ranges: &[(u32, u32)],
) -> Option<(u32, u32)> {
    let span = match item.kind {
        RetainedDrawKind::XModel { surface, .. } => *xmodel_ranges.get(surface as usize)?,
        RetainedDrawKind::Smodel {
            surface,
            stream: Some(lighting_iw4::SmodelSurfPath::Rigid),
            ..
        } => *smodel_ranges.get(surface as usize)?,
        _ => return None,
    };
    (span.1 >= 3).then_some(span)
}

fn plan_colour_draw(
    product: u8,
    draw_index: u32,
    item: &RetainedDrawItem,
    technique: TechType,
    world_run_surfs: &[u16],
    world_ranges: &[(u32, u32)],
    smodel_ranges: &[(u32, u32)],
    xmodel_ranges: &[(u32, u32)],
    rows: &mut Vec<ColourRowPlan>,
) {
    let index_span = match item.kind {
        RetainedDrawKind::World { .. } => world_emit_run_span(item, world_run_surfs, world_ranges),
        _ => colour_entry_index_span(item, smodel_ranges, xmodel_ranges),
    };
    if let Some(index_span) = index_span {
        rows.push(ColourRowPlan {
            product,
            draw_index,
            world_surface_override: None,
            technique,
            index_span: Some(index_span),
            rigid_variants: None,
            rigid_bounds: None,
        });
    } else {
        push_expanded_world_row_plan(item, product, draw_index, technique, world_run_surfs, rows);
    }
}

fn world_emit_run_span(
    item: &RetainedDrawItem,
    table: &[u16],
    world_ranges: &[(u32, u32)],
) -> Option<(u32, u32)> {
    let RetainedDrawKind::World {
        surf, run, run_off, ..
    } = item.kind
    else {
        return None;
    };
    let run = run.max(1);
    let mut span: Option<(u32, u32)> = None;
    for offset in 0..run {
        let surf = if run == 1 {
            surf
        } else {
            *table.get(run_off as usize + usize::from(offset))?
        };
        let &(start, count) = world_ranges.get(usize::from(surf))?;
        if count == 0 {
            return None;
        }
        span = Some(match span {
            None => (start, count),
            Some((span_start, span_count)) => {
                if span_start.saturating_add(span_count) != start {
                    return None;
                }
                (span_start, span_count.saturating_add(count))
            }
        });
    }
    span
}

fn push_expanded_world_row_plan(
    item: &RetainedDrawItem,
    product: u8,
    draw_index: u32,
    tech: TechType,
    table: &[u16],
    out: &mut Vec<ColourRowPlan>,
) {
    if let RetainedDrawKind::World { run, run_off, .. } = item.kind
        && run > 1
        && let Some(surfs) = table.get(run_off as usize..run_off as usize + usize::from(run))
        && surfs.len() == usize::from(run)
    {
        for &s in surfs {
            out.push(ColourRowPlan {
                product,
                draw_index,
                world_surface_override: Some(s),
                technique: tech,
                index_span: None,
                rigid_variants: None,
                rigid_bounds: None,
            });
        }
        return;
    }
    out.push(ColourRowPlan {
        product,
        draw_index,
        world_surface_override: None,
        technique: tech,
        index_span: None,
        rigid_variants: None,
        rigid_bounds: None,
    });
}

fn exact_draw_run_continues(prev: &PreparedExactDraw, next: &PreparedExactDraw) -> bool {
    prev.camera_lod_variants.is_none()
        && next.camera_lod_variants.is_none()
        && prev.after_scene_resolve == next.after_scene_resolve
        && prev.shadow_dependencies.sun == next.shadow_dependencies.sun
        && prev.shadow_dependencies.spot == next.shadow_dependencies.spot
        && prev.tess == next.tess
        && prev.model_lod == next.model_lod
        && prev.model_authored_bounds == next.model_authored_bounds
        && prev.pipeline == next.pipeline
        && prev.port == next.port
        && same_packed_constants(prev, next)
        && prev.portal_tag == next.portal_tag
        && prev.slice_clip.as_deref() == next.slice_clip.as_deref()
        && same_texture_slots(prev, next)
        && prev.depth_min == next.depth_min
        && prev.depth_max == next.depth_max
        && bsp_prepared_runs_continue(prev, next)
        && prev.start.saturating_add(prev.count) == next.start
}

fn bsp_prepared_runs_continue(prev: &PreparedExactDraw, next: &PreparedExactDraw) -> bool {
    bsp_run_identity_continues(
        prev.bsp_kind,
        prev.bsp_run_first,
        prev.bsp_first_surf,
        prev.bsp_surf_count,
        next.bsp_kind,
        next.bsp_run_first,
        next.bsp_first_surf,
    )
}

fn bsp_run_identity_continues(
    previous_kind: Option<BspCameraLane>,
    previous_run_first: u16,
    previous_first: u16,
    previous_count: u16,
    current_kind: Option<BspCameraLane>,
    current_run_first: u16,
    current_first: u16,
) -> bool {
    match (previous_kind, current_kind) {
        (None, None) => true,
        (Some(previous), Some(current)) => {
            previous == current
                && previous_run_first == current_run_first
                && previous_first.checked_add(previous_count) == Some(current_first)
        }
        _ => false,
    }
}

fn same_texture_slots(prev: &PreparedExactDraw, next: &PreparedExactDraw) -> bool {
    prev.texture_chunk == next.texture_chunk
        && (Arc::ptr_eq(&prev.texture_slots, &next.texture_slots)
            || prev.texture_slots == next.texture_slots)
}

fn same_packed_constants(prev: &PreparedExactDraw, next: &PreparedExactDraw) -> bool {
    match (&prev.constants, &next.constants) {
        (Some(left), Some(right)) => Arc::ptr_eq(left, right) || left == right,
        (None, None) => {
            prev.constant_base.is_some()
                && prev.constant_base == next.constant_base
                && prev.arena_lane == next.arena_lane
        }
        _ => false,
    }
}

fn coalesce_indexed_runs<T>(
    draws: &mut [T],
    can_extend: impl Fn(&T, &T) -> bool,
    extend: impl Fn(&mut T, &T),
) -> usize {
    let mut write = 0usize;
    let mut read = 0usize;
    while read < draws.len() {
        if write > 0 && can_extend(&draws[write - 1], &draws[read]) {
            let (head, tail) = draws.split_at_mut(read);
            extend(&mut head[write - 1], &tail[0]);
        } else {
            if write != read {
                draws.swap(write, read);
            }
            write += 1;
        }
        read += 1;
    }
    write
}

fn tess_flush_merge_slot<T>(
    out: &[T],
    draw: &T,
    continues: impl Fn(&T, &T) -> bool,
    look_past_sibling_pass: impl Fn(&T, &T) -> bool,
) -> Option<usize> {
    let mut i = out.len();
    while i > 0 {
        i -= 1;
        if continues(&out[i], draw) {
            return Some(i);
        }
        if look_past_sibling_pass(&out[i], draw) {
            continue;
        }
        break;
    }
    None
}

fn colour_look_past_sibling_pass(prev: &PreparedExactDraw, next: &PreparedExactDraw) -> bool {
    prev.after_scene_resolve == next.after_scene_resolve
        && prev.tess == next.tess
        && prev.pipeline != next.pipeline
        && (prev.start.saturating_add(prev.count) == next.start
            || (prev.start == next.start && prev.count == next.count))
}

fn coalesce_exact_draws(draws: &mut Vec<PreparedExactDraw>) {
    let mut len = 0usize;
    let mut read = 0usize;
    while read < draws.len() {
        let slot = {
            let (head, tail) = draws.split_at_mut(read);
            tess_flush_merge_slot(
                &head[..len],
                &tail[0],
                exact_draw_run_continues,
                colour_look_past_sibling_pass,
            )
        };
        match slot {
            Some(i) => {
                let count = draws[read].count;
                let bsp_surf_count = draws[read].bsp_surf_count;
                draws[i].count = draws[i].count.saturating_add(count);
                draws[i].bsp_surf_count = draws[i].bsp_surf_count.saturating_add(bsp_surf_count);
                let dependencies = draws[read].shadow_dependencies;
                draws[i].shadow_dependencies.merge(dependencies);
                draws[i].cull_bounds = match (draws[i].cull_bounds, draws[read].cull_bounds) {
                    (Some((lo0, hi0)), Some((lo1, hi1))) => Some((
                        [lo0[0].min(lo1[0]), lo0[1].min(lo1[1]), lo0[2].min(lo1[2])],
                        [hi0[0].max(hi1[0]), hi0[1].max(hi1[1]), hi0[2].max(hi1[2])],
                    )),
                    _ => None,
                };
            }
            None => {
                if len != read {
                    draws.swap(len, read);
                }
                len += 1;
            }
        }
        read += 1;
    }
    draws.truncate(len);
}

fn append_with_rollback<T, E>(
    out: &mut Vec<T>,
    write: impl FnOnce(&mut Vec<T>) -> Result<(), E>,
) -> Result<usize, E> {
    let start = out.len();
    match write(out) {
        Ok(()) => Ok(out.len().saturating_sub(start)),
        Err(cause) => {
            out.truncate(start);
            Err(cause)
        }
    }
}

impl ExactPrepare<'_> {
    fn prepare_draw_source(
        &mut self,
        kind: RetainedDrawKind,
        input_vertex_type: u8,
        _target: ExactPrepareTarget,
    ) -> Result<PreparedDrawSource, GpuSubmitRefusal> {
        let (tess, start, count, vertex_type) = match kind {
            RetainedDrawKind::World { surf, .. } => {
                if let Some(cause) = self.extracted.world.static_geometry.world_vertex_refusal {
                    return Err(GpuSubmitRefusal::WorldVertex(cause));
                }
                let &(start, count) = self
                    .geometry
                    .world_surface_ranges
                    .get(usize::from(surf))
                    .ok_or(GpuSubmitRefusal::MissingSurfaceRange { surf })?;
                if count == 0 {
                    return Err(GpuSubmitRefusal::EmptyIndexRange { surf });
                }
                if !self.geometry.world_ready() {
                    return Err(GpuSubmitRefusal::WorldVertex(
                        crate::contracts::WorldVertexRefusal::ForeignLayout {
                            source_layout: "exact colour world buffers absent",
                        },
                    ));
                }
                (ExactTessBind::World, start, count, input_vertex_type)
            }
            RetainedDrawKind::Smodel {
                surface,
                placement,
                stream,
                world_from_local,
                ..
            } => match stream {
                None => return Err(GpuSubmitRefusal::SmodelXSurfacePathUnread { placement }),
                Some(lighting_iw4::SmodelSurfPath::Rigid) => {
                    if let Some(cause) = self.extracted.world.static_geometry.smodel_vertex_refusal
                    {
                        return Err(GpuSubmitRefusal::PackedVertex(cause));
                    }
                    let &(start, count) = self
                        .geometry
                        .smodel_surface_ranges
                        .get(surface as usize)
                        .ok_or(GpuSubmitRefusal::MissingSmodelRange { surface })?;
                    if count == 0 {
                        return Err(GpuSubmitRefusal::EmptySmodelIndexRange { surface });
                    }
                    if !self.geometry.smodel_ready() {
                        return Err(GpuSubmitRefusal::PackedVertex(
                            crate::contracts::PackedVertexRefusal::ForeignLayout {
                                source_layout: "exact colour smodel buffers absent",
                            },
                        ));
                    }
                    (
                        ExactTessBind::Smodel,
                        start,
                        count,
                        asset_iw4::vertex_decl::PACKED_VERTEX_TYPE,
                    )
                }
                Some(lighting_iw4::SmodelSurfPath::Skinned) => {
                    let (start, count) = self
                        .geometry
                        .smodel_skinned
                        .lock()
                        .expect("skinned static model cache is never poisoned")
                        .append_draw(self.extracted, placement, surface, world_from_local)?;
                    if count == 0 {
                        return Err(GpuSubmitRefusal::EmptySmodelIndexRange { surface });
                    }
                    (
                        ExactTessBind::SmodelSkinned,
                        start,
                        count,
                        asset_iw4::vertex_decl::PACKED_VERTEX_TYPE,
                    )
                }
            },
            RetainedDrawKind::XModel { surface, .. } => {
                if let Some(cause) = self.extracted.frame.xmodel_vertex_refusal {
                    return Err(GpuSubmitRefusal::PackedVertex(cause));
                }
                let &(start, count) = self
                    .geometry
                    .xmodel_surface_ranges
                    .get(surface as usize)
                    .ok_or(GpuSubmitRefusal::MissingXModelRange { surface })?;
                if count == 0 {
                    return Err(GpuSubmitRefusal::EmptyXModelIndexRange { surface });
                }
                if !self.geometry.xmodel_ready() {
                    return Err(GpuSubmitRefusal::PackedVertex(
                        crate::contracts::PackedVertexRefusal::ForeignLayout {
                            source_layout: "exact colour xmodel buffers absent",
                        },
                    ));
                }
                (
                    ExactTessBind::XModel,
                    start,
                    count,
                    asset_iw4::vertex_decl::PACKED_VERTEX_TYPE,
                )
            }
            RetainedDrawKind::CodeMesh { draw, .. } => {
                if let Some(cause) = self.extracted.frame.fx_vertex_refusal {
                    return Err(GpuSubmitRefusal::PackedVertex(cause));
                }
                let &(start, count) = self
                    .geometry
                    .fx_surface_ranges
                    .get(draw as usize)
                    .ok_or(GpuSubmitRefusal::MissingCodeMeshRange { draw })?;
                if count == 0 {
                    return Err(GpuSubmitRefusal::EmptyCodeMeshIndexRange { draw });
                }
                if !self.geometry.fx_ready() {
                    return Err(GpuSubmitRefusal::PackedVertex(
                        crate::contracts::PackedVertexRefusal::ForeignLayout {
                            source_layout: "exact colour code-mesh buffers absent",
                        },
                    ));
                }
                (
                    ExactTessBind::CodeMesh,
                    start,
                    count,
                    asset_iw4::vertex_decl::PACKED_VERTEX_TYPE,
                )
            }
            RetainedDrawKind::ParticleCloud { draw, .. } => {
                let &(start, count) = self
                    .geometry
                    .particle_cloud_surface_ranges
                    .get(draw as usize)
                    .ok_or(GpuSubmitRefusal::MissingParticleCloudRange { draw })?;
                if count == 0 {
                    return Err(GpuSubmitRefusal::EmptyParticleCloudIndexRange { draw });
                }
                if !self.geometry.particle_cloud_ready() {
                    return Err(GpuSubmitRefusal::PackedVertex(
                        crate::contracts::PackedVertexRefusal::ForeignLayout {
                            source_layout: "exact colour particle-cloud buffers absent",
                        },
                    ));
                }
                (
                    ExactTessBind::ParticleCloud,
                    start,
                    count,
                    asset_iw4::vertex_decl::POS_TEX_VERTEX_TYPE,
                )
            }
            RetainedDrawKind::MarkMesh { draw, packed, .. } => {
                let &(start, count) = self
                    .geometry
                    .mark_mesh_surface_ranges
                    .get(draw as usize)
                    .ok_or(GpuSubmitRefusal::MissingMarkMeshRange { draw })?;
                if count == 0 {
                    return Err(GpuSubmitRefusal::EmptyMarkMeshIndexRange { draw });
                }
                if !self.geometry.mark_mesh_ready() {
                    return Err(GpuSubmitRefusal::WorldVertex(
                        crate::contracts::WorldVertexRefusal::ForeignLayout {
                            source_layout: "exact colour mark-mesh buffers absent",
                        },
                    ));
                }
                (
                    ExactTessBind::MarkMesh,
                    start,
                    count,
                    if packed {
                        asset_iw4::vertex_decl::PACKED_VERTEX_TYPE
                    } else {
                        asset_iw4::vertex_decl::WORLD_VERTEX_TYPE
                    },
                )
            }
            RetainedDrawKind::Glass { draw, .. } => {
                if let Some(cause) = self.extracted.frame.glass_mesh_vertex_refusal {
                    return Err(GpuSubmitRefusal::PackedVertex(cause));
                }
                let &(start, count) = self
                    .geometry
                    .glass_mesh_surface_ranges
                    .get(draw as usize)
                    .ok_or(GpuSubmitRefusal::MissingGlassMeshRange { draw })?;
                if count == 0 {
                    return Err(GpuSubmitRefusal::EmptyGlassMeshIndexRange { draw });
                }
                if !self.geometry.glass_mesh_ready() {
                    return Err(GpuSubmitRefusal::PackedVertex(
                        crate::contracts::PackedVertexRefusal::ForeignLayout {
                            source_layout: "exact colour glass-mesh buffers absent",
                        },
                    ));
                }
                (
                    ExactTessBind::Glass,
                    start,
                    count,
                    asset_iw4::vertex_decl::PACKED_VERTEX_TYPE,
                )
            }
        };

        let (bsp_kind, bsp_run_first, bsp_first_surf, bsp_surf_count) = bsp_draw_source(&kind);
        Ok(PreparedDrawSource {
            input_vertex_type,
            tess,
            start,
            count,
            vertex_type,
            bsp_kind,
            bsp_run_first,
            bsp_first_surf,
            bsp_surf_count,
        })
    }

    fn prepare_ready_hit(
        &mut self,
        item: &RetainedDrawItem,
        executor: &MaterialDrawExecutor,
        target: ExactPrepareTarget,
        source_cache: &mut Option<PreparedDrawSource>,
        dependencies: ShadowProductDependencies,
        out: &mut Vec<PreparedExactDraw>,
    ) -> Result<usize, GpuSubmitRefusal> {
        let execution = executor.execution();
        let surface = item.surface_samplers;
        let after_scene_resolve = matches!(self.textures, PrepareTextureTables::SceneShared { .. })
            && (item.camera_region == Some(asset_iw4::CAMERA_REGION_EMISSIVE)
                || matches!(item.kind, RetainedDrawKind::CodeMesh { .. })
                || matches!(item.kind, RetainedDrawKind::Glass { .. })
                || matches!(item.kind, RetainedDrawKind::MarkMesh { glass: true, .. })
                || execution_binds_code_texture(execution, CODE_TEXTURE_RESOLVED_POST_SUN)
                || execution_binds_code_texture(execution, CODE_TEXTURE_FLOATZ));
        let kind = item.kind;
        let key = item.key;
        let source = if let Some(source) = source_cache
            .as_ref()
            .filter(|source| source.input_vertex_type == execution.vertex_type)
        {
            *source
        } else {
            let source = self.prepare_draw_source(kind, execution.vertex_type, target)?;
            *source_cache = Some(source);
            source
        };
        let PreparedDrawSource {
            tess,
            start,
            count,
            vertex_type,
            bsp_kind,
            bsp_run_first,
            bsp_first_surf,
            bsp_surf_count,
            ..
        } = source;

        let model_lod = match kind {
            RetainedDrawKind::Smodel {
                visibility_slot,
                lod,
                ..
            } if matches!(tess, ExactTessBind::Smodel | ExactTessBind::SmodelSkinned) => {
                Some((visibility_slot, lod))
            }
            _ => None,
        };
        let model_authored_bounds = model_lod
            .filter(|_| self.extracted.frame.exec_frame.portal.is_none())
            .and_then(|(slot, _)| {
                self.extracted
                    .world
                    .static_geometry
                    .smodel_authored_bounds
                    .get(slot as usize)
                    .copied()
            })
            .filter(|b| {
                !b.is_cleared()
                    && b.mid().iter().all(|v| v.is_finite())
                    && b.half().iter().all(|v| v.is_finite() && *v >= 0.0)
            });

        let slice_clip = if !target.forward_z
            && let Some(plane) = self.slice_plane
        {
            let planes = self
                .portal_view
                .and_then(|tag| {
                    portal_scene::entity_slice_planes(
                        &self.extracted.frame.exec_frame,
                        tag,
                        plane,
                        match kind {
                            RetainedDrawKind::XModel {
                                portal_aperture, ..
                            } => portal_aperture,
                            _ => None,
                        },
                    )
                })
                .ok_or(GpuSubmitRefusal::PortalSliceCameraMissing)?;
            let key = std::array::from_fn(|i| planes[i / 4][i % 4].to_bits());
            Some(Arc::clone(self.slice_groups.entry(key).or_insert_with(
                || {
                    Arc::new(portal_scene::clip_planes_group(
                        self.device.wgpu_device(),
                        planes,
                    ))
                },
            )))
        } else {
            None
        };
        let exit_clip = if target.forward_z {
            self.slice_plane
                .map(|_| portal_scene::exit_clip_mode(self.device.wgpu_device()))
        } else if slice_clip.is_some() {
            Some(portal_scene::exit_clip_mode(self.device.wgpu_device()))
        } else {
            self.portal_view
                .and_then(|tag| tag.checked_sub(1).map(|view| (tag, view)))
                .and_then(|(tag, view)| {
                    self.extracted
                        .frame
                        .exec_frame
                        .world_cameras
                        .get(view as usize)
                        .and_then(Option::as_ref)
                        .and_then(|c| c.exit_plane_clip)
                        .map(|_| tag)
                })
                .and_then(|tag| {
                    let mode = portal_scene::exit_clip_mode(self.device.wgpu_device());
                    if mode == d3d9_sm3::ExitClipMode::FragmentDiscard
                        && portal_scene::exit_class(self.extracted, tag, &kind)
                            == portal_scene::ExitClass::Inside
                    {
                        None
                    } else {
                        Some(mode)
                    }
                })
        };
        let static_geometry = &self.extracted.world.static_geometry;
        let cull_bounds = match kind {
            RetainedDrawKind::World {
                surf, run, run_off, ..
            } if identity_placement_kind(&kind) => {
                let rows = &static_geometry.world_draw_rows;
                if run <= 1 {
                    if target.forward_z {
                        static_geometry
                            .world_authored_bounds
                            .get(usize::from(surf))
                            .copied()
                            .filter(|bounds| {
                                !bounds.is_cleared()
                                    && bounds.half().iter().all(|v| v.is_finite() && *v >= 0.0)
                                    && bounds.mid().iter().all(|v| v.is_finite())
                            })
                            .map(|bounds| (bounds.mins(), bounds.maxs()))
                    } else {
                        rows.get(usize::from(surf))
                            .and_then(asset_world::StaticDrawRow::bounds)
                    }
                } else if !target.forward_z {
                    // The producer run is a span in the surface-ID table, not
                    // necessarily consecutive IDs. Every member must contribute
                    // a valid bound; otherwise leave the whole draw unbounded.
                    let table = &self.extracted.frame.frame_products.0.world_run_surfs;
                    let start = run_off as usize;
                    table
                        .get(start..start.saturating_add(usize::from(run)))
                        .and_then(|surfs| {
                            let mut lo = [f32::INFINITY; 3];
                            let mut hi = [f32::NEG_INFINITY; 3];
                            for &id in surfs {
                                let (a, b) = rows.get(usize::from(id))?.bounds()?;
                                for axis in 0..3 {
                                    lo[axis] = lo[axis].min(a[axis]);
                                    hi[axis] = hi[axis].max(b[axis]);
                                }
                            }
                            Some((lo, hi))
                        })
                } else {
                    None
                }
            }
            RetainedDrawKind::Smodel {
                surface,
                world_from_local,
                ..
            } if matches!(tess, ExactTessBind::Smodel | ExactTessBind::SmodelSkinned) => {
                static_geometry
                    .smodel_draw_rows
                    .get(surface as usize)
                    .and_then(asset_world::StaticDrawRow::bounds)
                    .map(|(lo, hi)| transform_aabb(lo, hi, world_from_local))
            }
            RetainedDrawKind::XModel { cull_bounds, .. } => cull_bounds,
            _ => None,
        };
        append_with_rollback(out, |out| {
            for (pass_index, executable) in execution.iter_passes().enumerate() {
                debug_assert_eq!(
                    executable.port.vertex_type, vertex_type,
                    "ExecutablePass.port was admitted for a different tess vertex type"
                );
                let pipeline_res = self.pipeline_res;
                let port_index = pipeline_res.by_id.get(&executable.port).copied().ok_or(
                    GpuSubmitRefusal::NoExactPort {
                        pair: executable.shader_pair,
                    },
                )?;
                let host_state = GfxPassState::from_prepared(executable.state);
                let state0 = host_state.apply_change_state_0_host(false);
                let state1 = host_state.apply_change_state_1_host();
                let color = exact_colour_target_format(target.color, state0.srgb_write);
                let pipeline_key = ExactColourPipelineKey {
                    target: color,
                    depth_format: target.depth,
                    samples: target.samples,
                    state0,
                    state1,
                    port: executable.port,
                    mark_mesh: tess == ExactTessBind::MarkMesh
                        && vertex_type == asset_iw4::vertex_decl::PACKED_VERTEX_TYPE,
                    forward_z: target.forward_z,
                    portal_stencil: !target.forward_z && self.portal_view.unwrap_or(0) != 0,
                    exit_clip,
                };

                let Some(pipeline) = self.registry.slot(&pipeline_key) else {
                    diag::warn_once!(
                        World,
                        "material pipeline absent from cooked admission: {pipeline_key:?}"
                    );
                    return Err(GpuSubmitRefusal::PipelineMissing);
                };
                let port_gpu = &pipeline_res.ports[port_index];
                let bound_textures =
                    self.bind_hit_textures(executable, surface, after_scene_resolve)?;
                let BoundTextureSlots {
                    chunk: texture_chunk,
                    words: texture_slots,
                } = bound_textures;
                // Shadow placement is applied after preparation, independently for each
                // light and object. Its unplaced banks belong to the prepared draw.
                let unplaced_shadow = matches!(self.textures, PrepareTextureTables::Shadow { .. });
                let gpu_owner = self
                    .resident_constant_owner
                    .filter(|_| matches!(tess, ExactTessBind::Smodel | ExactTessBind::World));
                let (constants, constant_base, resident_constant) =
                    if (identity_placement_kind(&kind) && gpu_owner.is_none()) || unplaced_shadow {
                        let constants = self
                            .bank_intern
                            .pack(&port_gpu.port, executable)
                            .map_err(GpuSubmitRefusal::ConstantPack)?;
                        match self.arena.as_deref_mut() {
                            Some(arena) => {
                                (None, Some(arena.base_for(&constants, &texture_slots)), None)
                            }
                            None => (Some(constants), None, None),
                        }
                    } else if let Some(arena) = self.arena.as_deref_mut() {
                        let (base, resident) = arena
                            .append_hit(
                                &port_gpu.port,
                                executable,
                                &texture_slots,
                                PlacedConstants {
                                    drawsurf_key: key,
                                    execution_pass_index: pass_index as u32,
                                    placement_domain: (u32::from(self.portal_view.unwrap_or(0))
                                        << 16)
                                        | u32::from(self.instance),
                                    gpu_owner,
                                },
                            )
                            .map_err(GpuSubmitRefusal::ConstantPack)?;
                        (None, Some(base), resident)
                    } else {
                        let packed = port_gpu
                            .port
                            .pack_hit(executable)
                            .map_err(GpuSubmitRefusal::ConstantPack)?;
                        (Some(Arc::new(packed)), None, None)
                    };
                let portal_tag = self
                    .portal_view
                    .unwrap_or_else(|| portal_draw_tag(&self.extracted.frame.exec_frame, &kind));
                let (depth_min, depth_max) = if target.forward_z {
                    (0.0, 1.0)
                } else {
                    reverse_z_viewport_depth(depth_range_type_for_draw(&kind, key))
                };
                let aperture = match kind {
                    RetainedDrawKind::XModel {
                        portal_aperture, ..
                    } => portal_aperture,
                    _ => None,
                };
                let plane = self.slice_plane;
                out.push(PreparedExactDraw {
                    slice_clip: slice_clip.clone(),
                    portal_slice: (plane.is_some() || aperture.is_some())
                        .then(|| Arc::new(PortalDrawSlice { plane, aperture })),
                    after_scene_resolve,
                    pipeline,
                    port: executable.port,
                    constants,
                    constant_base,
                    resident_constant,
                    texture_slots,
                    texture_chunk,
                    start,
                    count,
                    tess,
                    depth_min,
                    depth_max,
                    state: GfxPassState::from_prepared(executable.state),
                    ring_epoch: 0,
                    bsp_kind,
                    bsp_run_first,
                    bsp_first_surf,
                    bsp_surf_count,
                    shadow_dependencies: dependencies,

                    indirect_arg: None,
                    cull_bounds,
                    model_authored_bounds,
                    model_lod,
                    camera_lod_variants: None,
                    arena_lane: 0,
                    portal_tag,
                });
            }
            Ok(())
        })
    }
}

fn transform_aabb(lo: [f32; 3], hi: [f32; 3], m: Mat4) -> ([f32; 3], [f32; 3]) {
    let center = glam::Vec3::new(
        (lo[0] + hi[0]) * 0.5,
        (lo[1] + hi[1]) * 0.5,
        (lo[2] + hi[2]) * 0.5,
    );
    let extents = glam::Vec3::new(
        (hi[0] - lo[0]) * 0.5,
        (hi[1] - lo[1]) * 0.5,
        (hi[2] - lo[2]) * 0.5,
    );
    let c = m.transform_point3(center);
    let cols = m.to_cols_array_2d();
    let ex =
        cols[0][0].abs() * extents.x + cols[1][0].abs() * extents.y + cols[2][0].abs() * extents.z;
    let ey =
        cols[0][1].abs() * extents.x + cols[1][1].abs() * extents.y + cols[2][1].abs() * extents.z;
    let ez =
        cols[0][2].abs() * extents.x + cols[1][2].abs() * extents.y + cols[2][2].abs() * extents.z;
    (
        [c.x - ex, c.y - ey, c.z - ez],
        [c.x + ex, c.y + ey, c.z + ez],
    )
}

pub(super) fn shared_material_layouts() -> &'static [crate::resources::pipeline::BindingLayout; 2] {
    static LAYOUTS: std::sync::OnceLock<[crate::resources::pipeline::BindingLayout; 2]> =
        std::sync::OnceLock::new();
    LAYOUTS.get_or_init(|| {
        let entries = asset_material::runtime::standard_pass_bind_entries();
        let (constants, textures): (Vec<_>, Vec<_>) =
            entries.into_iter().partition(|entry| entry.group == 0);
        [
            bind_group_layout_from_entries("iw4_exact_colour_constants", &constants, true),
            bind_group_layout_from_entries("iw4_exact_colour_textures", &textures, true),
        ]
    })
}

fn texture_table_layout(
    pipeline: &ExactColourPipeline,
) -> Option<&crate::resources::pipeline::BindingLayout> {
    (!pipeline.ports.is_empty()).then(|| &shared_material_layouts()[1])
}

fn prepare_constant_bases<'a>(
    draws: &mut [PreparedExactDraw],
    packed: &mut ArenaPack,
    pipeline: &'a ExactColourPipeline,
) -> Option<&'a crate::resources::pipeline::BindingLayout> {
    for draw in draws.iter_mut() {
        if draw.constant_base.is_none()
            && let Some(ref constants) = draw.constants
        {
            draw.constant_base = Some(packed.base_for(constants, &draw.texture_slots));
        }
    }
    // Upload may replace the backing buffer and invalidate an existing bind
    // group. Supply its layout even when that group is valid before upload.
    draws.iter().find_map(|draw| {
        pipeline
            .get(draw.port)
            .map(|_| &shared_material_layouts()[0])
    })
}

#[derive(Default)]
struct ColourState {
    geometry: ExactColourGeometry,
    skin: skinning::SkinGpu,
    resolved_scene: super::resolved_scene::ResolvedScene,
    pipeline: ExactColourPipeline,
    binding_cache: ExactColourBindingCache,
    shadow_binding: ExactShadowBindingCache,
    shadow_table: ShadowTextureTable,
    texture_table: SceneTextureTables,
    kicked: ExactPipelineKickCache,
    registry: ExactPipelineRegistry,
    constant_arena: ExactConstantArena,
    shadowmap: ShadowmapSunGpu,
    spotmap: ShadowmapSpotGpu,
    shadow_arena: ShadowmapSunArena,
    spot_arena: ShadowmapSpotArena,
    scratch: ColourSubmitScratch,
    shadow_scratch: ShadowSubmitScratch,
    cam: CameraPrepareState,
    installed: prepare_camera::InstalledColourPass,
    indirect: indirect::ExactIndirectDraws,
    gpu_cull: gpu_cull::GpuFrustumCuller,
    compact: indirect_compact::GpuIndirectCompactor,
    hiz: hiz::HiZCuller,
    static_draws: SunStaticPreparation,
}

#[derive(Default)]
struct ColourPass {
    state: ColourState,
}
impl super::NativeScenePass for ColourPass {
    fn reset(&mut self) {
        self.state = ColourState::default();
    }
    fn prepare_assets(&mut self, shared: &mut super::NativeRenderShared) {
        pipeline::init_or_update_pipeline(Some(&shared.installed_world), &mut self.state.pipeline);
    }
    fn upload(
        &mut self,
        shared: &mut super::NativeRenderShared,
        gpu: &crate::contracts::device::NativeGpuHandles,
        pending: &mut crate::resources::commands::CommandBatch,
    ) {
        upload_exact_geometry(
            pending,
            &shared.frame,
            &mut self.state.geometry,
            SkinningDispatch {
                skin: &mut self.state.skin,
                support: &shared.skin_support,
                failure: &mut shared.skin_failure,
            },
            &gpu.device,
            &gpu.queue,
        );
    }
    fn prepare(
        &mut self,
        shared: &mut super::NativeRenderShared,
        views: &crate::contracts::native_camera::NativeFrameViews,
        gpu: &crate::contracts::device::NativeGpuHandles,
    ) {
        pipeline::kick_extracted_colour_pipelines(
            views,
            Some(&shared.frame),
            &gpu.device,
            &mut self.state.registry,
            &self.state.pipeline,
            &mut self.state.kicked,
            &mut shared.warmup,
        );
        prepare_camera::install_shared_colour_pass(
            views,
            &shared.frame,
            &gpu.device,
            &mut shared.uploaded,
            &mut self.state,
            &shared.postfx,
            shared.floatz.as_mut().expect("native depth resolve"),
        );
        prepare_camera::prepare_colour_lanes(
            views,
            &shared.frame,
            &mut self.state,
            gpu,
            &shared.uploaded,
        );
    }
    fn record(
        &mut self,
        shared: &mut super::NativeRenderShared,
        _id: crate::contracts::native_camera::NativeViewId,
        view: &crate::contracts::native_camera::FrameCamera,
        context: &mut RenderContext,
        gpu: &crate::contracts::device::NativeGpuHandles,
    ) {
        record::draw_exact_colour(shared, &mut self.state, view, context, gpu);
    }
    fn retire(&mut self, queue: &NativeQueue) {
        skinning::retire_submitted_buffers(&mut self.state.skin, queue);
    }
}

pub(super) fn new_pass() -> Box<dyn super::NativeScenePass> {
    Box::new(ColourPass::default())
}

/// The atlas world tag of a draw (`crate::contracts::PortalView::surface_tag`):
/// its world plus one, or 0 for a draw of no world.
pub(super) fn portal_draw_tag(
    frame: &crate::contracts::MaterialExecFrame,
    kind: &RetainedDrawKind,
) -> u8 {
    frame.portal.as_ref().map_or(0, |view| match *kind {
        RetainedDrawKind::World { surf, .. } => view.surface_tag(u32::from(surf)),
        RetainedDrawKind::Smodel {
            owner_world_from_local,
            ..
        } => view.point_tag(owner_world_from_local.w_axis.truncate().to_array()),
        RetainedDrawKind::XModel {
            world_from_local, ..
        } => view.point_tag(world_from_local.w_axis.truncate().to_array()),
        _ => 0,
    })
}

/// The native single-camera path does not allocate a tag list per draw.
pub(super) enum PortalDrawTags {
    Single(Option<u8>),
    Multiple(std::vec::IntoIter<u8>),
}

impl Iterator for PortalDrawTags {
    type Item = u8;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Single(tag) => tag.take(),
            Self::Multiple(tags) => tags.next(),
        }
    }
}

/// Distinct unfolded views may draw the same physical world more than once.
pub(super) fn portal_draw_tags(
    frame: &crate::contracts::MaterialExecFrame,
    kind: &RetainedDrawKind,
    run_surfaces: &[u16],
    key: u64,
) -> PortalDrawTags {
    if frame.portal.is_none() || is_viewmodel_colour_draw(kind, key) {
        return PortalDrawTags::Single(Some(0));
    }
    let tag = portal_draw_tag(frame, kind);
    match (frame.portal.as_ref(), tag.checked_sub(1)) {
        (Some(view), Some(world)) => PortalDrawTags::Multiple(
            view.draw_views(usize::from(world))
                .into_iter()
                .filter(|&tag| {
                    view.visibility
                        .get(usize::from(tag - 1))
                        .and_then(Option::as_ref)
                        .is_some_and(|visible| visible.admits(kind, run_surfaces))
                })
                .collect::<Vec<_>>()
                .into_iter(),
        ),
        _ => PortalDrawTags::Single(Some(0)),
    }
}

pub use portal_scene::exit_clip_mode;
