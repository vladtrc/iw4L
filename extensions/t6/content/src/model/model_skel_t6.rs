use asset_core::WalkLocalMaterialIndex;
use asset_model::{
    CapturedMesh, ModelSkel, PoseCaptureGeometry, capture_bones, capture_model_pose,
    capture_surface_skin,
};
use ext_t6_fastfile::{Ptr, ZoneLoad};
pub use xmodel_runtime::BoneCollision;

use super::packed_vertex::T6VertexPacker;

mod off {
    pub const NAME: u32 = 0;
    pub const NUM_BONES: u32 = 4;
    pub const NUM_ROOT_BONES: u32 = 5;
    pub const NUM_SURFS: u32 = 6;
    pub const BONE_NAMES: u32 = 8;
    pub const PARENT_LIST: u32 = 12;
    pub const QUATS: u32 = 16;
    pub const TRANS: u32 = 20;
    pub const PART_CLASSIFICATION: u32 = 24;
    pub const BASE_MAT: u32 = 28;
    pub const SURFS: u32 = 32;
    pub const MATERIAL_HANDLES: u32 = 36;
    pub const LOD_INFO: u32 = 40;
    pub const LOD_INFO_STRIDE: u32 = 28;
    pub const COLL_SURFS: u32 = 152;
    pub const NUM_COLL_SURFS: u32 = 156;
    pub const CONTENTS: u32 = 160;
    pub const BONE_INFO: u32 = 164;
    pub const RADIUS: u32 = 168;
    pub const NUM_LODS: u32 = 196;
    pub const COLL_LOD: u32 = 198;
    pub const SIZE: usize = 248;
}

const XSURFACE: u32 = 80;
const XSURFACE_PART_BITS: u32 = 48;
const XSURFACE_PART_BITS_WORDS: usize = 5;
const DOBJ_ANIM_MAT: usize = 32;
const GFX_PACKED_VERTEX: u32 = 32;
const XRIGID_VERT_LIST: usize = 12;
const XMODEL_QUAT: usize = 8;
const XBONE_INFO: u32 = 44;
const XMODEL_COLL_SURF: u32 = 44;
const XMODEL_COLL_TRI: u32 = 48;

struct Reader<'z>(&'z ZoneLoad);

impl<'z> Reader<'z> {
    fn bytes(&self, p: Ptr, len: usize) -> Option<&'z [u8]> {
        self.0.blocks.bytes(p, len).ok()
    }
    fn u8(&self, p: Ptr) -> Option<u8> {
        Some(self.bytes(p, 1)?[0])
    }
    fn u16(&self, p: Ptr) -> Option<u16> {
        Some(u16::from_le_bytes(self.bytes(p, 2)?.try_into().ok()?))
    }
    fn i16(&self, p: Ptr) -> Option<i16> {
        Some(i16::from_le_bytes(self.bytes(p, 2)?.try_into().ok()?))
    }
    fn u32(&self, p: Ptr) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(p, 4)?.try_into().ok()?))
    }
    fn i32(&self, p: Ptr) -> Option<i32> {
        Some(self.u32(p)? as i32)
    }
    fn f32(&self, p: Ptr) -> Option<f32> {
        Some(f32::from_bits(self.u32(p)?))
    }
    fn ptr(&self, p: Ptr) -> Option<Option<Ptr>> {
        self.0.blocks.ptr_at(p).ok()
    }
}

#[derive(Clone, Copy)]
pub struct T6Model<'z> {
    load: &'z ZoneLoad,
    header: &'z [u8],
}

impl<'z> T6Model<'z> {
    pub fn new(load: &'z ZoneLoad, asset: &'z ext_t6_fastfile::LoadedAsset) -> Option<Self> {
        (asset.ty == ext_t6_fastfile::AssetType::XModel && asset.header.len() >= off::SIZE)
            .then_some(Self {
                load,
                header: &asset.header,
            })
    }

    fn h_u8(&self, o: u32) -> u8 {
        self.header[o as usize]
    }
    fn h_u16(&self, o: u32) -> u16 {
        u16::from_le_bytes(self.header[o as usize..o as usize + 2].try_into().unwrap())
    }
    fn h_u32(&self, o: u32) -> u32 {
        u32::from_le_bytes(self.header[o as usize..o as usize + 4].try_into().unwrap())
    }
    fn h_f32(&self, o: u32) -> f32 {
        f32::from_bits(self.h_u32(o))
    }
    fn h_ptr(&self, o: u32) -> Option<Ptr> {
        let raw = self.h_u32(o);
        (raw != 0 && raw < 0xFFFF_FFFE).then(|| Ptr {
            block: ((raw - 1) >> 29) as u8,
            offset: (raw - 1) & 0x1FFF_FFFF,
        })
    }

    pub fn name(&self) -> Option<&'z str> {
        core::str::from_utf8(self.load.blocks.cstr(self.h_ptr(off::NAME)?).ok()?).ok()
    }

    pub fn collision(&self) -> Option<(i16, u32, Vec<xmodel_runtime::CollSurfCollision>)> {
        let (_, surfaces) = capture_collision(
            &Reader(self.load),
            self,
            usize::from(self.h_u8(off::NUM_BONES)),
        )?;
        Some((
            self.h_u16(off::COLL_LOD) as i16,
            self.h_u32(off::CONTENTS),
            surfaces,
        ))
    }

    pub fn surface_count(&self) -> usize {
        usize::from(self.h_u8(off::NUM_SURFS))
    }

    pub fn surface_ptr(&self, index: usize) -> Option<Ptr> {
        (index < self.surface_count())
            .then(|| {
                self.h_ptr(off::SURFS)
                    .map(|p| p.at(index as u32 * XSURFACE))
            })
            .flatten()
    }

    pub fn material_slot(&self, index: usize) -> Option<Ptr> {
        Some(self.h_ptr(off::MATERIAL_HANDLES)?.at(4 * index as u32))
    }
}

pub fn capture_model_skel_t6(
    model: T6Model<'_>,
    material_of: impl FnMut(usize) -> Option<WalkLocalMaterialIndex>,
) -> Option<ModelSkel> {
    capture_model_skel_t6_with_packer(model, material_of, &mut T6VertexPacker::default())
}

pub fn capture_model_skel_t6_with_packer(
    model: T6Model<'_>,
    mut material_of: impl FnMut(usize) -> Option<WalkLocalMaterialIndex>,
    vertex_packer: &mut T6VertexPacker,
) -> Option<ModelSkel> {
    let r = Reader(model.load);
    let name = model.name()?.to_owned();
    let num_bones = usize::from(model.h_u8(off::NUM_BONES));
    let num_root_bones = usize::from(model.h_u8(off::NUM_ROOT_BONES));
    let surface_count = model.surface_count();
    let surfaces = model.h_ptr(off::SURFS)?;
    let bone_names = model.h_ptr(off::BONE_NAMES)?;
    let base_mat = model.h_ptr(off::BASE_MAT)?;

    let captured_bones = capture_bones(
        num_bones,
        DOBJ_ANIM_MAT,
        |off| r.u16(bone_names.at(off as u32)),
        |id| model.load.script_string(id).unwrap_or("").to_owned(),
        |off| r.f32(base_mat.at(off as u32)),
    )?;

    let pose = capture_model_pose(
        PoseCaptureGeometry {
            name: name.clone(),
            num_bones,
            num_root_bones,
            scale: 1.0,
            no_scale_part_bits: [0; 6],
            parent_list: model.h_ptr(off::PARENT_LIST),
            quats: model.h_ptr(off::QUATS),
            trans: model.h_ptr(off::TRANS),
        },
        &captured_bones.bone_name_strs,
        &captured_bones.bones,
        XMODEL_QUAT,
        12,
        |p, o| r.u8(p.at(o as u32)),
        |p, o| r.i16(p.at(o as u32)),
        |p, o| r.f32(p.at(o as u32)),
    );

    let mut mesh = CapturedMesh::default();
    let mut surface_materials = Vec::with_capacity(surface_count);
    let mut surface_part_bits = Vec::with_capacity(surface_count);
    let mut surface_deformed = Vec::with_capacity(surface_count);
    let mut surface_vert_list_count = Vec::with_capacity(surface_count);

    for surface_index in 0..surface_count {
        let surface = surfaces.at(surface_index as u32 * XSURFACE);
        let vert_list_count = usize::from(r.u8(surface.at(1))?);
        surface_deformed.push(Some(r.u16(surface.at(2))? & 0x80 != 0));
        surface_vert_list_count.push(Some(vert_list_count as u32));
        let vertex_count = usize::from(r.u16(surface.at(4))?);
        let tri_count = usize::from(r.u16(surface.at(6))?);
        let vertices = r.ptr(surface.at(32))??;
        let triangles = r.ptr(surface.at(12))??;
        let mut part_bits = [0u32; 6];
        for (i, bits) in part_bits
            .iter_mut()
            .enumerate()
            .take(XSURFACE_PART_BITS_WORDS)
        {
            *bits = r.u32(surface.at(XSURFACE_PART_BITS + 4 * i as u32))?;
        }
        let skins = capture_surface_skin(
            vertex_count,
            vert_list_count,
            num_bones,
            [40, 16, XRIGID_VERT_LIST],
            false,
            |off| r.ptr(surface.at(off as u32)),
            |off| r.i16(surface.at(off as u32)),
            |p, off| r.u16(p.at(off as u32)),
            || {},
        )?;
        mesh.append_surface(
            &skins,
            tri_count,
            |vertex_index| {
                let vertex = vertices.at(vertex_index as u32 * GFX_PACKED_VERTEX);
                let packed = vertex_packer.repack(
                    r.bytes(vertex, GFX_PACKED_VERTEX as usize)?
                        .try_into()
                        .ok()?,
                );
                let pos = [r.f32(vertex)?, r.f32(vertex.at(4))?, r.f32(vertex.at(8))?];
                Some((pos, packed))
            },
            |off| r.u16(triangles.at(off as u32)),
        )?;
        surface_part_bits.push(part_bits);
        surface_materials.push(material_of(surface_index));
    }

    let lod_surf_span = core::array::from_fn(|lod| {
        let record = off::LOD_INFO + lod as u32 * off::LOD_INFO_STRIDE;
        (model.h_u16(record + 6), model.h_u16(record + 4))
    });
    let lod_dist =
        core::array::from_fn(|lod| model.h_f32(off::LOD_INFO + lod as u32 * off::LOD_INFO_STRIDE));

    let bone_part_classification = match model.h_ptr(off::PART_CLASSIFICATION) {
        Some(classes) => (0..num_bones as u32)
            .map(|bone| r.u8(classes.at(bone)))
            .collect::<Option<Vec<_>>>()?,
        None => Vec::new(),
    };
    let (bone_collision, coll_surfs) = capture_collision(&r, &model, num_bones)?;
    Some(ModelSkel {
        name,
        bones: captured_bones.bones,
        bone_collision,
        bone_part_classification,
        bone_names: captured_bones.bone_name_strs,
        tag_view: captured_bones.tag_view,
        tag_weapon: captured_bones.tag_weapon,
        pose,
        positions: mesh.positions.into(),
        indices: mesh.indices.into(),
        surface_materials,
        surface_vertex_ranges: mesh.surface_vertex_ranges,
        surface_index_ranges: mesh.surface_index_ranges,
        surface_part_bits,
        surface_deformed,
        surface_vert_list_count,
        vert_skin: mesh.vert_skin.into(),
        rigid_verts: mesh.rigid_verts,
        blend_verts: mesh.blend_verts,
        packed_vertices: mesh.packed_vertices.into(),
        radius: Some(model.h_f32(off::RADIUS)),
        bounds: None,
        contents: Some(model.h_u32(off::CONTENTS)),
        coll_lod: model.h_u16(off::COLL_LOD) as i16,
        coll_surfs,
        movement_brushes: Vec::new(),
        physics_bounds: None,
        mount_tag: None,
        lod: Some(asset_model::ModelLodSelector {
            family: asset_core::FamilyId::new("t6"),
            lod_start: 0,
            num_lods: model.h_u16(off::NUM_LODS) as i16,
            lod_dist,
        }),
        lod_smc: None,
        lod_part_bits: None,
        lod_surf_span,
    })
}

#[allow(clippy::type_complexity)]
fn capture_collision(
    r: &Reader<'_>,
    model: &T6Model<'_>,
    num_bones: usize,
) -> Option<(
    Vec<Option<BoneCollision>>,
    Vec<xmodel_runtime::CollSurfCollision>,
)> {
    let bounds = |row: Ptr, o: u32| {
        let mut midpoint = [0.0; 3];
        let mut half_size = [0.0; 3];
        for axis in 0..3u32 {
            let min = r.f32(row.at(o + axis * 4))?;
            let max = r.f32(row.at(o + 12 + axis * 4))?;
            if !min.is_finite() || !max.is_finite() || min > max {
                return None;
            }
            midpoint[axis as usize] = (min + max) * 0.5;
            half_size[axis as usize] = (max - min) * 0.5;
        }
        Some((midpoint, half_size))
    };
    let mut bones = Vec::new();
    if let Some(info) = model.h_ptr(off::BONE_INFO) {
        let classes = model.h_ptr(off::PART_CLASSIFICATION)?;
        for bone in 0..num_bones as u32 {
            let row = info.at(bone * XBONE_INFO);
            let radius_sq = r.f32(row.at(36))?;
            if radius_sq == 0.0 {
                bones.push(None);
                continue;
            }
            if !radius_sq.is_finite() || radius_sq < 0.0 {
                return None;
            }
            let (midpoint, half_size) = bounds(row, 0)?;
            bones.push(Some(BoneCollision {
                midpoint,
                half_size,
                radius_sq,
                part_classification: r.u8(classes.at(bone))?,
            }));
        }
    }
    let num_coll_surfs = usize::try_from(model.h_u32(off::NUM_COLL_SURFS) as i32).ok()?;
    let mut surfs = Vec::with_capacity(num_coll_surfs);
    if num_coll_surfs != 0 {
        let arr = model.h_ptr(off::COLL_SURFS)?;
        for i in 0..num_coll_surfs as u32 {
            let row = arr.at(i * XMODEL_COLL_SURF);
            let (midpoint, half_size) = bounds(row, 8)?;
            let bone = u16::try_from(r.i32(row.at(32))?).ok()?;
            if usize::from(bone) >= num_bones {
                return None;
            }
            let num = usize::try_from(r.i32(row.at(4))?).ok()?;
            let mut tris = Vec::with_capacity(num);
            if num != 0 {
                let tri_arr = r.ptr(row)??;
                for t in 0..num as u32 {
                    let tri = tri_arr.at(t * XMODEL_COLL_TRI);
                    let vec4 = |o: u32| {
                        let v = [
                            r.f32(tri.at(o))?,
                            r.f32(tri.at(o + 4))?,
                            r.f32(tri.at(o + 8))?,
                            r.f32(tri.at(o + 12))?,
                        ];
                        v.iter().all(|x| x.is_finite()).then_some(v)
                    };
                    tris.push(xmodel_runtime::CollTri {
                        plane: vec4(0)?,
                        svec: vec4(16)?,
                        tvec: vec4(32)?,
                    });
                }
            }
            surfs.push(xmodel_runtime::CollSurfCollision {
                bone,
                contents: r.u32(row.at(36))?,
                surf_flags: r.u32(row.at(40))?,
                midpoint,
                half_size,
                tris,
            });
        }
    }
    Some((bones, surfs))
}
