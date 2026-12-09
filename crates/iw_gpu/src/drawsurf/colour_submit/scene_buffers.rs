//! Frequency-separated GPU scene buffers shared by camera, portals, sun shadows,
//! and spot shadows:
//!   @group(0) @binding(0): sm3_constants (immutable material banks + dynamic flat tail)
//!   @group(0) @binding(1): sm3_material_slots (immutable texture/sampler slot table)
//!   @group(0) @binding(2): sm3_view (Sm3ViewGlobals per view/pass)
//!   @group(0) @binding(3): sm3_draws (Sm3DrawInstance[] static resident + dynamic tail)
//!   @group(0) @binding(4): sm3_lights (Sm3SceneLight[] per frame)
use crate::contracts::code_math::{
    camera_relative_view_projection, code_transpose_matrix_row4, float4_bits,
};
use crate::contracts::{
    MaterialExecFrame, NativeDevice, NativeQueue, RetainedDrawKind, SunShadowPartition,
    host_viewmodel_render_fx_flags,
};
use crate::drawsurf::AdmittedExactPort;
use crate::drawsurf::backend::overlay::{
    CODE_LIGHT_DIFFUSE, CODE_LIGHT_FALLOFF_PLACEMENT, CODE_LIGHT_POSITION, CODE_LIGHT_SPECULAR,
    CODE_LIGHT_SPOTDIR, CODE_LIGHT_SPOTFACTORS, CODE_SHADOWMAP_LOOKUP_TRANSPOSE,
    CODE_SHADOWMAP_POLYGON_OFFSET, CODE_SPOT_SHADOWMAP_PIXEL_ADJUST, CODE_TRANSPOSE_PROJECTION,
    CODE_TRANSPOSE_VIEW_PROJECTION, UNSHADOWED_SPOT_LOOKUP, tess_base_lighting_handle,
};
use crate::drawsurf::exact_pipeline::ExactPipelineRegistry;
use crate::drawsurf::gpu_prepare::ConstantPackRefusal;
use asset_material::runtime::{
    ExecutablePassView, MaterialGenerationId, PackedLocalSamplers, PortId, RuntimeCodeSources,
};
use frame::collections::HashMap;
use glam::{Mat4, Vec3};
use std::sync::Arc;
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, Buffer, BufferDescriptor, BufferUsages,
};

pub(super) const DRAW_FLAG_VIEWMODEL: u32 = d3d9_sm3::DRAW_FLAG_VIEWMODEL;

/// Matches `struct Sm3DrawInstance` in `d3d9_sm3::STRUCTURED_SCENE_WGSL_DECLS`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct GpuDrawInstance {
    pub world_from_local: [[f32; 4]; 4],
    pub lighting_coords: [f32; 4],
    pub light_probe_ambient: [f32; 4],
    pub mat_const_base: u32,
    pub mat_slot_base: u32,
    pub light_index: u32,
    pub flags: u32,
}
const _: () = assert!(std::mem::size_of::<GpuDrawInstance>() == 112);

/// Matches `struct Sm3SceneLight` in `d3d9_sm3::STRUCTURED_SCENE_WGSL_DECLS`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct GpuSceneLight {
    pub position: [f32; 4],
    pub diffuse: [f32; 4],
    pub specular: [f32; 4],
    pub spot_dir: [f32; 4],
    pub spot_factors: [f32; 4],
    pub falloff_placement: [f32; 4],
    pub spot_pixel_adjust: [f32; 4],
    pub spot_shadow_slot: [u32; 4],
    pub shadow_lookup: [[f32; 4]; 4],
}
const _: () = assert!(std::mem::size_of::<GpuSceneLight>() == 192);

/// Fixed prefix of `struct Sm3ViewGlobals` in `d3d9_sm3::STRUCTURED_SCENE_WGSL_DECLS`.
/// Followed immediately in the same storage buffer by `code_consts: array<vec4<f32>>`.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct GpuViewHeader {
    pub clip_from_world: [[f32; 4]; 4],
    pub view_from_world: [[f32; 4]; 4],
    pub viewmodel_clip_from_world: [[f32; 4]; 4],
    pub viewmodel_view_proj_rows: [[f32; 4]; 4],
    pub view_origin: [f32; 4],
    pub matrices: [[f32; 4]; 80],
}
const _: () = assert!(std::mem::size_of::<GpuViewHeader>() == 1552);

impl Default for GpuViewHeader {
    fn default() -> Self {
        bytemuck::Zeroable::zeroed()
    }
}

const MIN_VIEW_CODE_CONSTS: usize = 0x84;
const INITIAL_STATIC_CONST_ROWS: u32 = 65_536;
const INITIAL_STATIC_DRAW_RESERVE: u32 = 8_192;

fn storage_buf(device: &NativeDevice, label: &'static str, bytes: u64) -> Buffer {
    device.create_buffer(&BufferDescriptor {
        label: Some(label),
        size: bytes.max(16).next_multiple_of(16),
        usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn bits_to_f4(words: [u32; 4]) -> [f32; 4] {
    bytemuck::cast(words)
}

fn code_world_from_local(kind: &RetainedDrawKind) -> Mat4 {
    match *kind {
        RetainedDrawKind::Smodel {
            stream: Some(lighting_iw4::SmodelSurfPath::Skinned),
            ..
        } => Mat4::IDENTITY,
        RetainedDrawKind::World {
            world_from_local, ..
        }
        | RetainedDrawKind::Smodel {
            world_from_local, ..
        }
        | RetainedDrawKind::XModel {
            world_from_local, ..
        } => world_from_local,
        _ => Mat4::IDENTITY,
    }
}

fn draw_light_index(draw_key: u64, primary_light_count: usize) -> u32 {
    let sl = dpvs_iw4::GfxDrawSurf { packed: draw_key }.scene_light_index();
    if sl != 0 && usize::from(sl) < primary_light_count {
        1 + u32::from(sl)
    } else {
        0
    }
}

/// Only dual-view targets may require shader-side conversion.
pub(super) fn srgb_output_flags(
    raw_format: wgpu::TextureFormat,
    pass_format: wgpu::TextureFormat,
    srgb_write: bool,
) -> u32 {
    if raw_format.add_srgb_suffix() == raw_format {
        return 0;
    }
    match (srgb_write, pass_format != raw_format) {
        (true, false) => d3d9_sm3::DRAW_FLAG_SRGB_ENCODE,
        (false, true) => d3d9_sm3::DRAW_FLAG_SRGB_DECODE,
        _ => 0,
    }
}

pub(super) fn build_draw_instance(
    kind: &RetainedDrawKind,
    draw_key: u64,
    inv_image_height: Option<f32>,
    has_viewmodel_clip: bool,
    primary_light_count: usize,
    mat_const_base: u32,
    mat_slot_base: u32,
) -> GpuDrawInstance {
    let world_from_local = code_world_from_local(kind);
    let (lighting_handle, packed_lighting) = match *kind {
        RetainedDrawKind::Smodel {
            lighting_handle,
            packed_lighting,
            ..
        }
        | RetainedDrawKind::XModel {
            lighting_handle,
            packed_lighting,
            ..
        } => (Some(lighting_handle), packed_lighting),
        RetainedDrawKind::Glass {
            lighting_handle, ..
        }
        | RetainedDrawKind::MarkMesh {
            lighting_handle, ..
        } => (Some(lighting_handle), None),
        _ => (None, None),
    };
    let lighting_coords = lighting_handle
        .and_then(|handle| {
            let inv_h = inv_image_height?;
            lighting_iw4::model_lighting_coords_from_handle(
                tess_base_lighting_handle(handle),
                inv_h,
            )
            .map(|c| c.as_array())
        })
        .unwrap_or([0.0; 4]);
    let light_probe_ambient = packed_lighting
        .map(lighting_iw4::light_probe_ambient_from_packed)
        .unwrap_or([0.35, 0.35, 0.35, 1.0]);
    let is_viewmodel = has_viewmodel_clip
        && match *kind {
            RetainedDrawKind::XModel { .. } => {
                host_viewmodel_render_fx_flags(
                    dpvs_iw4::GfxDrawSurf { packed: draw_key }.object_id(),
                ) != 0
            }
            RetainedDrawKind::CodeMesh { viewmodel, .. } => viewmodel,
            _ => false,
        };
    let light_index = draw_light_index(draw_key, primary_light_count);
    GpuDrawInstance {
        world_from_local: world_from_local.to_cols_array_2d(),
        lighting_coords,
        light_probe_ambient,
        mat_const_base,
        mat_slot_base,
        light_index,
        flags: if is_viewmodel { DRAW_FLAG_VIEWMODEL } else { 0 },
    }
}

pub(super) fn uber_packed_sampler_map(
    port: &AdmittedExactPort,
    local_samplers: Option<&PackedLocalSamplers>,
) -> [u32; 4] {
    let none = asset_material::runtime::uber::UBER_SLOT_NONE;
    let mut color_slot = none;
    let mut normal_slot = none;
    let mut spec_slot = none;
    let mut lm_prim_slot = none;
    let mut lm_sec_slot = none;
    let mut ml3d_slot = none;
    let mut probe_slot = none;
    let mut first_mat_2d = none;
    let local_lanes = local_samplers.map(|s| s.lanes.as_slice()).unwrap_or(&[]);

    for (idx, binding) in port.abi.samplers.iter().enumerate() {
        let slot_u32 = idx as u32;
        match binding.source {
            asset_material::runtime::SamplerSource::SurfacePrimaryLightmap => {
                if lm_prim_slot == none {
                    lm_prim_slot = slot_u32;
                }
            }
            asset_material::runtime::SamplerSource::SurfaceSecondaryLightmap => {
                if lm_sec_slot == none {
                    lm_sec_slot = slot_u32;
                }
            }
            asset_material::runtime::SamplerSource::CodeTexture { index }
                if index == u32::from(lighting_iw4::TEXTURE_SRC_CODE_MODEL_LIGHTING) =>
            {
                if ml3d_slot == none {
                    ml3d_slot = slot_u32;
                }
            }
            asset_material::runtime::SamplerSource::SurfaceReflectionProbe => {
                if probe_slot == none {
                    probe_slot = slot_u32;
                }
            }
            asset_material::runtime::SamplerSource::MaterialTexture { name_hash }
                if binding.dimension == d3d9_sm3::SamplerTextureDimension::D2 =>
            {
                if first_mat_2d == none {
                    first_mat_2d = slot_u32;
                }
                if let Some(local) = local_lanes
                    .iter()
                    .find(|l| l.register == binding.register || l.name_hash == name_hash)
                {
                    match local.texture.semantic {
                        asset_material::runtime::uber::UBER_TS_COLOR_MAP if color_slot == none => {
                            color_slot = slot_u32;
                        }
                        asset_material::runtime::uber::UBER_TS_NORMAL_MAP
                            if normal_slot == none =>
                        {
                            normal_slot = slot_u32;
                        }
                        asset_material::runtime::uber::UBER_TS_SPECULAR_MAP
                            if spec_slot == none =>
                        {
                            spec_slot = slot_u32;
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if color_slot == none {
        color_slot = first_mat_2d;
    }
    [
        (color_slot & 0xFFFF) | ((normal_slot & 0xFFFF) << 16),
        (spec_slot & 0xFFFF) | ((lm_prim_slot & 0xFFFF) << 16),
        (lm_sec_slot & 0xFFFF) | ((ml3d_slot & 0xFFFF) << 16),
        probe_slot & 0xFFFF,
    ]
}

/// Stable GPU offsets for resolved material texture/sampler bindings.
pub(super) struct MaterialSlotRows {
    rows: Vec<u32>,
    index: HashMap<Arc<[u32]>, u32>,
}

impl Default for MaterialSlotRows {
    fn default() -> Self {
        Self {
            rows: vec![0],
            index: HashMap::default(),
        }
    }
}

impl MaterialSlotRows {
    pub(super) fn intern(&mut self, slots: &Arc<[u32]>) -> u32 {
        if slots.is_empty() {
            return 0;
        }
        if let Some(&base) = self.index.get(slots.as_ref()) {
            return base;
        }
        let base = u32::try_from(self.rows.len()).expect("material slot index fits u32");
        self.rows.extend_from_slice(slots);
        self.index.insert(Arc::clone(slots), base);
        base
    }

    pub(super) fn rows(&self) -> &[u32] {
        &self.rows
    }
}

pub(super) fn pack_view_globals(
    clip_from_world: Mat4,
    view_from_world: Mat4,
    viewmodel_clip_from_world: Option<Mat4>,
    view_origin: Vec3,
    code_sources: &RuntimeCodeSources,
    out: &mut Vec<u8>,
) {
    let vm_clip = viewmodel_clip_from_world.unwrap_or(clip_from_world);
    let vm_vp = code_transpose_matrix_row4(camera_relative_view_projection(vm_clip, view_origin));
    let mut header = GpuViewHeader {
        clip_from_world: clip_from_world.to_cols_array_2d(),
        view_from_world: view_from_world.to_cols_array_2d(),
        viewmodel_clip_from_world: vm_clip.to_cols_array_2d(),
        viewmodel_view_proj_rows: vm_vp.map(bits_to_f4),
        view_origin: [view_origin.x, view_origin.y, view_origin.z, 1.0],
        matrices: [[0.0; 4]; 80],
    };
    let mut max_code = MIN_VIEW_CODE_CONSTS;
    for (index, _) in code_sources.live_constants() {
        let idx = usize::from(index);
        if idx + 1 > max_code {
            max_code = idx + 1;
        }
    }
    let header_len = std::mem::size_of::<GpuViewHeader>();
    let total_len = header_len + max_code * 16;
    out.clear();
    out.resize(total_len, 0);
    let code_words: &mut [[u32; 4]] = bytemuck::cast_slice_mut(&mut out[header_len..]);
    for (index, rows) in code_sources.live_constants() {
        if (0x4c..=0x5f).contains(&index) {
            let base = usize::from(index - 0x4c) * 4;
            for (r, &word) in rows.iter().take(4).enumerate() {
                header.matrices[base + r] = bits_to_f4(word);
            }
        }
        if let Some(&row0) = rows.first() {
            code_words[usize::from(index)] = row0;
        }
    }
    out[..header_len].copy_from_slice(bytemuck::bytes_of(&header));
}

pub(super) fn pack_sun_shadow_view_globals(
    partition: &SunShadowPartition,
    view_origin: Vec3,
    base_code_sources: &RuntimeCodeSources,
    out: &mut Vec<u8>,
) {
    pack_view_globals(
        partition.clip_from_world,
        Mat4::IDENTITY,
        None,
        view_origin,
        base_code_sources,
        out,
    );
    let header_len = std::mem::size_of::<GpuViewHeader>();
    let header: &mut GpuViewHeader = bytemuck::from_bytes_mut(&mut out[..header_len]);
    let proj = code_transpose_matrix_row4(partition.projection);
    let vp = code_transpose_matrix_row4(camera_relative_view_projection(
        partition.clip_from_world,
        view_origin,
    ));
    for r in 0..4 {
        header.matrices[usize::from(CODE_TRANSPOSE_PROJECTION - 0x4c) * 4 + r] =
            bits_to_f4(proj[r]);
        header.matrices[usize::from(CODE_TRANSPOSE_VIEW_PROJECTION - 0x4c) * 4 + r] =
            bits_to_f4(vp[r]);
    }
    let code_words: &mut [[u32; 4]] = bytemuck::cast_slice_mut(&mut out[header_len..]);
    code_words[usize::from(CODE_SHADOWMAP_POLYGON_OFFSET)] = float4_bits(partition.polygon_offset);
}

pub(super) fn pack_spot_shadow_view_globals(
    parms: &lighting_iw4::SpotShadowViewParms,
    view_origin: Vec3,
    base_code_sources: &RuntimeCodeSources,
    out: &mut Vec<u8>,
) {
    let clip_from_world = Mat4::from_cols_array(&parms.view_projection)
        * Mat4::from_translation(-Vec3::from_array(parms.origin));
    pack_view_globals(
        clip_from_world,
        Mat4::IDENTITY,
        None,
        view_origin,
        base_code_sources,
        out,
    );
    let header_len = std::mem::size_of::<GpuViewHeader>();
    let header: &mut GpuViewHeader = bytemuck::from_bytes_mut(&mut out[..header_len]);
    let proj = code_transpose_matrix_row4(Mat4::from_cols_array(&parms.projection));
    let vp = code_transpose_matrix_row4(camera_relative_view_projection(
        clip_from_world,
        view_origin,
    ));
    for r in 0..4 {
        header.matrices[usize::from(CODE_TRANSPOSE_PROJECTION - 0x4c) * 4 + r] =
            bits_to_f4(proj[r]);
        header.matrices[usize::from(CODE_TRANSPOSE_VIEW_PROJECTION - 0x4c) * 4 + r] =
            bits_to_f4(vp[r]);
    }
}

fn pack_spot_shadow(
    entry: &mut GpuSceneLight,
    active: Option<(u16, crate::contracts::SpotShadowReceiver)>,
) {
    let (index, lookup, adjust) = match active {
        Some((index, receiver)) => (
            index,
            bytemuck::cast(receiver.lookup),
            receiver.pixel_adjust,
        ),
        None => (
            super::super::texture_table::SPOT_FALLBACK_INDEX,
            UNSHADOWED_SPOT_LOOKUP,
            [0.0; 4],
        ),
    };
    entry.spot_shadow_slot = [u32::from(index), 0, 0, 0];
    entry.shadow_lookup = lookup;
    entry.spot_pixel_adjust = adjust;
}

fn base_scene_light(code_sources: &RuntimeCodeSources) -> GpuSceneLight {
    let word = |index: u16, row: u16| {
        code_sources
            .constant_word(index, row)
            .map(bits_to_f4)
            .unwrap_or([0.0; 4])
    };
    let mut base = GpuSceneLight {
        position: word(CODE_LIGHT_POSITION, 0),
        diffuse: word(CODE_LIGHT_DIFFUSE, 0),
        specular: word(CODE_LIGHT_SPECULAR, 0),
        spot_dir: word(CODE_LIGHT_SPOTDIR, 0),
        spot_factors: word(CODE_LIGHT_SPOTFACTORS, 0),
        falloff_placement: word(CODE_LIGHT_FALLOFF_PLACEMENT, 0),
        ..Default::default()
    };
    pack_spot_shadow(&mut base, None);
    base
}

pub(super) fn pack_scene_lights(
    frame: &MaterialExecFrame,
    code_sources: &RuntimeCodeSources,
    eye: Vec3,
    spot_indices: &[Option<u16>],
    out: &mut Vec<GpuSceneLight>,
) {
    out.clear();
    let base = base_scene_light(code_sources);
    out.push(base);
    for (idx, light_def) in frame.primary_lights.iter().enumerate() {
        let mut entry = base;
        let sl = idx as u8;
        let packed = lighting_iw4::pack_shadowable_light(
            sl,
            Some(light_def),
            [eye.x, eye.y, eye.z],
            lighting_iw4::R_COLOR_SCALE_DEFAULT,
            lighting_iw4::R_COLOR_SCALE_DEFAULT,
        );
        match packed {
            lighting_iw4::ShadowableLightPack::Unchanged => {}
            lighting_iw4::ShadowableLightPack::Dir {
                position,
                diffuse,
                specular,
            } => {
                entry.position = position;
                entry.diffuse = diffuse;
                entry.specular = specular;
            }
            lighting_iw4::ShadowableLightPack::Omni {
                position,
                diffuse,
                specular,
                spot_dir,
                falloff_placement,
            } => {
                entry.position = position;
                entry.diffuse = diffuse;
                entry.specular = specular;
                entry.spot_dir = spot_dir;
                if let Some(fp) = falloff_placement {
                    entry.falloff_placement = fp;
                }
            }
            lighting_iw4::ShadowableLightPack::Spot {
                position,
                diffuse,
                specular,
                spot_dir,
                spot_factors,
                falloff_placement,
            } => {
                entry.position = position;
                entry.diffuse = diffuse;
                entry.specular = specular;
                entry.spot_dir = spot_dir;
                entry.spot_factors = spot_factors;
                if let Some(fp) = falloff_placement {
                    entry.falloff_placement = fp;
                }
            }
        }
        if let Some(overlay) = frame.local_light_bindings.get(idx) {
            for &(code, words) in overlay.rows() {
                let v = bits_to_f4(words);
                match code {
                    CODE_LIGHT_POSITION => entry.position = v,
                    CODE_LIGHT_DIFFUSE => entry.diffuse = v,
                    CODE_LIGHT_SPECULAR => entry.specular = v,
                    CODE_LIGHT_SPOTDIR => entry.spot_dir = v,
                    CODE_LIGHT_SPOTFACTORS => entry.spot_factors = v,
                    CODE_LIGHT_FALLOFF_PLACEMENT => entry.falloff_placement = v,
                    _ => {}
                }
            }
        }
        let active = spot_indices
            .get(idx)
            .copied()
            .flatten()
            .zip(frame.spot_receivers.get(idx).copied().flatten());
        pack_spot_shadow(&mut entry, active);
        out.push(entry);
    }
}

#[derive(Default)]
struct GpuViewSlot {
    buffer: Option<Buffer>,
    capacity: u64,
    bind_group: Option<BindGroup>,
    bound_epoch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum MaterialConstKey {
    LocalBanks(usize),
    Uber(PortId, usize),
}

pub(super) struct SceneGpuBuffers {
    pub(super) generation: MaterialGenerationId,
    // @binding(0): sm3_constants (static immutable material prefix + dynamic flat tail)
    static_const_bytes: Vec<u8>,
    static_const_index: HashMap<MaterialConstKey, u32>,
    static_const_uploaded: usize,
    static_const_reserved_rows: u32,
    dynamic_flat_bytes: Vec<u8>,
    constants_buf: Option<Buffer>,
    constants_cap: u64,

    // @binding(1): sm3_material_slots (immutable append-only)
    material_slots: MaterialSlotRows,
    material_slots_uploaded: usize,
    material_slots_buf: Option<Buffer>,
    material_slots_cap: u64,

    // @binding(3): sm3_draws (static resident [0..S] + dynamic tail [static_draw_reserved..])
    static_draws: Vec<GpuDrawInstance>,
    static_draws_uploaded: usize,
    static_draw_reserved: u32,
    dynamic_draws: Vec<GpuDrawInstance>,
    draws_buf: Option<Buffer>,
    draws_cap: u64,

    // @binding(4): sm3_lights
    lights: Vec<GpuSceneLight>,
    lights_buf: Option<Buffer>,
    lights_cap: u64,

    // @binding(2): sm3_view slots (0 = root/main, 1.. = portals / partitions / spots)
    views: Vec<GpuViewSlot>,
    view_scratch: Vec<u8>,

    // Bumped whenever any shared buffer (0, 1, 3, 4) is replaced so view bind groups rebuild.
    shared_buffer_epoch: u64,
}

impl Default for SceneGpuBuffers {
    fn default() -> Self {
        Self {
            generation: MaterialGenerationId::default(),
            static_const_bytes: vec![0u8; 16], // row 0 reserved as zero default
            static_const_index: HashMap::default(),
            static_const_uploaded: 0,
            static_const_reserved_rows: INITIAL_STATIC_CONST_ROWS,
            dynamic_flat_bytes: Vec::new(),
            constants_buf: None,
            constants_cap: 0,
            material_slots: MaterialSlotRows::default(),
            material_slots_uploaded: 0,
            material_slots_buf: None,
            material_slots_cap: 0,
            static_draws: Vec::new(),
            static_draws_uploaded: 0,
            static_draw_reserved: INITIAL_STATIC_DRAW_RESERVE,
            dynamic_draws: Vec::new(),
            draws_buf: None,
            draws_cap: 0,
            lights: vec![GpuSceneLight::default()],
            lights_buf: None,
            lights_cap: 0,
            views: Vec::new(),
            view_scratch: Vec::new(),
            shared_buffer_epoch: 1,
        }
    }
}

impl SceneGpuBuffers {
    pub(super) fn reset_for_generation(&mut self, generation: MaterialGenerationId) {
        if self.generation == generation {
            return;
        }
        *self = Self::default();
        self.generation = generation;
    }

    pub(super) fn reset_static_draws(&mut self) {
        self.static_draws.clear();
        self.static_draws_uploaded = 0;
    }

    pub(super) fn begin_frame(&mut self) {
        self.dynamic_draws.clear();
        self.dynamic_flat_bytes.clear();
        // Grow static constant reservation BEFORE any dynamic flat draws are placed this frame.
        let static_rows = (self.static_const_bytes.len() / 16) as u32;
        if static_rows.saturating_add(2048) > self.static_const_reserved_rows {
            self.static_const_reserved_rows =
                (static_rows.saturating_add(4096)).next_power_of_two();
            self.static_const_uploaded = 0;
        }
        // Grow static draw reservation BEFORE any dynamic draws are placed this frame.
        let static_draw_count = self.static_draws.len() as u32;
        if static_draw_count > self.static_draw_reserved {
            self.static_draw_reserved = static_draw_count
                .next_power_of_two()
                .max(INITIAL_STATIC_DRAW_RESERVE);
            self.static_draws_uploaded = 0;
        }
    }

    pub(super) fn finalize_static_draws(&mut self) {
        let static_rows = (self.static_const_bytes.len() / 16) as u32;
        if static_rows.saturating_add(2048) > self.static_const_reserved_rows {
            self.static_const_reserved_rows =
                (static_rows.saturating_add(4096)).next_power_of_two();
            self.static_const_uploaded = 0;
        }
        let static_draw_count = self.static_draws.len() as u32;
        if static_draw_count > self.static_draw_reserved {
            self.static_draw_reserved = static_draw_count
                .next_power_of_two()
                .max(INITIAL_STATIC_DRAW_RESERVE);
            self.static_draws_uploaded = 0;
        }
    }

    pub(super) fn intern_material_slots(&mut self, slots: &Arc<[u32]>) -> u32 {
        self.material_slots.intern(slots)
    }

    pub(super) fn intern_material_constants(
        &mut self,
        port: &AdmittedExactPort,
        executable: ExecutablePassView<'_>,
    ) -> Result<u32, ConstantPackRefusal> {
        if port.uber_class.is_some() {
            let samplers_ptr = executable
                .local_samplers
                .map(|s| Arc::as_ptr(s) as usize)
                .unwrap_or(0);
            let key = MaterialConstKey::Uber(port.id, samplers_ptr);
            if let Some(&base) = self.static_const_index.get(&key) {
                return Ok(base);
            }
            let packed_map =
                uber_packed_sampler_map(port, executable.local_samplers.map(Arc::as_ref));
            let base = (self.static_const_bytes.len() / 16) as u32;
            self.static_const_bytes
                .extend_from_slice(bytemuck::bytes_of(&packed_map));
            self.static_const_index.insert(key, base);
            return Ok(base);
        }
        let Some(banks) = executable.local_banks else {
            return Err(ConstantPackRefusal::MissingLocalBanks);
        };
        let key = MaterialConstKey::LocalBanks(Arc::as_ptr(banks) as usize);
        if let Some(&base) = self.static_const_index.get(&key) {
            return Ok(base);
        }
        let base = (self.static_const_bytes.len() / 16) as u32;
        self.static_const_bytes
            .extend_from_slice(bytemuck::cast_slice(banks.vertex.as_slice()));
        self.static_const_bytes
            .extend_from_slice(bytemuck::cast_slice(banks.pixel.as_slice()));
        self.static_const_index.insert(key, base);
        Ok(base)
    }

    /// Push a static resident `GpuDrawInstance`. Returns its stable draw_id (`first_instance`).
    pub(super) fn push_static_draw(&mut self, instance: GpuDrawInstance) -> u32 {
        let id = u32::try_from(self.static_draws.len()).expect("static draw id fits u32");
        self.static_draws.push(instance);
        id
    }

    /// Push a per-frame dynamic `GpuDrawInstance`. Returns its `first_instance` draw_id.
    pub(super) fn push_dynamic_draw(&mut self, instance: GpuDrawInstance) -> u32 {
        let id = self
            .static_draw_reserved
            .checked_add(u32::try_from(self.dynamic_draws.len()).expect("dynamic draw id"))
            .expect("dynamic draw id fits u32");
        self.dynamic_draws.push(instance);
        id
    }

    /// Append a slice of pre-built `GpuDrawInstance`s to the per-frame dynamic tail.
    /// Returns the base `first_instance` draw_id for `instances[0]`.
    pub(super) fn push_dynamic_draws(&mut self, instances: &[GpuDrawInstance]) -> u32 {
        let base = self
            .static_draw_reserved
            .checked_add(u32::try_from(self.dynamic_draws.len()).expect("dynamic draw id"))
            .expect("dynamic draw id fits u32");
        self.dynamic_draws.extend_from_slice(instances);
        base
    }

    /// Read back a per-frame dynamic `GpuDrawInstance` by its `draw_id`.
    pub(super) fn dynamic_draw_at(&self, draw_id: u32) -> Option<GpuDrawInstance> {
        let index = draw_id.checked_sub(self.static_draw_reserved)? as usize;
        self.dynamic_draws.get(index).copied()
    }

    /// Push a flat-arena fallback span (for `!port.module.structured` draws like ParticleCloud,
    /// CodeMesh with args, DXBC SM5, or relative-indexed shaders). Returns `first_instance` row base.
    pub(super) fn push_dynamic_flat(
        &mut self,
        port: &AdmittedExactPort,
        executable: ExecutablePassView<'_>,
        slots: &mut Arc<[u32]>,
        draw_key: u64,
    ) -> Result<u32, ConstantPackRefusal> {
        let mut executable = executable;
        // Flat shaders cannot read Sm3SceneLight. Use the exact same packed
        // light as structured draws, but patch only transient pass data.
        let light_index = draw_light_index(draw_key, self.lights.len().saturating_sub(1));
        let light = &self.lights[light_index as usize];
        let mut spot = false;
        for (slot, sampler) in port.abi.samplers.iter().enumerate() {
            if sampler.dimension == d3d9_sm3::SamplerTextureDimension::D2
                && sampler.source
                    == (asset_material::runtime::SamplerSource::CodeTexture {
                        index: super::CODE_TEXTURE_SHADOWMAP_SPOT,
                    })
            {
                spot = true;
                let word = (slots[slot] & 0xffff0000) | light.spot_shadow_slot[0];
                if slots[slot] != word {
                    Arc::make_mut(slots)[slot] = word;
                }
            }
        }
        let mut patched_constants = None;
        if spot {
            // The ordinary code overlay already supplies these rows. Only
            // copy when an unavailable RT requires the unshadowed values
            // (or an authored overlay disagrees with the packed receiver).
            for (i, lane) in executable.code_constants.iter().enumerate() {
                let rows = match lane.index {
                    CODE_SHADOWMAP_LOOKUP_TRANSPOSE => &light.shadow_lookup[..],
                    CODE_SPOT_SHADOWMAP_PIXEL_ADJUST => {
                        std::slice::from_ref(&light.spot_pixel_adjust)
                    }
                    _ => continue,
                };
                let source = |row: usize| {
                    rows.get(usize::from(lane.first_row) + row)
                        .map(|v| v.map(f32::to_bits))
                };
                if lane
                    .rows
                    .iter()
                    .enumerate()
                    .any(|(row, words)| source(row).is_some_and(|v| v != *words))
                {
                    let constants =
                        patched_constants.get_or_insert_with(|| executable.code_constants.to_vec());
                    for (row, words) in Arc::make_mut(&mut constants[i].rows).iter_mut().enumerate()
                    {
                        if let Some(value) = source(row) {
                            *words = value;
                        }
                    }
                }
            }
        }
        if let Some(constants) = &patched_constants {
            executable.code_constants = constants;
        }
        let mat_slot_base = self.material_slots.intern(slots);
        let base = self
            .static_const_reserved_rows
            .checked_add((self.dynamic_flat_bytes.len() / 16) as u32)
            .expect("flat constant base fits u32");
        let start = self.dynamic_flat_bytes.len();
        if let Err(err) = port.pack_hit_into(executable, &mut self.dynamic_flat_bytes) {
            self.dynamic_flat_bytes.truncate(start);
            return Err(err);
        }
        if !slots.is_empty() {
            let row = [mat_slot_base, 0, 0, 0];
            self.dynamic_flat_bytes
                .extend_from_slice(bytemuck::bytes_of(&row));
        }
        Ok(base)
    }

    pub(super) fn set_lights(
        &mut self,
        frame: &MaterialExecFrame,
        code_sources: &RuntimeCodeSources,
        eye: Vec3,
        spot_indices: &[Option<u16>],
    ) {
        pack_scene_lights(frame, code_sources, eye, spot_indices, &mut self.lights);
    }

    pub(super) fn set_default_light(&mut self, code_sources: &RuntimeCodeSources) {
        self.lights.clear();
        self.lights.push(base_scene_light(code_sources));
    }

    /// Upload all shared buffers (0: constants, 1: material_slots, 3: draws, 4: lights).
    pub(super) fn upload_shared(&mut self, device: &NativeDevice, queue: &NativeQueue) {
        // 0: sm3_constants
        let static_bytes_len = self.static_const_bytes.len();
        let reserved_bytes = u64::from(self.static_const_reserved_rows) * 16;
        let dyn_bytes_len = self.dynamic_flat_bytes.len() as u64;
        let need_const = (reserved_bytes + dyn_bytes_len)
            .max(static_bytes_len as u64)
            .max(16);
        if self.constants_buf.is_none() || need_const > self.constants_cap {
            self.constants_cap = need_const.next_power_of_two();
            self.constants_buf = Some(storage_buf(
                device,
                "iw4_scene_constants",
                self.constants_cap,
            ));
            self.static_const_uploaded = 0;
            self.shared_buffer_epoch = self.shared_buffer_epoch.wrapping_add(1);
        }
        if let Some(buf) = self.constants_buf.as_ref() {
            if self.static_const_uploaded < static_bytes_len {
                let off = self.static_const_uploaded;
                queue.write_buffer(buf, off as u64, &self.static_const_bytes[off..]);
                self.static_const_uploaded = static_bytes_len;
            }
            if !self.dynamic_flat_bytes.is_empty() {
                queue.write_buffer(buf, reserved_bytes, &self.dynamic_flat_bytes);
            }
        }

        // 1: sm3_material_slots
        let slot_bytes_len = self.material_slots.rows().len() * 4;
        let need_slots = (slot_bytes_len as u64).max(16);
        if self.material_slots_buf.is_none() || need_slots > self.material_slots_cap {
            self.material_slots_cap = need_slots.next_power_of_two();
            self.material_slots_buf = Some(storage_buf(
                device,
                "iw4_scene_material_slots",
                self.material_slots_cap,
            ));
            self.material_slots_uploaded = 0;
            self.shared_buffer_epoch = self.shared_buffer_epoch.wrapping_add(1);
        }
        if let Some(buf) = self.material_slots_buf.as_ref()
            && self.material_slots_uploaded < self.material_slots.rows().len()
        {
            let off = self.material_slots_uploaded;
            queue.write_buffer(
                buf,
                (off * 4) as u64,
                bytemuck::cast_slice(&self.material_slots.rows()[off..]),
            );
            self.material_slots_uploaded = self.material_slots.rows().len();
        }

        // 3: sm3_draws
        let stride = std::mem::size_of::<GpuDrawInstance>() as u64;
        let static_draws_count = self.static_draws.len();
        let dyn_draws_count = self.dynamic_draws.len();
        let need_draws = ((u64::from(self.static_draw_reserved) + dyn_draws_count as u64)
            .max(static_draws_count as u64)
            .max(1))
            * stride;
        if self.draws_buf.is_none() || need_draws > self.draws_cap {
            self.draws_cap = need_draws.next_power_of_two();
            self.draws_buf = Some(storage_buf(device, "iw4_scene_draws", self.draws_cap));
            self.static_draws_uploaded = 0;
            self.shared_buffer_epoch = self.shared_buffer_epoch.wrapping_add(1);
        }
        if let Some(buf) = self.draws_buf.as_ref() {
            if self.static_draws_uploaded < static_draws_count {
                let off = self.static_draws_uploaded;
                queue.write_buffer(
                    buf,
                    off as u64 * stride,
                    bytemuck::cast_slice(&self.static_draws[off..]),
                );
                self.static_draws_uploaded = static_draws_count;
            }
            if !self.dynamic_draws.is_empty() {
                queue.write_buffer(
                    buf,
                    u64::from(self.static_draw_reserved) * stride,
                    bytemuck::cast_slice(&self.dynamic_draws),
                );
            }
        }

        // 4: sm3_lights
        if self.lights.is_empty() {
            self.lights.push(GpuSceneLight::default());
        }
        let lights_bytes: &[u8] = bytemuck::cast_slice(&self.lights);
        let need_lights = (lights_bytes.len() as u64).max(16);
        if self.lights_buf.is_none() || need_lights > self.lights_cap {
            self.lights_cap = need_lights.next_power_of_two();
            self.lights_buf = Some(storage_buf(device, "iw4_scene_lights", self.lights_cap));
            self.shared_buffer_epoch = self.shared_buffer_epoch.wrapping_add(1);
        }
        if let Some(buf) = self.lights_buf.as_ref() {
            queue.write_buffer(buf, 0, lights_bytes);
        }
    }

    /// Upload a view's `Sm3ViewGlobals` into slot `view_slot` and ensure its group-0 BindGroup.
    pub(super) fn upload_view_with(
        &mut self,
        view_slot: usize,
        pack: impl FnOnce(&mut Vec<u8>),
        registry: &ExactPipelineRegistry,
        device: &NativeDevice,
        queue: &NativeQueue,
    ) {
        if self.views.len() <= view_slot {
            self.views.resize_with(view_slot + 1, GpuViewSlot::default);
        }
        pack(&mut self.view_scratch);
        let bytes = &self.view_scratch;
        let need = (bytes.len() as u64).max(16);
        let slot = &mut self.views[view_slot];
        if slot.buffer.is_none() || need > slot.capacity {
            slot.capacity = need.next_power_of_two();
            slot.buffer = Some(storage_buf(device, "iw4_scene_view_globals", slot.capacity));
            slot.bind_group = None;
        }
        let view_buf = slot.buffer.as_ref().expect("view buffer allocated");
        queue.write_buffer(view_buf, 0, bytes);

        if slot.bind_group.is_none() || slot.bound_epoch != self.shared_buffer_epoch {
            let layout = registry.bind_group_layout(device, &super::shared_material_layouts()[0]);
            let constants_buf = self.constants_buf.as_ref().expect("constants uploaded");
            let slots_buf = self.material_slots_buf.as_ref().expect("slots uploaded");
            let draws_buf = self.draws_buf.as_ref().expect("draws uploaded");
            let lights_buf = self.lights_buf.as_ref().expect("lights uploaded");
            slot.bind_group = Some(device.create_bind_group(&BindGroupDescriptor {
                label: Some("iw4_scene_group0"),
                layout: &layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: constants_buf.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: slots_buf.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: view_buf.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 3,
                        resource: draws_buf.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 4,
                        resource: lights_buf.as_entire_binding(),
                    },
                ],
            }));
            slot.bound_epoch = self.shared_buffer_epoch;
        }
    }

    pub(super) fn view_bind_group(&self, view_slot: usize) -> Option<&BindGroup> {
        self.views.get(view_slot)?.bind_group.as_ref()
    }

    pub(super) fn view_bind_groups(&self) -> Vec<Option<&BindGroup>> {
        self.views.iter().map(|v| v.bind_group.as_ref()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawsurf::texture_table::{SPOT_FALLBACK_INDEX, SPOT_LARGE_INDEX, SPOT_SMALL_INDEX};

    #[test]
    fn spot_light_packing_switches_between_atlas_slots_and_unshadowed() {
        let receiver = crate::contracts::SpotShadowReceiver {
            lookup: std::array::from_fn(|i| i as f32),
            pixel_adjust: [0.25, 0.125, 0.5, 0.75],
        };
        let mut spot = lighting_iw4::omni_light_pack([0.0; 3], 128.0, [1.0; 3]);
        spot.light_type = lighting_iw4::GFX_LIGHT_TYPE_SPOT;
        let frame = MaterialExecFrame {
            primary_lights: vec![spot; 5],
            spot_receivers: vec![None, Some(receiver), Some(receiver), Some(receiver), None],
            ..Default::default()
        };
        let mut lights = Vec::new();
        pack_scene_lights(
            &frame,
            &frame.code_sources,
            Vec3::ZERO,
            &[
                None,
                Some(SPOT_LARGE_INDEX),
                Some(SPOT_SMALL_INDEX),
                None,
                Some(SPOT_LARGE_INDEX),
            ],
            &mut lights,
        );
        for (light, index) in lights[2..4]
            .iter()
            .zip([SPOT_LARGE_INDEX, SPOT_SMALL_INDEX])
        {
            assert_eq!(light.spot_shadow_slot, [u32::from(index), 0, 0, 0]);
            assert_eq!(
                light.shadow_lookup,
                bytemuck::cast::<_, [[f32; 4]; 4]>(receiver.lookup)
            );
            assert_eq!(light.spot_pixel_adjust, receiver.pixel_adjust);
        }
        // Both missing receiver and missing RT assignment must select fallback.
        for light in [&lights[0], &lights[1], &lights[4], &lights[5]] {
            assert_eq!(
                light.spot_shadow_slot,
                [u32::from(SPOT_FALLBACK_INDEX), 0, 0, 0]
            );
            assert_eq!(light.shadow_lookup, UNSHADOWED_SPOT_LOOKUP);
            assert_eq!(light.spot_pixel_adjust, [0.0; 4]);
        }
        let light = lights[4];
        for scene_light in 0..=u8::MAX {
            let draw = build_draw_instance(
                &RetainedDrawKind::world(0),
                u64::from(scene_light) << 45,
                None,
                false,
                frame.primary_lights.len(),
                0,
                0,
            );
            assert!((draw.light_index as usize) < lights.len());
        }
        // Every projected receiver position lands at the sole texel's center,
        // with zero comparison depth, so white (1.0) passes the forward-Z test.
        for position in [[0.0, 0.0, 0.0, 1.0], [123.0, -456.0, 789.0, 1.0]] {
            let projected = light
                .shadow_lookup
                .map(|row| row.iter().zip(position).map(|(x, y)| x * y).sum::<f32>());
            assert_eq!(projected, [0.5, 0.5, 0.0, 1.0]);
            assert!(1.0 >= projected[2] / projected[3]);
        }
    }
}
