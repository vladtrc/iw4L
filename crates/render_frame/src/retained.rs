use glam::Mat4;

use crate::SmodelPretessRange;
use crate::geometry::SurfaceSamplerInputs;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BspCameraLane {
    LitOpaque,
    LitTrans,
    Decal,
    Emissive,
}

#[derive(Clone, Copy, Debug)]
pub enum RetainedDrawKind {
    World {
        surf: u16,
        run: u16,
        run_off: u32,

        bsp_kind: Option<BspCameraLane>,

        bsp_run_first: Option<u16>,

        setup_key_changed: bool,

        world_from_local: Mat4,
        /// Placed brush owner; independent of its vertex transform.
        brush_model: Option<u16>,
    },
    Smodel {
        surface: u32,
        material: u32,
        world_from_local: Mat4,
        lighting_handle: u32,

        packed_lighting: Option<[u8; 4]>,

        placement: u32,
        /// Native DPVS/lighting slot; GPU placements are dense and can omit holes.
        visibility_slot: u32,
        /// Authored owner pose, even when cached vertices are already in world space.
        owner_world_from_local: Mat4,

        stream: Option<lighting_iw4::SmodelSurfPath>,

        cache_index: Option<u16>,

        pretess: Option<SmodelPretessRange>,
    },

    XModel {
        /// Physical positive half-space for a portal presentation instance.
        portal_slice: Option<[f64; 4]>,
        portal_aperture: Option<crate::PortalEntityAperture>,
        surface: u32,
        material: u32,

        object_id: u16,
        world_from_local: Mat4,
        lighting_handle: u32,

        packed_lighting: Option<[u8; 4]>,

        is_scope: bool,

        scene_entnum: Option<u32>,
    },

    CodeMesh {
        viewmodel: bool,
        draw: u32,
        material: u32,
        arg_count: u8,
        args: [[f32; 4]; 2],
    },

    ParticleCloud {
        draw: u32,
        material: u32,
        clouds: [fx_iw4::GfxParticleCloud; 3],
    },

    MarkMesh {
        /// Glass decals share the late scene pass with their receiver.
        glass: bool,
        draw: u32,
        material: u32,
        packed: bool,
        lighting_handle: u32,
    },

    Glass {
        draw: u32,
        material: u32,
        lighting_handle: u32,
    },
}

impl RetainedDrawKind {
    pub const fn world(surf: u16) -> Self {
        Self::world_with_pose(surf, Mat4::IDENTITY)
    }

    pub const fn world_with_pose(surf: u16, world_from_local: Mat4) -> Self {
        Self::World {
            surf,
            run: 1,
            run_off: 0,
            bsp_kind: None,
            bsp_run_first: None,
            setup_key_changed: false,
            world_from_local,
            brush_model: None,
        }
    }

    pub const fn brush_world(surf: u16, model: u16, world_from_local: Mat4) -> Self {
        Self::World {
            surf,
            run: 1,
            run_off: 0,
            bsp_kind: None,
            bsp_run_first: None,
            setup_key_changed: false,
            world_from_local,
            brush_model: Some(model),
        }
    }

    pub const fn bsp_world(
        surf: u16,
        run: u16,
        bsp_kind: BspCameraLane,
        bsp_run_first: u16,
        setup_key_changed: bool,
    ) -> Self {
        Self::World {
            surf,
            run,
            run_off: 0,
            bsp_kind: Some(bsp_kind),
            bsp_run_first: Some(bsp_run_first),
            setup_key_changed,
            world_from_local: Mat4::IDENTITY,
            brush_model: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RetainedDrawItem {
    pub material_id: Option<render_material::MaterialAssetId>,

    pub key: u64,

    pub material_rank: u32,
    pub kind: RetainedDrawKind,

    pub surface_samplers: SurfaceSamplerInputs,

    pub camera_region: Option<u8>,
}

impl RetainedDrawItem {
    #[must_use]
    pub const fn host_sort_key(&self) -> (u32, u32, u32) {
        (
            (self.key >> 42) as u32,
            self.material_rank,
            (self.key & 0x3fff_ffff) as u32,
        )
    }
}

pub const XMODEL_OBJECT_ID_VIEWMODEL: u16 = 1;

pub const RENDER_FX_DEPTH_HACK: u32 = 2;

pub const GFX_DEPTH_RANGE_SCENE: i32 = 0;
pub const GFX_DEPTH_RANGE_VIEWMODEL: i32 = 2;
pub const GFX_DEPTH_RANGE_FULL: i32 = -1;
pub const DEPTH_RANGE_BAND: f32 = 0.015_625;

#[must_use]
pub const fn host_viewmodel_render_fx_flags(object_id: u16) -> u32 {
    if object_id == XMODEL_OBJECT_ID_VIEWMODEL {
        RENDER_FX_DEPTH_HACK
    } else {
        0
    }
}

#[must_use]
pub const fn d3d_depth_range(depth_range_type: i32) -> (f32, f32) {
    if depth_range_type == GFX_DEPTH_RANGE_SCENE {
        (DEPTH_RANGE_BAND, 1.0)
    } else {
        (0.0, DEPTH_RANGE_BAND)
    }
}

#[must_use]
pub fn reverse_z_viewport_depth(depth_range_type: i32) -> (f32, f32) {
    let (d3d_near, d3d_far) = d3d_depth_range(depth_range_type);
    let a = 1.0 - d3d_far;
    let b = 1.0 - d3d_near;
    if a <= b { (a, b) } else { (b, a) }
}

#[must_use]
pub const fn depth_range_type_from_hack_flags(render_fx_flags: u32) -> i32 {
    if render_fx_flags & RENDER_FX_DEPTH_HACK != 0 {
        GFX_DEPTH_RANGE_VIEWMODEL
    } else {
        GFX_DEPTH_RANGE_SCENE
    }
}

#[must_use]
pub fn depth_range_type_for_draw(kind: &RetainedDrawKind, key: u64) -> i32 {
    match kind {
        RetainedDrawKind::XModel { .. } => {
            let object_id = dpvs_iw4::GfxDrawSurf { packed: key }.object_id();
            depth_range_type_from_hack_flags(host_viewmodel_render_fx_flags(object_id))
        }
        RetainedDrawKind::CodeMesh {
            viewmodel: true, ..
        } => GFX_DEPTH_RANGE_VIEWMODEL,
        _ => GFX_DEPTH_RANGE_SCENE,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LightAttenuationBind {
    pub image: Option<u32>,
    pub sampler: u8,
}
