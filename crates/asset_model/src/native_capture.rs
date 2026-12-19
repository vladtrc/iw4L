//! Shared capture operations for native family adapters.
use crate::{BoneBind, VertSkin};
use asset_iw4::size as sz;

pub fn decode_blended_skin(
    mut skins: Vec<VertSkin>,
    first_vertex: usize,
    counts: [usize; 4],
    bone_at: impl Fn(u16) -> Option<u8>,
    read: impl Fn(usize) -> Option<u16>,
) -> Option<Vec<VertSkin>> {
    let vertex_count = skins.len();
    let mut cursor = 0usize;
    let mut vertex = first_vertex;
    let take = |cursor: &mut usize, n: usize| -> Option<()> {
        *cursor = cursor.checked_add(n)?;
        Some(())
    };
    for (bucket, count) in counts.iter().enumerate() {
        let influences = bucket + 1;
        for _ in 0..*count {
            let words = 1 + (influences - 1) * 2;
            let start = cursor;
            take(&mut cursor, words)?;
            let mut skin = VertSkin::default();
            let b0 = read(start * 2)?;
            skin.bones[0] = bone_at(b0)?;
            let mut remaining = 1.0f32;
            for extra in 1..influences {
                let off = start + 1 + (extra - 1) * 2;
                let b = read(off * 2)?;
                let raw = read(off * 2 + 2)?;
                let w = dpvs_iw4::skin_blend_weight(raw);
                skin.bones[extra] = bone_at(b)?;
                skin.set_weight(extra, w);
                skin.set_extra_weight(extra, raw);
                remaining -= w;
            }
            skin.set_weight(0, remaining);
            if vertex >= vertex_count {
                return None;
            }
            skins[vertex] = skin;
            vertex += 1;
        }
    }
    if vertex != vertex_count {
        return None;
    }
    Some(skins)
}

pub fn capture_base_matrices(bones: &[BoneBind]) -> Vec<(glam::Quat, glam::Vec3)> {
    bones
        .iter()
        .map(|b| {
            (
                glam::Quat::from_array(b.quat),
                glam::Vec3::from_array(b.trans),
            )
        })
        .collect()
}

pub struct CapturedBones {
    pub bones: Vec<BoneBind>,
    pub bone_name_strs: Vec<String>,
    pub tag_view: Option<usize>,
    pub tag_weapon: Option<usize>,
}
pub fn capture_bones(
    num_bones: usize,
    matrix_stride: usize,
    read_id: impl Fn(usize) -> Option<u16>,
    name_of: impl Fn(u16) -> String,
    read_mat: impl Fn(usize) -> Option<f32>,
) -> Option<CapturedBones> {
    let mut bones = Vec::with_capacity(num_bones);
    let mut bone_name_strs = Vec::with_capacity(num_bones);
    let mut tag_view = None;
    let mut tag_weapon = None;
    for i in 0..num_bones {
        let id = read_id(i * 2)?;
        let bone_name = name_of(id);
        if bone_name == "tag_view" && tag_view.is_none() {
            tag_view = Some(i);
        }
        if bone_name == "tag_weapon" && tag_weapon.is_none() {
            tag_weapon = Some(i);
        }
        bone_name_strs.push(bone_name);
        let m = i * matrix_stride;
        bones.push(BoneBind {
            quat: [
                read_mat(m + 0)?,
                read_mat(m + 4)?,
                read_mat(m + 8)?,
                read_mat(m + 12)?,
            ],
            trans: [read_mat(m + 16)?, read_mat(m + 20)?, read_mat(m + 24)?],
        });
    }

    Some(CapturedBones {
        bones,
        bone_name_strs,
        tag_view,
        tag_weapon,
    })
}

pub fn capture_rigid_skin(
    skins: &mut [VertSkin],
    vert_list_count: usize,
    stride: usize,
    bone_at: impl Fn(u16) -> Option<u8>,
    read: impl Fn(usize) -> Option<u16>,
) -> Option<usize> {
    let vertex_count = skins.len();
    let mut vertex = 0usize;
    for i in 0..vert_list_count {
        let entry = i * stride;
        let bone_offset = read(entry)?;
        let run = read(entry + 2)? as usize;
        let bone = bone_at(bone_offset)?;
        for _ in 0..run {
            if vertex >= vertex_count {
                break;
            }
            skins[vertex] = VertSkin::rigid(bone);
            vertex += 1;
        }
    }
    Some(vertex)
}

pub struct PoseCaptureGeometry<P> {
    pub name: String,
    pub num_bones: usize,
    pub num_root_bones: usize,
    pub scale: f32,
    pub no_scale_part_bits: [u32; 6],
    pub parent_list: Option<P>,
    pub quats: Option<P>,
    pub trans: Option<P>,
}
pub fn capture_model_pose<P: Copy>(
    geometry: PoseCaptureGeometry<P>,
    bone_names: &[String],
    bones: &[BoneBind],
    quat_stride: usize,
    trans_stride: usize,
    read_u8: impl Fn(P, usize) -> Option<u8>,
    read_i16: impl Fn(P, usize) -> Option<i16>,
    read_f32: impl Fn(P, usize) -> Option<f32>,
) -> Option<xmodel_runtime::ModelPoseSrc> {
    use xmodel_runtime::ModelPoseSrc;
    let num_child = geometry.num_bones.saturating_sub(geometry.num_root_bones);
    let parent_list = if num_child == 0 {
        Vec::new()
    } else {
        let arr = geometry.parent_list?;
        (0..num_child)
            .map(|i| read_u8(arr, i))
            .collect::<Option<Vec<_>>>()?
    };
    let quats = if num_child == 0 {
        Vec::new()
    } else {
        let arr = geometry.quats?;
        (0..num_child)
            .map(|i| {
                let o = i * quat_stride;
                Some([
                    read_i16(arr, o)?,
                    read_i16(arr, o + 2)?,
                    read_i16(arr, o + 4)?,
                    read_i16(arr, o + 6)?,
                ])
            })
            .collect::<Option<Vec<_>>>()?
    };
    let trans = if num_child == 0 {
        Vec::new()
    } else {
        let arr = geometry.trans?;
        (0..num_child)
            .map(|i| {
                let o = i * trans_stride;
                Some([
                    read_f32(arr, o)?,
                    read_f32(arr, o + 4)?,
                    read_f32(arr, o + 8)?,
                ])
            })
            .collect::<Option<Vec<_>>>()?
    };
    let base_mat = capture_base_matrices(bones);
    Some(ModelPoseSrc {
        name: geometry.name,
        num_bones: geometry.num_bones,
        num_root_bones: geometry.num_root_bones,
        scale: geometry.scale,
        no_scale_part_bits: geometry.no_scale_part_bits,
        bone_names: bone_names.to_vec(),
        parent_list,
        quats,
        trans,
        base_mat,
        root_rest: None,
        animation_reference: None,
    })
}

#[derive(Default)]
pub struct CapturedMesh {
    pub positions: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    pub packed_vertices: Vec<[u8; sz::GFX_PACKED_VERTEX]>,
    pub vert_skin: Vec<VertSkin>,
    pub rigid_verts: usize,
    pub blend_verts: usize,
    pub surface_vertex_ranges: Vec<(usize, usize)>,
    pub surface_index_ranges: Vec<(usize, usize)>,
}
impl CapturedMesh {
    pub fn append_surface(
        &mut self,
        skins: &[VertSkin],
        tri_count: usize,
        mut read_vertex: impl FnMut(usize) -> Option<([f32; 3], [u8; sz::GFX_PACKED_VERTEX])>,
        read_index: impl Fn(usize) -> Option<u16>,
    ) -> Option<()> {
        let base = self.positions.len();
        let index_start = self.indices.len();
        for (i, skin) in skins.iter().copied().enumerate() {
            let (position, packed) = read_vertex(i)?;
            self.positions.push(position);
            self.packed_vertices.push(packed);
            if skin.is_rigid() {
                self.rigid_verts += 1;
            } else {
                self.blend_verts += 1;
            }
            self.vert_skin.push(skin);
        }
        for index_offset in 0..tri_count * 3 {
            let index = read_index(index_offset * 2)?;
            if usize::from(index) >= skins.len() {
                return None;
            }
            self.indices.push(base as u32 + u32::from(index));
        }
        self.surface_vertex_ranges.push((base, skins.len()));
        self.surface_index_ranges
            .push((index_start, self.indices.len() - index_start));
        Some(())
    }
}

/// IW5 appends blended vertices after rigid runs; T5 starts its blend
/// buckets at zero. Keep that family-specific choice explicit.
pub fn capture_surface_skin<P: Copy>(
    vertex_count: usize,
    vert_list_count: usize,
    num_bones: usize,
    [rigid_list_offset, vert_info_offset, rigid_stride]: [usize; 3],
    preserve_rigid_prefix: bool,
    pointer: impl Fn(usize) -> Option<Option<P>>,
    read_count: impl Fn(usize) -> Option<i16>,
    read_word: impl Fn(P, usize) -> Option<u16>,
    missing_blend: impl FnOnce(),
) -> Option<Vec<VertSkin>> {
    const BONE_STRIDE: u16 = 64;
    let mut skins = vec![VertSkin::default(); vertex_count];
    let bone_at = |raw: u16| {
        if !raw.is_multiple_of(BONE_STRIDE) {
            return None;
        }
        let bone = raw / BONE_STRIDE;
        ((bone as usize) < num_bones)
            .then(|| u8::try_from(bone).ok())
            .flatten()
    };
    let mut rigid_assigned = 0;
    if vert_list_count > 0
        && let Some(Some(list)) = pointer(rigid_list_offset)
    {
        let n = capture_rigid_skin(&mut skins, vert_list_count, rigid_stride, bone_at, |off| {
            read_word(list, off)
        })?;
        if preserve_rigid_prefix {
            rigid_assigned = n;
        }
        if n == vertex_count {
            return Some(skins);
        }
    }
    let mut counts = [0; 4];
    for (i, count) in counts.iter_mut().enumerate() {
        *count = read_count(vert_info_offset + i * 2)?.max(0) as usize;
    }
    let blend_ptr = match pointer(vert_info_offset + 8)? {
        Some(ptr) => ptr,
        None if counts.iter().all(|&c| c == 0) => {
            if rigid_assigned > 0 {
                return Some(skins);
            }
            missing_blend();
            skins.fill(VertSkin::rigid(0));
            return Some(skins);
        }
        None => return None,
    };
    decode_blended_skin(skins, rigid_assigned, counts, bone_at, |off| {
        read_word(blend_ptr, off)
    })
}

#[allow(clippy::too_many_arguments)]
pub fn build_captured_model_skel(
    name: String,
    captured_bones: CapturedBones,
    pose: Option<xmodel_runtime::ModelPoseSrc>,
    bone_collision: Vec<Option<crate::BoneCollision>>,
    bone_part_classification: Vec<u8>,
    mesh: CapturedMesh,
    surface_materials: Vec<Option<asset_core::WalkLocalMaterialIndex>>,
    surface_part_bits: Vec<[u32; 6]>,
    surface_deformed: Vec<Option<bool>>,
    surface_vert_list_count: Vec<Option<u32>>,
    radius: Option<f32>,
) -> crate::ModelSkel {
    crate::ModelSkel {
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
        radius,
        bounds: None,
        contents: None,
        coll_lod: 0,
        coll_surfs: Vec::new(),
        movement_brushes: Vec::new(),
        physics_bounds: None,
        mount_tag: None,
        lod: None,
        lod_smc: None,
        lod_part_bits: None,
        lod_surf_span: [(0, 0); 4],
    }
}

#[macro_export]
macro_rules! define_native_model_capture_helpers {
    (
        ff: $ff:ident,
        fpv: $fpv:ident,
        body: $body:ident,
        world_weapon: $world_weapon:ident,
        xmodel: $xmodel:ident,
        capture_impl: $capture_impl:ident,
        call_impl: |$s:ident, $st:ident, $g:ident, $n:ident, $m:ident| $call_impl:expr
    ) => {
        $crate::define_native_model_capture_helpers!(
            @classified $ff, ($fpv, Fpv), ($body, Soldier), ($world_weapon, WorldWeapon);
            |$s, $st, $g, $n, $m| $call_impl
        );

        pub fn $xmodel(
            $s: &$ff::ZoneStream<'_>,
            $st: &$ff::ScriptStrings,
            $g: $ff::XModelGeometry,
            materials: &asset_material::MaterialCatalog,
        ) -> Option<$crate::ModelSkel> {
            let $n = $g.name.and_then(|p| $s.cstr(p).ok())?.to_owned();
            let $m = Some(materials);
            $call_impl
        }

        fn capture_bones_from_stream(
            stream: &$ff::ZoneStream<'_>,
            strings: &$ff::ScriptStrings,
            geometry: &$ff::XModelGeometry,
            matrix_stride: usize,
        ) -> Option<$crate::CapturedBones> {
            let (bone_names, base_mat) = (geometry.bone_names?, geometry.base_mat?);
            $crate::capture_bones(
                geometry.num_bones,
                matrix_stride,
                |off| stream.u16_at(bone_names, off).ok(),
                |id| strings.get(stream, id).unwrap_or("").to_owned(),
                |off| stream.f32_at(base_mat, off).ok(),
            )
        }

        fn read_part_classification(
            stream: &$ff::ZoneStream<'_>,
            geometry: &$ff::XModelGeometry,
        ) -> Option<Vec<u8>> {
            match geometry.part_classification {
                Some(classes) => (0..geometry.num_bones)
                    .map(|b| stream.u8_at(classes, b))
                    .collect::<Result<Vec<_>, _>>()
                    .ok(),
                None => Some(Vec::new()),
            }
        }

        fn resolve_offset_ptr(stream: &$ff::ZoneStream<'_>, parent: $ff::Ptr, off: usize) -> Option<$ff::Ptr> {
            match stream.ptr_at(parent, off).ok()? {
                $ff::ZonePtr::Offset(p) => Some(stream.resolve_alias(p)),
                _ => None,
            }
        }

        fn append_packed_surface(
            mesh: &mut $crate::CapturedMesh,
            stream: &$ff::ZoneStream<'_>,
            vertices: $ff::Ptr,
            triangles: $ff::Ptr,
            skins: &[$crate::VertSkin],
            tri_count: usize,
            vertex_stride: usize,
        ) -> Option<()> {
            mesh.append_surface(
                skins,
                tri_count,
                |i| {
                    let v = vertices.at(i * vertex_stride);
                    let packed: [u8; asset_iw4::size::GFX_PACKED_VERTEX] = stream
                        .slice_at(v, 0, asset_iw4::size::GFX_PACKED_VERTEX)
                        .ok()?
                        .try_into()
                        .ok()?;
                    let pos = [stream.f32_at(v, 0).ok()?, stream.f32_at(v, 4).ok()?, stream.f32_at(v, 8).ok()?];
                    Some((pos, packed))
                },
                |off| stream.u16_at(triangles, off).ok(),
            )
        }

        #[allow(clippy::too_many_arguments)]
        fn decode_surface_skin_stream(
            stream: &$ff::ZoneStream<'_>,
            surface: $ff::Ptr,
            vertex_count: usize,
            vert_list_count: usize,
            num_bones: usize,
            layout: [usize; 3],
            preserve_rigid_prefix: bool,
            missing_blend: impl FnOnce(),
        ) -> Option<Vec<$crate::VertSkin>> {
            $crate::capture_surface_skin(
                vertex_count,
                vert_list_count,
                num_bones,
                layout,
                preserve_rigid_prefix,
                |off| match stream.ptr_at(surface, off).ok()? {
                    $ff::ZonePtr::Offset(p) => Some(Some(stream.resolve_alias(p))),
                    $ff::ZonePtr::Null => Some(None),
                    _ => None,
                },
                |off| stream.i16_at(surface, off).ok(),
                |p, off| stream.u16_at(p, off).ok(),
                missing_blend,
            )
        }

        #[allow(clippy::too_many_arguments)]
        fn capture_pose_from_stream(
            stream: &$ff::ZoneStream<'_>,
            geometry: &$ff::XModelGeometry,
            scale: f32,
            no_scale_part_bits: [u32; 6],
            bone_names: &[String],
            bones: &[$crate::BoneBind],
            quat_stride: usize,
            trans_stride: usize,
        ) -> Option<xmodel_runtime::ModelPoseSrc> {
            $crate::capture_model_pose(
                $crate::PoseCaptureGeometry {
                    name: geometry.name.and_then(|p| stream.cstr(p).ok()).unwrap_or("").to_owned(),
                    num_bones: geometry.num_bones,
                    num_root_bones: geometry.num_root_bones,
                    scale,
                    no_scale_part_bits,
                    parent_list: geometry.parent_list,
                    quats: geometry.quats,
                    trans: geometry.trans,
                },
                bone_names,
                bones,
                quat_stride,
                trans_stride,
                |p, o| stream.u8_at(p, o).ok(),
                |p, o| stream.i16_at(p, o).ok(),
                |p, o| stream.f32_at(p, o).ok(),
            )
        }
    };
    (@classified $ff:ident, $(($fn_name:ident, $kind:ident)),+; |$s:ident, $st:ident, $g:ident, $n:ident, $m:ident| $call_impl:expr) => {
        $(
            pub fn $fn_name(
                $s: &$ff::ZoneStream<'_>,
                $st: &$ff::ScriptStrings,
                $g: $ff::XModelGeometry,
                $m: Option<&asset_material::MaterialCatalog>,
            ) -> Option<$crate::ModelSkel> {
                let $n = $g.name.and_then(|p| $s.cstr(p).ok())?.to_owned();
                if super::policy::classify(&$n) != Some($crate::ModelKind::$kind) {
                    return None;
                }
                $call_impl
            }
        )+
    };
}
