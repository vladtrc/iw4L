use crate::resources::texture::TextureHandle;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HudTessVertex {
    pub xyzw: [f32; 4],
    pub color_bgra: [u8; 4],
    pub uv: [f32; 2],
    pub packed_normal: u32,
}

impl From<hud_iw4::GfxTessVertex2d> for HudTessVertex {
    fn from(v: hud_iw4::GfxTessVertex2d) -> Self {
        Self {
            xyzw: v.xyzw,
            color_bgra: v.color.to_le_bytes(),
            uv: v.texcoord,
            packed_normal: v.packed_normal,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HudTessTechnique {
    #[default]
    Modulate,

    SplatterAlt,

    SavedScreen,
}

#[derive(Clone, Debug)]
pub struct HudTessBatch {
    pub image: TextureHandle,
    pub mask: Option<TextureHandle>,
    pub technique: HudTessTechnique,

    pub state: Option<asset_material::runtime::CompiledPassState>,
    pub first_index: u32,
    pub index_count: u32,

    pub first_vertex: u32,

    pub vertex_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShellshockScreen {
    pub client: u32,
    pub view_client: u32,
    pub life_sequence: u64,
    pub authoritative_life: u32,
    pub time_ms: i32,
    pub blend_ms: i32,
}

#[derive(Clone, Debug, Default)]
pub struct HudTessGpuFrame {
    pub vertices: Vec<HudTessVertex>,
    pub indices: Vec<u16>,
    pub batches: Vec<HudTessBatch>,

    pub surface_w: f32,
    pub surface_h: f32,
    pub visible: bool,

    pub saved_screen_sequence: u64,
    pub shellshock_screen: Option<ShellshockScreen>,
}

impl HudTessGpuFrame {
    pub fn clear_geometry(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.batches.clear();
    }
}
