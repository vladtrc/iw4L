use asset_iw4::size as sz;

use super::{AssetLinkSink, asset_ptr_at, follow_name};
use crate::{
    asset_type::AssetType,
    zone::{
        Ptr, Result, XFILE_BLOCK_INDEX, XFILE_BLOCK_VERTEX, XFILE_BLOCK_VIRTUAL, XModelGeometry,
        ZonePtr, ZoneStream,
    },
};

crate::impl_fastfile_model_loaders!(iw4);

/// Shared `XModel` / `XSurface` / `PhysCollmap` loaders instantiated for IW4, IW5, and T5.
#[macro_export]
macro_rules! impl_fastfile_model_loaders {
    ($family:ident) => {
        pub(super) fn load_xmodel(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
            $crate::fastfile_walk_stage!($family, s, "xmodel");
            let (hdr_size, ncs_off, bone_names_off, parent_list_off, quats_off, trans_off, part_class_off, base_mat_off, coll_surfs_off, bone_info_off, phys_preset_off) = $crate::fastfile_family!(
                $family,
                { (s.layout(sz::XMODEL, 408), s.layout(248, 336), s.layout(36, 40), s.layout(40, 48), s.layout(44, 56), s.layout(48, 64), s.layout(52, 72), s.layout(56, 80), s.layout(244, 328), s.layout(256, 344), s.layout(296, 392)) },
                { (s.layout(sz::XMODEL, 416), s.layout(sz::XMODEL_NUM_COLL_SURFS_OFF, 336), s.layout(sz::XMODEL_BONE_NAMES_OFF, 40), s.layout(40, 48), s.layout(44, 56), s.layout(48, 64), s.layout(52, 72), s.layout(56, 80), s.layout(sz::XMODEL_COLL_SURFS_OFF, 328), s.layout(sz::XMODEL_BONE_INFO_OFF, 344), s.layout(sz::XMODEL_PHYS_PRESET_OFF, 392)) },
                { (sz::XMODEL, sz::XMODEL_NUM_COLL_SURFS_OFF, 8, 12, 16, 20, 24, 28, sz::XMODEL_COLL_SURFS_OFF, sz::XMODEL_BONE_INFO_OFF, sz::XMODEL_PHYS_PRESET_OFF) }
            );
            let p = s.alloc_load(4, hdr_size)?;
            let counts_off = $crate::fastfile_layout!($family, s, 4, 8);
            let num_bones = s.u8_at(p, counts_off)? as usize;
            let num_root_bones = s.u8_at(p, counts_off + 1)? as usize;
            let num_surfs = s.u8_at(p, counts_off + 2)? as usize;
            let num_child = num_bones.saturating_sub(num_root_bones);
            let num_coll_surfs = s.i32_at(p, ncs_off)?.max(0) as usize;
            $crate::fastfile_iw_t5!($family, {}, { let num_collmaps = s.u8_at(p, sz::XMODEL_NUM_COLLMAPS_OFF)? as usize; });

            s.push(XFILE_BLOCK_VIRTUAL)?;
            follow_name(s, p, 0)?;

            s.plain_array(p, bone_names_off, 2, 2, num_bones)?;
            s.plain_array(p, parent_list_off, 1, 1, num_child)?;
            $crate::fastfile_iw_t5!(
                $family,
                {
                    s.plain_array(p, quats_off, 2, sz::XMODEL_QUAT, num_child)?;
                    s.plain_array(p, trans_off, 4, 4, num_child * 3)?;
                },
                {
                    s.plain_array(p, quats_off, 2, 2, 4 * num_child)?;
                    s.plain_array(p, trans_off, 4, 4, (sz::XMODEL_TRANS_OCCUPANCY / 4) * num_child)?;
                }
            );
            s.plain_array(p, part_class_off, 1, 1, num_bones)?;
            s.plain_array(p, base_mat_off, 4, sz::DOBJ_ANIM_MAT, num_bones)?;

            $crate::fastfile_iw_t5!(
                $family,
                {
                    let width = s.pointer_bytes();
                    let (handles_off, lod_info_off) = $crate::fastfile_iw4_other!(
                        $family,
                        { (s.layout(60, 88), s.layout(64, 96)) },
                        { (s.layout(sz::XMODEL_MATERIAL_HANDLES_OFF, 88), s.layout(sz::XMODEL_LOD_INFO_OFF, 96)) }
                    );
                    let handles = match s.ptr_at(p, handles_off)? {
                        ZonePtr::Following | ZonePtr::Insert => {
                            let arr = s.alloc_load(4, width * num_surfs)?;
                            $crate::fastfile_iw5_other!($family, { s.fixup_slot(p.at(handles_off), arr)?; }, {});
                            Some(arr)
                        }
                        ZonePtr::Offset(arr) => { s.note_offset(arr); Some(s.resolve_alias(arr)) }
                        ZonePtr::Null => None,
                    };
                    if let Some(arr) = handles {
                        for i in 0..num_surfs {
                            asset_ptr_at(s, links, AssetType::Material, arr.at(i * width))?;
                        }
                    }

                    let lod_info = s.layout(sz::XMODEL_LOD_INFO, 56);
                    $crate::fastfile_iw4_other!(
                        $family,
                        {
                            let (mut lod_xsurfaces, mut lod_surface_names) = ([None; 4], [None; 4]);
                            let (mut lod_numsurfs, mut lod_surf_index) = ([0u16; 4], [0u16; 4]);
                            for i in 0..4 {
                                let lp = p.at(lod_info_off + i * lod_info);
                                (lod_xsurfaces[i], lod_surface_names[i]) = load_lod_info(s, links, lp)?;
                                lod_numsurfs[i] = s.u16_at(lp, 4)?;
                                lod_surf_index[i] = s.u16_at(lp, 6)?;
                            }
                        },
                        {
                            let (mut lod0_surfaces, mut lod0_surfaces_name) = (None, None);
                            for i in 0..4 {
                                let lp = p.at(lod_info_off + i * lod_info);
                                s.walk_stage = "xmodel.lod";
                                asset_ptr_at(s, links, AssetType::XModelSurfs, lp.at(8))?;
                                if i == 0 {
                                    (lod0_surfaces, lod0_surfaces_name) = match s.ptr_at(lp, 8)? {
                                        ZonePtr::Offset(surfs) => {
                                            let (array, name) = links.xmodel_surfaces(surfs);
                                            (array.or_else(|| s.xmodel_surfs_array_at_alias(surfs)), name)
                                        }
                                        _ => (s.take_latest_xmodel_surfs_array(), s.take_latest_xmodel_surfs_name()),
                                    };
                                }
                            }
                        }
                    );
                },
                {
                    if always_alloc(s, p.at(32))? {
                        let arr = s.alloc_load(4, sz::XSURFACE * num_surfs)?;
                        s.fixup_slot(p.at(32), arr)?;
                        for i in 0..num_surfs { load_xsurface(s, arr.at(i * sz::XSURFACE))?; }
                    }
                    if always_alloc(s, p.at(36))? {
                        let arr = s.alloc_load(4, 4 * num_surfs)?;
                        s.fixup_slot(p.at(36), arr)?;
                        for i in 0..num_surfs { asset_ptr_at(s, links, AssetType::Material, arr.at(i * 4))?; }
                    }
                }
            );

            $crate::fastfile_walk_stage!($family, s, "xmodel.coll_surfs");
            let coll_surf = $crate::fastfile_layout!($family, s, sz::XMODEL_COLL_SURF, 48);
            let coll_tri_count_off = $crate::fastfile_layout!($family, s, 4, 8);
            let coll_present = $crate::fastfile_iw_t5!($family, { s.begin_body(p.at(coll_surfs_off))? }, { always_alloc(s, p.at(coll_surfs_off))? });
            let coll_surfs = if coll_present {
                let arr = s.alloc_load(4, coll_surf * num_coll_surfs)?;
                $crate::fastfile_iw_t5!($family, {}, { s.fixup_slot(p.at(coll_surfs_off), arr)?; });
                for i in 0..num_coll_surfs {
                    let cp = arr.at(i * coll_surf);
                    let tri_count = s.i32_at(cp, coll_tri_count_off)?.max(0) as usize;
                    s.plain_array(cp, 0, 4, sz::XMODEL_COLL_TRI, tri_count)?;
                }
                Some(arr)
            } else {
                $crate::fastfile_iw5_other!(
                    $family,
                    { match s.ptr_at(p, coll_surfs_off)? { ZonePtr::Offset(arr) => { s.note_offset(arr); Some(s.resolve_alias(arr)) } _ => None } },
                    { None }
                )
            };

            $crate::fastfile_iw_t5!(
                $family,
                { s.plain_array(p, bone_info_off, 4, sz::XBONE_INFO, num_bones)?; },
                {
                    if always_alloc(s, p.at(bone_info_off))? {
                        let arr = s.alloc_load(4, sz::XBONE_INFO * num_bones)?;
                        s.fixup_slot(p.at(bone_info_off), arr)?;
                    }
                    if always_alloc(s, p.at(sz::XMODEL_STREAM_INFO_OFF))? {
                        let arr = s.alloc_load(4, sz::XMODEL_HIGH_MIP_BOUNDS * num_surfs)?;
                        s.fixup_slot(p.at(sz::XMODEL_STREAM_INFO_OFF), arr)?;
                    }
                }
            );

            asset_ptr_at(s, links, AssetType::PhysPreset, p.at(phys_preset_off))?;
            $crate::fastfile_family!(
                $family,
                { asset_ptr_at(s, links, AssetType::PhysCollmap, p.at(s.layout(300, 400)))?; },
                { asset_ptr_at(s, links, AssetType::PhysCollMap, p.at(s.layout(sz::XMODEL_PHYS_COLLMAP_OFF, 400)))?; },
                {
                    if always_alloc(s, p.at(sz::XMODEL_COLLMAPS_OFF))? {
                        let arr = s.alloc_load(4, sz::COLLMAP * num_collmaps)?;
                        s.fixup_slot(p.at(sz::XMODEL_COLLMAPS_OFF), arr)?;
                        for i in 0..num_collmaps { load_collmap(s, arr.at(i * sz::COLLMAP))?; }
                    }
                    asset_ptr_at(s, links, AssetType::PhysConstraints, p.at(sz::XMODEL_PHYS_CONSTRAINTS_OFF))?;
                }
            );

            let retained_ptr = |s: &ZoneStream<'_>, off: usize| -> Result<Option<Ptr>> {
                Ok(match s.ptr_at(p, off)? { ZonePtr::Offset(q) => Some(s.resolve_alias(q)), _ => None })
            };
            let (name, bone_names, parent_list, quats, trans, part_classification, base_mat, bone_info) = (
                retained_ptr(s, 0)?, retained_ptr(s, bone_names_off)?, retained_ptr(s, parent_list_off)?,
                retained_ptr(s, quats_off)?, retained_ptr(s, trans_off)?, retained_ptr(s, part_class_off)?,
                retained_ptr(s, base_mat_off)?, retained_ptr(s, bone_info_off)?,
            );

            $crate::fastfile_family!(
                $family,
                {
                    let mut no_scale_part_bits = [0u32; 6];
                    for (i, w) in no_scale_part_bits.iter_mut().enumerate() { *w = s.u32_at(p, s.layout(12, 16) + i * 4)?; }
                    let phys_preset = match s.ptr_at(p, phys_preset_off)? { ZonePtr::Null => None, _ => Some(p.at(phys_preset_off)) };
                    let (mut lod_dist, mut lod_part_bits, mut lod_smc) = ([0.0f32; 4], [[0u32; 6]; 4], [[0u8; 4]; 4]);
                    for lod in 0..4 {
                        let lp_off = lod_info_off + lod * lod_info;
                        lod_dist[lod] = s.f32_at(p, lp_off)?;
                        let pb = lp_off + s.layout(0x0c, 16);
                        for (i, w) in lod_part_bits[lod].iter_mut().enumerate() { *w = s.u32_at(p, pb + i * 4)?; }
                        let smc = lp_off + s.layout(0x28, 48);
                        lod_smc[lod] = [s.u8_at(p, smc)?, s.u8_at(p, smc + 1)?, s.u8_at(p, smc + 2)?, s.u8_at(p, smc + 3)?];
                    }
                    s.record_xmodel(XModelGeometry {
                        name, material_handles: handles, material_handle_count: num_surfs,
                        surfaces: lod_xsurfaces[0], surface_count: lod_numsurfs[0] as usize,
                        lod_xsurfaces, lod_surface_names, lod_numsurfs, lod_surf_index,
                        num_bones, num_root_bones, scale: s.f32_at(p, s.layout(8, 12))?, no_scale_part_bits,
                        bone_names, parent_list, quats, trans, base_mat, part_classification, bone_info,
                        coll_surfs, num_coll_surfs: num_coll_surfs as i32,
                        coll_lod: i16::from(s.u8_at(p, s.layout(0xf2, 322))? as i8),
                        lod_dist, lod_part_bits, lod_smc,
                        num_lods: s.u8_at(p, s.layout(0xf1, 321))?, lod_start: s.u8_at(p, s.layout(0xf0, 320))?,
                        contents: s.u32_at(p, s.layout(0xfc, 340))?, radius: Some(s.f32_at(p, s.layout(0x104, 352))?),
                        bounds_mid: Some([s.f32_at(p, s.layout(0x108, 356))?, s.f32_at(p, s.layout(0x10c, 360))?, s.f32_at(p, s.layout(0x110, 364))?]),
                        bounds_half: Some([s.f32_at(p, s.layout(0x114, 368))?, s.f32_at(p, s.layout(0x118, 372))?, s.f32_at(p, s.layout(0x11c, 376))?]),
                        phys_preset,
                        phys_collmap: if s.ptr_at(p, s.layout(300, 400))?.is_null() { None } else { links.phys_collmap_geometry(p.at(s.layout(300, 400))) },
                    });
                },
                {
                    let mut no_scale_part_bits = [0u32; 6];
                    for (i, slot) in no_scale_part_bits.iter_mut().enumerate() { *slot = s.u32_at(p, s.layout(12, 16) + i * 4)?; }
                    s.record_xmodel(XModelGeometry {
                        name, material_handles: handles, surfaces: lod0_surfaces, surfaces_name: lod0_surfaces_name,
                        surface_count: s.u16_at(p.at(lod_info_off), 4)? as usize, num_bones, num_root_bones,
                        scale: s.f32_at(p, s.layout(8, 12))?, no_scale_part_bits,
                        bone_names, parent_list, quats, trans, base_mat, part_classification, bone_info,
                        coll_surfs, num_coll_surfs: num_coll_surfs as i32,
                        coll_lod: s.u8_at(p, s.layout(0xf2, 322))? as i8 as i16,
                        contents: s.u32_at(p, s.layout(0xfc, 340))?,
                        radius: Some(s.f32_at(p, s.layout(sz::XMODEL_RADIUS_OFF, 352))?),
                        bounds_mid: Some([s.f32_at(p, s.layout(0x108, 356))?, s.f32_at(p, s.layout(0x10c, 360))?, s.f32_at(p, s.layout(0x110, 364))?]),
                        bounds_half: Some([s.f32_at(p, s.layout(0x114, 368))?, s.f32_at(p, s.layout(0x118, 372))?, s.f32_at(p, s.layout(0x11c, 376))?]),
                    });
                },
                {
                    let _ = coll_surfs;
                    let (mut lod_surf_span, mut lod_dist) = ([(0, 0); 4], [0.0f32; 4]);
                    for (lod, span) in lod_surf_span.iter_mut().enumerate() {
                        let record = lod::XMODEL_LOD_INFO_OFF + lod * lod::XMODEL_LOD_INFO_STRIDE;
                        *span = (s.u16_at(p, record + 6)?, s.u16_at(p, record + 4)?);
                        lod_dist[lod] = s.f32_at(p, record)?;
                    }
                    s.record_xmodel(crate::zone::XModelGeometry {
                        name, material_handles: retained_ptr(s, 36)?, surfaces: retained_ptr(s, 32)?,
                        surface_count: num_surfs, lod_surf_span, lod_dist,
                        num_lods: s.i16_at(p, lod::XMODEL_NUM_LODS_OFF)?, num_bones, num_root_bones,
                        bone_names, parent_list, quats, trans, base_mat, part_classification, bone_info,
                        coll_surfs: retained_ptr(s, coll_surfs_off)?, num_coll_surfs,
                        coll_lod: s.i16_at(p, 218)?, contents: s.u32_at(p, 180)?,
                        radius: Some(s.f32_at(p, sz::XMODEL_RADIUS_OFF)?),
                        collision_maps: retained_ptr(s, sz::XMODEL_COLLMAPS_OFF)?, collision_map_count: num_collmaps,
                    });
                }
            );
            s.pop()
        }

        fn load_xsurface(s: &mut ZoneStream<'_>, p: Ptr) -> Result<()> {
            $crate::fastfile_walk_stage!($family, s, "xsurface");
            let (vert_count, tri_count, vert_list_count, vi_off, vert_list_off) = $crate::fastfile_family!(
                $family,
                { (s.u16_at(p, 2)? as usize, s.u16_at(p, 4)? as usize, s.u32_at(p, s.layout(32, 48))? as usize, s.layout(16, 24), s.layout(36, 56)) },
                { (s.u16_at(p, 2)? as usize, s.u16_at(p, 4)? as usize, s.u32_at(p, s.layout(sz::XSURFACE_VERT_LIST_COUNT_OFF, 48))? as usize, s.layout(sz::XSURFACE_VERT_INFO_OFF, 24), s.layout(sz::XSURFACE_VERT_LIST_OFF, 56)) },
                { (s.u16_at(p, 4)? as usize, s.u16_at(p, 6)? as usize, s.u8_at(p, 1)? as usize, 16, 40) }
            );
            let vi = p.at(vi_off);
            let (v0, v1, v2, v3) = (
                s.i16_at(vi, 0)?.max(0) as usize, s.i16_at(vi, 2)?.max(0) as usize,
                s.i16_at(vi, 4)?.max(0) as usize, s.i16_at(vi, 6)?.max(0) as usize,
            );
            s.plain_array(vi, 8, 2, 2, v0 + 3 * v1 + 5 * v2 + 7 * v3)?;
            $crate::fastfile_iw_t5!(
                $family,
                {
                    let verts_off = $crate::fastfile_iw4_other!($family, { s.layout(28, 40) }, { s.layout(sz::XSURFACE_VERTS0_OFF, 40) });
                    s.push(XFILE_BLOCK_VERTEX)?;
                    s.plain_array(p, verts_off, 16, sz::GFX_PACKED_VERTEX, vert_count)?;
                    s.pop()?;
                },
                {
                    s.plain_array(vi, 12, 4, 4, 12 * (v0 + v1 + v2 + v3))?;
                    s.plain_array(p, 32, 16, sz::GFX_PACKED_VERTEX, vert_count)?;
                }
            );

            if s.begin_body(p.at(vert_list_off))? {
                let vert_list = $crate::fastfile_layout!($family, s, sz::XRIGID_VERT_LIST, 16);
                let arr = s.alloc_load(4, vert_list * vert_list_count)?;
                s.fixup_slot(p.at(vert_list_off), arr)?;
                for i in 0..vert_list_count {
                    let b = arr.at(i * vert_list);
                    if s.begin_body(b.at(8))? {
                        let tree = load_collision_tree(s)?;
                        $crate::fastfile_iw5_other!($family, { let _ = tree; }, { s.fixup_slot(b.at(8), tree)?; });
                    }
                }
            }

            $crate::fastfile_iw_t5!(
                $family,
                {
                    let tri_off = $crate::fastfile_iw4_other!($family, { s.layout(12, 16) }, { sz::XSURFACE_TRI_INDICES_OFF });
                    s.push(XFILE_BLOCK_INDEX)?;
                    s.plain_array(p, tri_off, 16, sz::XSURFACE_TRI16, tri_count)?;
                    s.pop()?;
                },
                { s.plain_array(p, 12, 16, 2, 3 * tri_count)?; }
            );
            Ok(())
        }

        fn load_collision_tree(s: &mut ZoneStream<'_>) -> Result<Ptr> {
            let p = s.alloc_load(4, $crate::fastfile_layout!($family, s, sz::XSURFACE_COLLISION_TREE, 56))?;
            let node_count = s.u32_at(p, 24)? as usize;
            let leaf_count = s.u32_at(p, $crate::fastfile_layout!($family, s, 32, 40))? as usize;
            $crate::fastfile_iw_t5!(
                $family,
                {
                    s.plain_array(p, s.layout(28, 32), 16, sz::XSURFACE_COLLISION_NODE, node_count)?;
                    s.plain_array(p, s.layout(36, 48), 2, sz::XSURFACE_COLLISION_LEAF, leaf_count)?;
                },
                {
                    if always_alloc(s, p.at(28))? {
                        let arr = s.alloc_load(16, sz::XSURFACE_COLLISION_NODE * node_count)?;
                        s.fixup_slot(p.at(28), arr)?;
                    }
                    if always_alloc(s, p.at(36))? {
                        let arr = s.alloc_load(2, sz::XSURFACE_COLLISION_LEAF * leaf_count)?;
                        s.fixup_slot(p.at(36), arr)?;
                    }
                }
            );
            Ok(p)
        }

        $crate::fastfile_iw_t5!(
            $family,
            {
                pub(super) fn load_phys_collmap(s: &mut ZoneStream<'_>, _links: &mut dyn AssetLinkSink) -> Result<()> {
                    $crate::fastfile_walk_stage!($family, s, "phys_collmap");
                    let p = s.alloc_load(4, s.layout(sz::PHYS_COLLMAP, 88))?;
                    let count = s.u32_at(p, s.layout(4, 8))? as usize;
                    s.push(XFILE_BLOCK_VIRTUAL)?;
                    let name = s.follow_string(p, 0)?;
                    let geom = s.layout(sz::PHYS_GEOM_INFO, 72);
                    let geoms = s.plain_array(p, s.layout(8, 16), 4, geom, count)?;
                    if let Some(arr) = geoms {
                        for i in 0..count {
                            let g = arr.at(i * geom);
                            if s.begin_body(g.at(0))? {
                                let wrapper = load_brush_wrapper(s)?;
                                $crate::fastfile_iw4_other!($family, { s.fixup_slot(g, wrapper)?; }, { let _ = wrapper; });
                            }
                        }
                    }
                    $crate::fastfile_iw4_other!(
                        $family,
                        {
                            let bounds_at = s.layout(48, 60);
                            let v = |at| -> Result<[f32; 3]> { Ok([s.f32_at(p, at)?, s.f32_at(p, at + 4)?, s.f32_at(p, at + 8)?]) };
                            s.record_phys_collmap(crate::PhysCollmapGeometry { name, geoms, count, bounds: (v(bounds_at)?, v(bounds_at + 12)?) });
                        },
                        { let _ = name; }
                    );
                    s.pop()
                }

                fn load_brush_wrapper(s: &mut ZoneStream<'_>) -> Result<Ptr> {
                    let p = s.alloc_load(4, s.layout(sz::BRUSH_WRAPPER, 88))?;
                    let numsides = s.u16_at(p, 24)? as usize;
                    let total_edge_count = s.i32_at(p, s.layout(60, 72))?.max(0) as usize;
                    let side = s.layout(sz::CBRUSH_SIDE, 16);
                    if let Some(sides) = s.plain_array(p, s.layout(28, 32), 4, side, numsides)? {
                        for i in 0..numsides {
                            let sp = sides.at(i * side);
                            if s.begin_body(sp.at(0))? {
                                let plane = s.alloc_load(4, sz::CPLANE)?;
                                $crate::fastfile_iw4_other!($family, { s.fixup_slot(sp, plane)?; }, { let _ = plane; });
                            }
                        }
                    }
                    s.plain_array(p, s.layout(32, 40), 1, 1, total_edge_count)?;
                    s.plain_array(p, s.layout(64, 80), 4, sz::CPLANE, numsides)?;
                    Ok(p)
                }
            },
            {}
        );
    };
}

fn load_lod_info(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    lp: Ptr,
) -> Result<(Option<Ptr>, Option<Ptr>)> {
    let num_surfs = s.u16_at(lp, 4)? as usize;
    s.push(crate::zone::XFILE_BLOCK_TEMP)?;
    let (load, insert_slot) = s.begin_body_with_insert(lp.at(8))?;
    let surfaces = if load {
        let body = s.next_ptr(4)?;
        let surfaces = load_xmodel_surfs(s, num_surfs)?;
        s.fixup_slot(lp.at(8), body)?;
        if let (Some(slot), Some(array)) = (insert_slot, surfaces) {
            links.remember_xmodel_surfaces(slot, array);
        }
        let name = match s.ptr_at(body, 0)? {
            ZonePtr::Offset(name) => Some(name),
            _ => None,
        };
        if let (Some(slot), Some(name)) = (insert_slot, name) {
            links.remember_xmodel_surface_name(slot, name);
        }
        (surfaces, name)
    } else {
        match s.ptr_at(lp, 8)? {
            ZonePtr::Offset(ms) => (links.xmodel_surfaces(ms), links.xmodel_surface_name(ms)),
            _ => (None, None),
        }
    };
    s.pop()?;
    Ok(surfaces)
}

fn load_xmodel_surfs(s: &mut ZoneStream<'_>, num_surfs: usize) -> Result<Option<Ptr>> {
    let p = s.alloc_load(4, s.layout(sz::XMODEL_SURFS, 48))?;
    s.push(XFILE_BLOCK_VIRTUAL)?;
    follow_name(s, p, 0)?;
    let surfaces = if s.begin_body(p.at(s.layout(4, 8)))? {
        let stride = s.layout(sz::XSURFACE, 88);
        let arr = s.alloc_load(4, stride * num_surfs)?;
        s.fixup_slot(p.at(s.layout(4, 8)), arr)?;
        for i in 0..num_surfs {
            load_xsurface(s, arr.at(i * stride))?;
        }
        Some(arr)
    } else {
        None
    };
    s.pop()?;
    Ok(surfaces)
}
