use crate::wire::{Iw5WireFormat, WirePointer, WireTableError};
pub use fastfile_iw4::zone::BasicGfxLightGridGeometry as GfxLightGridGeometry;
pub use fastfile_iw4::zone::BasicXAnimPartsGeometry as XAnimPartsGeometry;
pub use fastfile_iw4::zone::MAX_LIGHT_DEFS;
pub use fastfile_iw4::zone::TECHNIQUE_ARGUMENT_CAP;
pub use fastfile_iw4::zone::TECHNIQUE_PASS_ROW_CAP;
pub use fastfile_iw4::zone::{
    BLOCK_STACK_CAP, BlockType, ComWorldGeometry, FxEffectDefGeometry, GfxImageGeometry,
    GfxLightDefGeometry, GfxLightmapPair, MAX_LIGHTMAP_PAGES, PTR_SIZE, Ptr, ShaderGeometry,
    TechniqueArgumentGeometry, TechniqueGraphGeometry, TechniquePassGeometry, VertexDeclGeometry,
    ZonePtr, align_up,
};

pub const MAX_XFILE_COUNT: usize = 9;

pub const XFILE_BLOCK_TEMP: usize = 0;
pub const XFILE_BLOCK_PHYSICAL: usize = 1;
pub const XFILE_BLOCK_RUNTIME: usize = 2;
pub const XFILE_BLOCK_VIRTUAL: usize = 3;
pub const XFILE_BLOCK_LARGE: usize = 4;
pub const XFILE_BLOCK_CALLBACK: usize = 5;
pub const XFILE_BLOCK_VERTEX: usize = 6;
pub const XFILE_BLOCK_INDEX: usize = 7;
pub const XFILE_BLOCK_SCRIPT: usize = 8;

const OFFSET_MASK: u32 = 0x0FFF_FFFF;

pub const XFILE_HEADER_LEN: usize = 8 + 4 * MAX_XFILE_COUNT;

const BLOCK_TYPES: [BlockType; MAX_XFILE_COUNT] = [
    BlockType::Temp,
    BlockType::Normal,
    BlockType::Runtime,
    BlockType::Normal,
    BlockType::Normal,
    BlockType::Normal,
    BlockType::Normal,
    BlockType::Normal,
    BlockType::Normal,
];

pub fn block_is_aliasable(block: u8) -> bool {
    matches!(BLOCK_TYPES.get(block as usize), Some(BlockType::Normal))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ZoneError {
    Truncated {
        at: usize,
        needed: usize,
        len: usize,
    },
    BlockOverflow {
        block: usize,
        end: usize,
        size: usize,
    },
    BadBlock(usize),
    BadOffset {
        block: usize,
        offset: usize,
        size: usize,
        stage: &'static str,
    },
    UnknownAssetType(u32),
    NoAssetLoader(crate::asset_type::AssetType),
    UnterminatedString {
        block: usize,
    },
    NotUtf8,
    StackOverflow,
    StackUnderflow,
    NoBlockPushed,
    InsertMapTooSmall {
        needed: usize,
        got: usize,
    },

    InvalidWireTable {
        x86: WireTableError,
        x64: WireTableError,
    },

    AmbiguousWireFormat,

    InvalidWirePointer {
        raw: u64,
        format: Iw5WireFormat,
        stage: &'static str,
        block: u8,
        at: u32,
    },
}

impl core::fmt::Display for ZoneError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ZoneError::Truncated { at, needed, len } => {
                write!(
                    f,
                    "zone truncated: needed {needed} bytes at {at}, have {len}"
                )
            }
            ZoneError::BlockOverflow { block, end, size } => {
                write!(f, "block {block} overflow: end {end} exceeds size {size}")
            }
            ZoneError::BadBlock(b) => write!(f, "invalid block index {b} in zone pointer"),
            ZoneError::UnknownAssetType(v) => write!(f, "unknown asset pool id {v:#x}"),
            ZoneError::NoAssetLoader(ty) => {
                write!(f, "no zone walk implemented for asset type `{}`", ty.name())
            }
            ZoneError::BadOffset {
                block,
                offset,
                size,
                stage,
            } => write!(
                f,
                "offset {offset} out of bounds in block {block} (size {size}) [{stage}]"
            ),
            ZoneError::UnterminatedString { block } => {
                write!(f, "unterminated string in block {block}")
            }
            ZoneError::NotUtf8 => write!(f, "string is not valid UTF-8"),
            ZoneError::StackOverflow => write!(f, "block stack overflow"),
            ZoneError::StackUnderflow => write!(f, "block stack underflow"),
            ZoneError::NoBlockPushed => write!(f, "no block pushed"),
            ZoneError::InsertMapTooSmall { needed, got } => {
                write!(
                    f,
                    "insert-slot map too small: needed {needed} bytes, got {got}"
                )
            }
            ZoneError::InvalidWireTable { x86, x64 } => write!(
                f,
                "invalid IW5 asset table: x86 candidate {x86}; x64 candidate {x64}"
            ),
            ZoneError::AmbiguousWireFormat => {
                write!(f, "ambiguous IW5 asset table: both x86 and x64 validate")
            }
            ZoneError::InvalidWirePointer {
                raw,
                format,
                stage,
                block,
                at,
            } => write!(
                f,
                "undecodable {} pointer {raw:#x} at block {block}+{at} [{stage}]",
                format.name()
            ),
        }
    }
}

pub type Result<T> = core::result::Result<T, ZoneError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoneHeader {
    pub size: u32,
    pub external_size: u32,
    pub block_size: [u32; MAX_XFILE_COUNT],
}

pub fn parse_zone_header(image: &[u8]) -> Result<ZoneHeader> {
    let (size, external_size, block_size) = fastfile_iw4::zone::parse_zone_header_raw(image)
        .ok_or(ZoneError::Truncated {
            at: 0,
            needed: XFILE_HEADER_LEN,
            len: image.len(),
        })?;
    Ok(ZoneHeader {
        size,
        external_size,
        block_size,
    })
}

pub struct ZoneStream<'a> {
    data: &'a [u8],

    format: Iw5WireFormat,
    cursor: usize,
    blocks: [&'a mut [u8]; MAX_XFILE_COUNT],
    offsets: [usize; MAX_XFILE_COUNT],
    stack: [u8; BLOCK_STACK_CAP],
    stack_depth: usize,
    temp_saved: [usize; BLOCK_STACK_CAP],
    temp_depth: usize,
    insert_map: &'a mut [u8],
    pending_insert: Option<Ptr>,
    unsettled_offsets: usize,
    first_unsettled: Option<(Ptr, usize, usize)>,
    header: ZoneHeader,
    xmodel: Option<XModelGeometry>,

    latest_xmodel_surfs: Option<Ptr>,
    latest_xmodel_surfs_name: Option<Ptr>,

    last_insert_binding: Option<(Ptr, Ptr)>,
    gfx_world: Option<GfxWorldGeometry>,
    com_world: Option<ComWorldGeometry>,
    light_defs: [GfxLightDefGeometry; MAX_LIGHT_DEFS],
    light_def_count: usize,
    clip_map: Option<ClipMapGeometry>,
    map_ents: Option<MapEntsGeometry>,
    latest_image: Option<GfxImageGeometry>,
    latest_material: Option<MaterialGeometry>,
    latest_technique_set: Option<TechniqueSetGeometry>,

    technique_graph: TechniqueGraphGeometry,
    technique_graph_seen: bool,
    latest_shader: Option<ShaderGeometry>,
    latest_vertex_decl: Option<VertexDeclGeometry>,
    weapon: Option<WeaponGeometry>,
    image_serial: u32,
    attachment_names: [AttachmentNameRec; ATTACHMENT_NAME_CAP],
    attachment_name_n: usize,
    latest_attachment_name: Option<Ptr>,

    pub walk_stage: &'static str,
}

const ATTACHMENT_NAME_CAP: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq)]
struct AttachmentNameRec {
    key: Ptr,
    name: Option<Ptr>,
}

impl AttachmentNameRec {
    const EMPTY: Self = Self {
        key: Ptr {
            block: 0,
            offset: 0,
        },
        name: None,
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AttachmentGeometry {
    pub header: Ptr,
    pub name: Option<Ptr>,
    pub view_model_name: Option<Ptr>,
    pub world_model_name: Option<Ptr>,
    pub view_model_names: [Option<Ptr>; crate::size::ATTACH_MODEL_COUNT],
    pub world_model_names: [Option<Ptr>; crate::size::ATTACH_MODEL_COUNT],
    pub reticle_model_names: [Option<Ptr>; crate::size::ATTACH_RETICLE_COUNT],
    pub reticle_center_name: Option<Ptr>,
    pub reticle_side_name: Option<Ptr>,
    pub overlay_names: [Option<Ptr>; 4],
    pub overlay_width: f32,
    pub overlay_height: f32,
    pub overlay_reticle: i32,
    pub thermal: bool,
    pub facts: crate::attachment::AttachmentFacts,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeaponGeometry {
    pub overlay_material_names: [Option<Ptr>; 4],
    pub name: Option<Ptr>,
    pub alternate_weapon_name: Option<Ptr>,
    pub alternate_raise_time_ms: i32,
    pub alternate_drop_time_ms: i32,

    pub kill_icon_slot: Option<Ptr>,

    pub kill_icon: Option<Ptr>,

    pub display_name: Option<Ptr>,

    pub weap_def: Option<Ptr>,

    pub gun_xmodel_name: Option<Ptr>,
    pub gun_xmodel_names: [Option<Ptr>; crate::size::ATTACH_MODEL_COUNT],

    pub hand_xmodel_name: Option<Ptr>,
    pub rocket_model_name: Option<Ptr>,
    pub projectile_model_name: Option<Ptr>,

    pub world_model_name: Option<Ptr>,
    pub world_model_names: [Option<Ptr>; crate::size::ATTACH_MODEL_COUNT],

    pub knife_xmodel_name: Option<Ptr>,

    pub hide_tags: Option<Ptr>,

    pub sz_xanims: Option<Ptr>,

    pub ads_view_kick_center_speed: f32,
    pub hip_view_kick_center_speed: f32,

    pub ads_zoom_fov: f32,

    pub ads_zoom_in_frac: f32,

    pub ads_zoom_out_frac: f32,

    pub ads_in_rate: f32,

    pub ads_out_rate: f32,

    pub ads_trans_in_time_ms: i32,
    pub ads_trans_out_time_ms: i32,

    pub penetrate_multiplier: f32,

    pub motion_tracker: bool,

    pub fire_time_ms: i32,

    pub clip_size: i32,

    pub impact_type: i32,

    pub weap_type: i32,

    pub weap_class: i32,

    pub fire_type: i32,

    pub move_speed_scale: f32,

    pub ads_move_speed_scale: f32,

    pub ads_overlay_width: f32,
    pub ads_overlay_height: f32,
    pub overlay_reticle: i32,
    pub overlay_interface: i32,

    pub attachments: [Option<Ptr>; crate::size::WEAPON_ATTACHMENT_SLOT_COUNT],

    pub anim_override_count: i32,

    pub anim_overrides: Option<Ptr>,

    pub sound_override_count: i32,

    pub sound_overrides: Option<Ptr>,

    pub fx_override_count: i32,

    pub overrides: Option<Ptr>,

    pub reload_override_count: i32,

    pub reload_overrides: Option<Ptr>,

    pub note_track_override_count: i32,

    pub note_track_overrides: Option<Ptr>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct XModelGeometry {
    pub name: Option<Ptr>,
    pub material_handles: Option<Ptr>,
    pub surfaces: Option<Ptr>,
    pub surface_count: usize,
    pub surfaces_name: Option<Ptr>,

    pub num_bones: usize,

    pub num_root_bones: usize,

    pub scale: f32,

    pub no_scale_part_bits: [u32; 6],

    pub bone_names: Option<Ptr>,

    pub parent_list: Option<Ptr>,

    pub quats: Option<Ptr>,

    pub trans: Option<Ptr>,

    pub base_mat: Option<Ptr>,

    pub part_classification: Option<Ptr>,

    pub bone_info: Option<Ptr>,

    pub coll_surfs: Option<Ptr>,

    pub num_coll_surfs: i32,

    pub coll_lod: i16,

    pub contents: u32,

    pub radius: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct GfxWorldGeometry {
    pub vertices: Option<Ptr>,
    pub vertex_count: usize,

    pub vertex_layer: Option<Ptr>,

    pub vertex_layer_size: usize,
    pub indices: Option<Ptr>,
    pub index_count: usize,
    pub surfaces: Option<Ptr>,
    pub surface_count: usize,
    pub lightmap_count: usize,
    pub lightmaps: [GfxLightmapPair; MAX_LIGHTMAP_PAGES],
    pub first_lightmap_primary: Option<GfxImageGeometry>,
    pub first_lightmap_secondary: Option<GfxImageGeometry>,
    pub first_sky_image: Option<Ptr>,

    pub skies: Option<Ptr>,

    pub sky_count: usize,

    pub outdoor_image: Option<Ptr>,

    pub outdoor_lookup: [u32; 16],
    pub reflection_probes: Option<Ptr>,
    pub reflection_probe_origins: Option<Ptr>,
    pub reflection_probe_count: usize,
    pub light_grid: GfxLightGridGeometry,
    pub sun_primary_light_count: usize,

    pub primary_light_count: usize,

    pub light_regions: Option<Ptr>,
    pub cell_count: usize,
    pub plane_count: usize,
    pub node_count: usize,
    pub planes: Option<Ptr>,
    pub nodes: Option<Ptr>,
    pub cells: Option<Ptr>,
    pub aabb_tree_counts: Option<Ptr>,
    pub aabb_trees: Option<Ptr>,
    pub smodel_count: usize,
    pub static_surface_count: usize,
    pub static_surface_count_no_decal: usize,
    pub lit_surfs_begin: u32,
    pub lit_surfs_end: u32,

    pub lit_trans_surfs_begin: u32,
    pub lit_trans_surfs_end: u32,

    pub emissive_surfs_begin: u32,
    pub emissive_surfs_end: u32,
    pub sorted_surf_index: Option<Ptr>,
    pub smodel_insts: Option<Ptr>,

    pub surfaces_bounds: Option<Ptr>,
    pub smodel_draw_insts: Option<Ptr>,
    pub dpvs_static: Option<Ptr>,

    pub bounds: Option<[u32; 6]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClipMapGeometry {
    pub name: Option<Ptr>,
    pub plane_count: usize,
    pub material_count: usize,
    pub brush_count: usize,
    pub cmodel_count: usize,
    pub static_model_count: usize,
    pub leaf_count: usize,
    pub node_count: usize,
    pub vert_count: usize,
    pub tri_count: usize,
    pub leafbrush_count: usize,
    pub partition_count: usize,
    pub aabb_tree_count: usize,
    pub planes: Option<Ptr>,
    pub materials: Option<Ptr>,
    pub brush_sides: Option<Ptr>,
    pub brushes: Option<Ptr>,
    pub brush_bounds: Option<Ptr>,
    pub brush_contents: Option<Ptr>,

    pub nodes: Option<Ptr>,

    pub leaves: Option<Ptr>,

    pub leafbrushes: Option<Ptr>,

    pub leafbrush_nodes: Option<Ptr>,

    pub verts: Option<Ptr>,

    pub tri_indices: Option<Ptr>,

    pub tri_edge_is_walkable: Option<Ptr>,

    pub collision_partitions: Option<Ptr>,

    pub collision_aabb_trees: Option<Ptr>,

    pub cmodels: Option<Ptr>,

    pub static_models: Option<Ptr>,

    pub stages: Option<Ptr>,
    pub stage_count: usize,
    pub stage_trigger: MapEntsGeometry,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapEntsGeometry {
    pub trigger_models: Option<Ptr>,
    pub trigger_model_count: usize,
    pub trigger_hulls: Option<Ptr>,
    pub trigger_hull_count: usize,
    pub trigger_slabs: Option<Ptr>,
    pub trigger_slab_count: usize,
    pub entity_string: Option<Ptr>,
    pub entity_chars: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MaterialGeometry {
    pub header: Option<Ptr>,
    pub name: Option<Ptr>,
    pub draw_surf: u64,
    pub sort_key: u8,

    pub state_bits: Option<Ptr>,

    pub state_bits_count: usize,

    pub state_bits_entry: Option<[u8; crate::size::TECHNIQUE_SLOT_COUNT]>,
    pub textures: Option<Ptr>,
    pub texture_count: usize,
    pub constants: Option<Ptr>,
    pub constant_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TechniqueSetGeometry {
    pub header: Option<Ptr>,
    pub name: Option<Ptr>,

    pub occupancy: u64,

    pub occupancy_scanned: u64,

    pub technique_body_by_slot: [Option<Ptr>; crate::size::TECHNIQUE_SLOT_COUNT],

    pub technique0_flags: u8,

    pub world_vert_format: u8,

    pub max_pass_count: u16,

    pub pass_count_by_slot: [u8; crate::size::TECHNIQUE_SLOT_COUNT],

    pub technique_flags_by_slot: [u16; crate::size::TECHNIQUE_SLOT_COUNT],
}

impl Default for TechniqueSetGeometry {
    fn default() -> Self {
        Self {
            header: None,
            name: None,
            occupancy: 0,
            occupancy_scanned: 0,
            technique_body_by_slot: [None; crate::size::TECHNIQUE_SLOT_COUNT],
            technique0_flags: 0,
            world_vert_format: 0,
            max_pass_count: 0,
            pass_count_by_slot: [0; crate::size::TECHNIQUE_SLOT_COUNT],
            technique_flags_by_slot: [0; crate::size::TECHNIQUE_SLOT_COUNT],
        }
    }
}

impl<'a> ZoneStream<'a> {
    fastfile_iw4::impl_zone_stream_common!();

    pub fn new(
        image: &'a [u8],
        blocks: [&'a mut [u8]; MAX_XFILE_COUNT],
        insert_map: &'a mut [u8],
    ) -> Result<ZoneStream<'a>> {
        let format = match (
            crate::read_wire_asset_table(image, Iw5WireFormat::X86),
            crate::read_wire_asset_table(image, Iw5WireFormat::X64),
        ) {
            (Ok(table), Err(_)) | (Err(_), Ok(table)) => table.format(),
            (Ok(_), Ok(_)) => return Err(ZoneError::AmbiguousWireFormat),
            (Err(x86), Err(x64)) => return Err(ZoneError::InvalidWireTable { x86, x64 }),
        };
        let header = parse_zone_header(image)?;
        for (i, b) in blocks.iter().enumerate() {
            let want = header.block_size[i] as usize;
            if b.len() < want {
                return Err(ZoneError::BlockOverflow {
                    block: i,
                    end: want,
                    size: b.len(),
                });
            }
        }
        let needed = Self::insert_map_len(&header);
        if insert_map.len() < needed {
            return Err(ZoneError::InsertMapTooSmall {
                needed,
                got: insert_map.len(),
            });
        }
        insert_map.fill(0);
        Ok(ZoneStream {
            data: image,
            format,
            cursor: XFILE_HEADER_LEN,
            blocks,
            offsets: [0; MAX_XFILE_COUNT],
            stack: [0; BLOCK_STACK_CAP],
            stack_depth: 0,
            temp_saved: [0; BLOCK_STACK_CAP],
            temp_depth: 0,
            insert_map,
            pending_insert: None,
            unsettled_offsets: 0,
            first_unsettled: None,
            header,
            xmodel: None,
            latest_xmodel_surfs: None,
            latest_xmodel_surfs_name: None,
            last_insert_binding: None,
            gfx_world: None,
            com_world: None,
            light_defs: [GfxLightDefGeometry {
                name: None,
                lmap_lookup_start: 0,
                attenuation_width: None,
                attenuation_image: None,
                attenuation_image_name: None,
                attenuation_sampler: 0,
            }; MAX_LIGHT_DEFS],
            light_def_count: 0,
            clip_map: None,
            map_ents: None,
            latest_image: None,
            latest_material: None,
            latest_technique_set: None,
            technique_graph: TechniqueGraphGeometry::default(),
            technique_graph_seen: false,
            latest_shader: None,
            latest_vertex_decl: None,
            weapon: None,
            image_serial: 0,
            attachment_names: [AttachmentNameRec::EMPTY; ATTACHMENT_NAME_CAP],
            attachment_name_n: 0,
            latest_attachment_name: None,
            walk_stage: "",
        })
    }

    fn bad_offset(&self, block: usize, offset: usize, size: usize) -> ZoneError {
        ZoneError::BadOffset {
            block,
            offset,
            size,
            stage: self.walk_stage,
        }
    }

    pub fn wire_format(&self) -> Iw5WireFormat {
        self.format
    }

    pub fn pointer_bytes(&self) -> usize {
        self.format.pointer_bytes()
    }

    pub fn layout(&self, x86: usize, x64: usize) -> usize {
        match self.format {
            Iw5WireFormat::X86 => x86,
            Iw5WireFormat::X64 => x64,
        }
    }

    pub fn latest_xmodel(&self) -> Option<XModelGeometry> {
        self.xmodel
    }

    pub fn record_xmodel_surfs_array(&mut self, surfaces: Option<Ptr>) {
        self.latest_xmodel_surfs = surfaces;
    }

    pub fn take_latest_xmodel_surfs_array(&mut self) -> Option<Ptr> {
        self.latest_xmodel_surfs.take()
    }

    pub fn record_xmodel_surfs_name(&mut self, name: Option<Ptr>) {
        self.latest_xmodel_surfs_name = name;
    }

    pub fn take_latest_xmodel_surfs_name(&mut self) -> Option<Ptr> {
        self.latest_xmodel_surfs_name.take()
    }

    pub fn insert_slot_bound_to(&self, body: Ptr) -> Option<Ptr> {
        match self.last_insert_binding {
            Some((slot, bound)) if bound == body => Some(slot),
            _ => None,
        }
    }

    pub fn publish_xmodel_surfs_insert(&mut self, slot: Ptr, surfaces: Option<Ptr>) -> Result<()> {
        let encoded = surfaces.map_or(0, ZonePtr::encode_offset);
        self.write_pointer_at(slot, 0, u64::from(encoded))
    }

    pub fn xmodel_surfs_array_at_alias(&self, target: Ptr) -> Option<Ptr> {
        if !self.is_insert_slot(target) {
            return None;
        }
        match self.u32_at(target, 0).map(ZonePtr::decode) {
            Ok(ZonePtr::Offset(array)) => Some(array),
            _ => None,
        }
    }

    pub fn record_light_def(&mut self, geometry: GfxLightDefGeometry) {
        if self.light_def_count >= MAX_LIGHT_DEFS {
            return;
        }
        self.light_defs[self.light_def_count] = geometry;
        self.light_def_count += 1;
    }

    pub fn record_image(&mut self, image: GfxImageGeometry) {
        self.latest_image = Some(image);
        self.image_serial = self.image_serial.wrapping_add(1);
    }

    pub fn image_serial(&self) -> u32 {
        self.image_serial
    }

    pub fn record_material(&mut self, geometry: MaterialGeometry) {
        self.latest_material = Some(geometry);
    }

    pub fn record_technique_set(&mut self, geometry: TechniqueSetGeometry) {
        self.latest_technique_set = Some(geometry);
    }

    pub fn record_shader(&mut self, shader: ShaderGeometry) {
        self.latest_shader = Some(shader);
    }

    pub fn record_vertex_decl(&mut self, decl: VertexDeclGeometry) {
        self.latest_vertex_decl = Some(decl);
    }

    fn remember_attachment_name_key(&mut self, key: Ptr, name: Option<Ptr>) {
        if self.attachment_name(key).is_some() || self.attachment_name_n >= ATTACHMENT_NAME_CAP {
            return;
        }
        self.attachment_names[self.attachment_name_n] = AttachmentNameRec { key, name };
        self.attachment_name_n += 1;
    }

    pub fn set_latest_attachment_name(&mut self, name: Option<Ptr>) {
        self.latest_attachment_name = name;
    }

    pub fn commit_attachment_name(&mut self, slot: Ptr, insert_slot: Option<Ptr>) {
        let name = self.latest_attachment_name;
        self.remember_attachment_name_key(slot, name);
        if let Some(insert_slot) = insert_slot {
            self.remember_attachment_name_key(insert_slot, name);
        }
    }

    pub fn alias_attachment_name(&mut self, slot: Ptr, target: Ptr) {
        let Some(name) = self
            .attachment_name(target)
            .or_else(|| self.attachment_name(self.resolve_alias(target)))
        else {
            return;
        };
        self.remember_attachment_name_key(slot, name);
    }

    pub fn attachment_name(&self, key: Ptr) -> Option<Option<Ptr>> {
        self.attachment_names[..self.attachment_name_n]
            .iter()
            .find(|rec| rec.key == key)
            .map(|rec| rec.name)
    }

    pub fn alloc_load(&mut self, align: usize, size: usize) -> Result<Ptr> {
        let b = self.top()?;
        let pos = align_up(self.offsets[b], align);
        let end = pos + size;
        if end > self.blocks[b].len() {
            return Err(ZoneError::BlockOverflow {
                block: b,
                end,
                size: self.blocks[b].len(),
            });
        }

        if BLOCK_TYPES[b] == BlockType::Runtime {
            self.blocks[b][pos..end].fill(0);
        } else {
            let s = self.cursor;
            if s + size > self.data.len() {
                return Err(ZoneError::Truncated {
                    at: s,
                    needed: size,
                    len: self.data.len(),
                });
            }
            self.blocks[b][pos..end].copy_from_slice(&self.data[s..s + size]);
            self.cursor += size;
        }

        self.offsets[b] = end;
        let body = Ptr {
            block: b as u8,
            offset: pos as u32,
        };
        self.bind_pending_insert(body)?;
        Ok(body)
    }

    pub fn load_string(&mut self) -> Result<Ptr> {
        let b = self.top()?;
        let start = self.offsets[b];
        let mut off = start;
        loop {
            if off >= self.blocks[b].len() {
                return Err(ZoneError::BlockOverflow {
                    block: b,
                    end: off,
                    size: self.blocks[b].len(),
                });
            }
            if self.cursor >= self.data.len() {
                return Err(ZoneError::UnterminatedString { block: b });
            }
            let byte = self.data[self.cursor];
            self.cursor += 1;
            self.blocks[b][off] = byte;
            off += 1;
            if byte == 0 {
                break;
            }
        }
        self.offsets[b] = off;
        let body = Ptr {
            block: b as u8,
            offset: start as u32,
        };
        self.bind_pending_insert(body)?;
        Ok(body)
    }

    pub fn insert_pointer_slot(&mut self) -> Result<Ptr> {
        let b = XFILE_BLOCK_VIRTUAL;
        let width = self.pointer_bytes();
        let pos = align_up(self.offsets[b], width);
        let end = pos + width;
        if end > self.blocks[b].len() {
            return Err(ZoneError::BlockOverflow {
                block: b,
                end,
                size: self.blocks[b].len(),
            });
        }
        self.offsets[b] = end;
        Ok(Ptr {
            block: b as u8,
            offset: pos as u32,
        })
    }

    fn bind_pending_insert(&mut self, body: Ptr) -> Result<()> {
        let Some(slot) = self.pending_insert.take() else {
            return Ok(());
        };
        self.fixup_slot(slot, body)?;
        self.mark_insert_slot(slot);
        self.last_insert_binding = Some((slot, body));
        Ok(())
    }

    pub fn next_ptr(&self, align: usize) -> Result<Ptr> {
        let block = self.top()?;
        Ok(Ptr {
            block: block as u8,
            offset: align_up(self.offsets[block], align) as u32,
        })
    }

    pub fn ptr_at(&self, p: Ptr, off: usize) -> Result<ZonePtr> {
        let raw = match self.format {
            Iw5WireFormat::X86 => u64::from(self.u32_at(p, off)?),
            Iw5WireFormat::X64 => u64::from_le_bytes(self.bytes_at(p, off, 8)?.try_into().unwrap()),
        };
        self.decode_pointer(raw).map_err(|e| match e {
            ZoneError::InvalidWirePointer {
                raw, format, stage, ..
            } => ZoneError::InvalidWirePointer {
                raw,
                format,
                stage,
                block: p.block,
                at: p.offset.wrapping_add(off as u32),
            },
            other => other,
        })
    }

    pub fn decode_pointer(&self, raw: u64) -> Result<ZonePtr> {
        match WirePointer::decode(raw, self.format) {
            Some(WirePointer::Null) => Ok(ZonePtr::Null),
            Some(WirePointer::Following) => Ok(ZonePtr::Following),
            Some(WirePointer::Insert) => Ok(ZonePtr::Insert),
            Some(WirePointer::Offset(p)) => Ok(ZonePtr::Offset(p)),
            None => Err(ZoneError::InvalidWirePointer {
                raw,
                format: self.format,
                stage: self.walk_stage,
                block: u8::MAX,
                at: 0,
            }),
        }
    }

    pub fn write_pointer_at(&mut self, p: Ptr, off: usize, raw: u64) -> Result<()> {
        self.decode_pointer(raw)?;
        let width = self.pointer_bytes();
        self.bytes_at(p, off, width)?;
        let start = p.offset as usize + off;
        self.blocks[p.block as usize][start..start + width]
            .copy_from_slice(&raw.to_le_bytes()[..width]);
        Ok(())
    }

    pub fn fixup_slot(&mut self, slot: Ptr, body: Ptr) -> Result<()> {
        if body.block as usize >= MAX_XFILE_COUNT || body.offset > OFFSET_MASK {
            return Err(self.bad_offset(
                body.block as usize,
                body.offset as usize,
                OFFSET_MASK as usize + 1,
            ));
        }
        self.write_pointer_at(slot, 0, u64::from(ZonePtr::encode_offset(body)))
    }
}
