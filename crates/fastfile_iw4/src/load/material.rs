use asset_iw4::size::{self as sz, mtl_arg};

use super::{AssetLinkSink, asset_ptr_at, begin_temp_body, follow_name};
use crate::asset_type::AssetType;
use crate::zone::{
    GfxImageGeometry, MaterialGeometry, Ptr, Result, TechniqueArgumentGeometry,
    TechniquePassGeometry, TechniqueSetGeometry, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream,
};

pub(super) fn load_phys_collmap(
    s: &mut ZoneStream<'_>,
    _links: &mut dyn AssetLinkSink,
) -> Result<()> {
    let p = s.alloc_load(4, s.layout(sz::PHYS_COLLMAP, 88))?;
    let count = s.u32_at(p, s.layout(4, 8))? as usize;

    s.push(XFILE_BLOCK_VIRTUAL)?;
    let name = s.follow_string(p, 0)?;
    let geoms = s.plain_array(
        p,
        s.layout(8, 16),
        4,
        s.layout(sz::PHYS_GEOM_INFO, 72),
        count,
    )?;
    if let Some(arr) = geoms {
        for i in 0..count {
            let g = arr.at(i * s.layout(sz::PHYS_GEOM_INFO, 72));
            if s.begin_body(g.at(0))? {
                let wrapper = load_brush_wrapper(s)?;
                s.fixup_slot(g, wrapper)?;
            }
        }
    }

    let bounds_at = s.layout(48, 60);
    let vector = |at| -> Result<[f32; 3]> {
        Ok([s.f32_at(p, at)?, s.f32_at(p, at + 4)?, s.f32_at(p, at + 8)?])
    };
    let bounds = (vector(bounds_at)?, vector(bounds_at + 12)?);
    s.record_phys_collmap(crate::PhysCollmapGeometry {
        name,
        geoms,
        count,
        bounds,
    });
    s.pop()
}

fn load_brush_wrapper(s: &mut ZoneStream<'_>) -> Result<Ptr> {
    let p = s.alloc_load(4, s.layout(sz::BRUSH_WRAPPER, 88))?;
    let numsides = s.u16_at(p, 24)? as usize;
    let total_edge_count = s.i32_at(p, s.layout(60, 72))?.max(0) as usize;

    if let Some(sides) = s.plain_array(
        p,
        s.layout(28, 32),
        4,
        s.layout(sz::CBRUSH_SIDE, 16),
        numsides,
    )? {
        for i in 0..numsides {
            let sp = sides.at(i * s.layout(sz::CBRUSH_SIDE, 16));
            if s.begin_body(sp.at(0))? {
                let plane = s.alloc_load(4, sz::CPLANE)?;
                s.fixup_slot(sp, plane)?;
            }
        }
    }

    s.plain_array(p, s.layout(32, 40), 1, 1, total_edge_count)?;
    s.plain_array(p, s.layout(64, 80), 4, sz::CPLANE, numsides)?;
    Ok(p)
}

crate::impl_fastfile_material_loaders!(iw4);

/// Select compile-time wire-family differences without type-checking other families.
#[macro_export]
macro_rules! fastfile_family {
    (iw4, {$($iw4:tt)*}, {$($iw5:tt)*}, {$($t5:tt)*}) => {$($iw4)*};
    (iw5, {$($iw4:tt)*}, {$($iw5:tt)*}, {$($t5:tt)*}) => {$($iw5)*};
    (t5, {$($iw4:tt)*}, {$($iw5:tt)*}, {$($t5:tt)*}) => {$($t5)*};
}
// These selectors keep shared token sequences single-sourced while allowing
// field types and wire-specific operations to differ at compile time.
#[doc(hidden)]
#[macro_export]
macro_rules! fastfile_iw_t5 {
    (t5, {$($iw:tt)*}, {$($t5:tt)*}) => {$($t5)*};
    ($family:ident, {$($iw:tt)*}, {$($t5:tt)*}) => {$($iw)*};
}
#[doc(hidden)]
#[macro_export]
macro_rules! fastfile_iw4_other {
    (iw4, {$($iw4:tt)*}, {$($other:tt)*}) => {$($iw4)*};
    ($family:ident, {$($iw4:tt)*}, {$($other:tt)*}) => {$($other)*};
}
#[doc(hidden)]
#[macro_export]
macro_rules! fastfile_iw5_other {
    (iw5, {$($iw5:tt)*}, {$($other:tt)*}) => {$($iw5)*};
    ($family:ident, {$($iw5:tt)*}, {$($other:tt)*}) => {$($other)*};
}
#[doc(hidden)]
#[macro_export]
macro_rules! fastfile_walk_stage {
    (iw5, $s:ident, $stage:literal) => {
        $s.walk_stage = $stage;
    };
    ($family:ident, $s:ident, $stage:literal) => {};
}
#[macro_export]
macro_rules! fastfile_layout {
    (t5, $s:ident, $narrow:expr, $wide:expr) => {
        $narrow
    };
    ($family:ident, $s:ident, $narrow:expr, $wide:expr) => {
        $s.layout($narrow, $wide)
    };
}
/// Shared material graph traversal, instantiated with each family's wire types.
#[macro_export]
macro_rules! impl_fastfile_material_loaders {
    ($family:ident) => {
        pub(super) fn load_technique_set(
            s: &mut ZoneStream<'_>,
            links: &mut dyn AssetLinkSink,
        ) -> Result<()> {
            $crate::fastfile_walk_stage!($family, s, "technique_set");
            let p = s.alloc_load(
                4,
                $crate::fastfile_family!(
                    $family,
                    { s.layout(sz::TECHNIQUE_SET, 408) },
                    { s.layout(sz::TECHNIQUE_SET, 456) },
                    { sz::TECHNIQUE_SET }
                ),
            )?;
            s.push(XFILE_BLOCK_VIRTUAL)?;
            follow_name(s, p, 0)?;
            let name = match s.ptr_at(p, 0)? {
                ZonePtr::Offset(name) => Some(s.resolve_alias(name)),
                _ => None,
            };

            let geometry = $crate::fastfile_iw5_other!(
                $family,
                {
                    TechniqueSetGeometry {
                        header: Some(p),
                        name,
                        ..Default::default()
                    }
                },
                {
                    TechniqueSetGeometry {
                        name,
                        ..Default::default()
                    }
                }
            );
            s.record_technique_set(geometry);
            s.begin_technique_graph();

            let mut occupancy = $crate::fastfile_iw_t5!($family, { 0u64 }, {
                [0u64; sz::TECHNIQUE_OCCUPANCY_WORDS]
            });
            let mut occupancy_scanned = occupancy;
            let mut uses_model_lighting_const = false;
            let mut technique0 = None;
            let mut technique_body_by_slot = [None; sz::TECHNIQUE_SLOT_COUNT];
            let (slot_offset, slot_stride) = $crate::fastfile_family!(
                $family,
                { (s.layout(12, 24), s.pointer_bytes()) },
                { (s.layout(sz::TECHNIQUE_SLOTS_OFF, 24), s.pointer_bytes()) },
                { (sz::TECHNIQUE_SET_TECHNIQUES_OFF, 4) }
            );
            for (i, body_identity) in technique_body_by_slot.iter_mut().enumerate() {
                match s.ptr_at(p, slot_offset + i * slot_stride)? {
                    ZonePtr::Null => continue,
                    ZonePtr::Offset(q) => {
                        let body = s.resolve_alias(q);
                        *body_identity = Some(body);
                        if i == 0 {
                            technique0 = Some(body);
                        }
                    }
                    ZonePtr::Following | ZonePtr::Insert => {}
                }
                $crate::fastfile_iw_t5!(
                    $family,
                    {
                        occupancy |= 1 << i;
                    },
                    {
                        sz::occupancy_set(&mut occupancy, i);
                    }
                );
            }

            let mut max_pass_count = 0u16;
            let mut pass_count_by_slot = [0u8; sz::TECHNIQUE_SLOT_COUNT];
            let mut technique_flags_by_slot = [0u16; sz::TECHNIQUE_SLOT_COUNT];
            for i in 0..sz::TECHNIQUE_SLOT_COUNT {
                $crate::fastfile_walk_stage!($family, s, "technique_set.techniques");
                if s.begin_body(p.at(slot_offset + i * slot_stride))? {
                    let (head, pass_count) = load_technique(
                        s,
                        links,
                        &mut uses_model_lighting_const,
                        i.min(u8::MAX as usize) as u8,
                    )?;
                    technique_body_by_slot[i] = Some(head);
                    $crate::fastfile_iw_t5!(
                        $family,
                        {
                            occupancy_scanned |= 1 << i;
                        },
                        {
                            sz::occupancy_set(&mut occupancy_scanned, i);
                        }
                    );
                    max_pass_count = max_pass_count.max(pass_count);
                    pass_count_by_slot[i] = pass_count.min(u8::MAX as u16) as u8;
                    technique_flags_by_slot[i] =
                        s.u16_at(head, $crate::fastfile_layout!($family, s, 4, 8))?;
                    if i == 0 {
                        technique0 = Some(head);
                    }
                }
            }

            let technique0_flags = match technique0 {
                Some(head) => s.u8_at(head, $crate::fastfile_layout!($family, s, 4, 8))?,
                None => 0,
            };
            let world_vert_format = s.u8_at(
                p,
                $crate::fastfile_layout!($family, s, sz::TECHNIQUE_SET_WORLD_VERT_FORMAT_OFF, 8),
            )?;
            let mut geometry = TechniqueSetGeometry {
                name,
                technique_body_by_slot,
                technique0_flags,
                world_vert_format,
                max_pass_count,
                pass_count_by_slot,
                technique_flags_by_slot,
                ..Default::default()
            };
            $crate::fastfile_iw5_other!(
                $family,
                {
                    geometry.header = Some(p);
                    geometry.occupancy = occupancy;
                    geometry.occupancy_scanned = occupancy_scanned;
                },
                {
                    geometry.technique_slots = occupancy;
                    geometry.technique_slots_scanned = occupancy_scanned;
                }
            );
            $crate::fastfile_iw4_other!(
                $family,
                {
                    geometry.uses_model_lighting_const = uses_model_lighting_const;
                },
                {}
            );
            s.record_technique_set(geometry);
            s.pop()
        }

        fn load_technique(
            s: &mut ZoneStream<'_>,
            links: &mut dyn AssetLinkSink,
            _uses_model_lighting_const: &mut bool,
            tech_slot: u8,
        ) -> Result<(Ptr, u16)> {
            $crate::fastfile_walk_stage!($family, s, "technique");
            let (head, flags, pass_count, pass_size, passes) = $crate::fastfile_iw_t5!(
                $family,
                {
                    {
                        let head = s.alloc_load(4, s.layout(8, 16))?;
                        let flags = s.u16_at(head, s.layout(4, 8))?;
                        let pass_count = s.u16_at(head, s.layout(6, 10))?;
                        let pass_size = s.layout(sz::MATERIAL_PASS, 40);
                        let passes = s.alloc_load(1, pass_size * pass_count as usize)?;
                        (head, flags, pass_count, pass_size, passes)
                    }
                },
                {
                    {
                        s.align_pos(4)?;
                        let peek = s.peek(8);
                        if peek.len() < 8 {
                            return Err(crate::zone::ZoneError::Truncated {
                                at: s.cursor(),
                                needed: 8,
                                len: s.len(),
                            });
                        }
                        let pass_count_peek = u16::from_le_bytes([peek[6], peek[7]]) as usize;
                        let total = 8 + sz::MATERIAL_PASS * pass_count_peek;
                        let head = s.alloc_load(1, total)?;
                        let flags = s.u16_at(head, sz::TECHNIQUE_FLAGS_OFF)?;
                        let pass_count = s.u16_at(head, sz::TECHNIQUE_PASS_COUNT_OFF)?;
                        let passes = head.at(8);
                        (head, flags, pass_count, sz::MATERIAL_PASS, passes)
                    }
                }
            );
            for i in 0..pass_count as usize {
                let row = load_material_pass(
                    s,
                    links,
                    passes.at(i * pass_size),
                    _uses_model_lighting_const,
                    tech_slot,
                    i.min(u8::MAX as usize) as u8,
                    flags,
                )?;
                s.push_technique_row(row);
            }
            follow_name(s, head, 0)?;
            Ok((head, pass_count))
        }

        fn load_material_pass(
            s: &mut ZoneStream<'_>,
            links: &mut dyn AssetLinkSink,
            p: Ptr,
            _uses_model_lighting_const: &mut bool,
            tech_slot: u8,
            pass_index: u8,
            technique_flags: u16,
        ) -> Result<TechniquePassGeometry> {
            let per_prim = s.u8_at(p, $crate::fastfile_layout!($family, s, 12, 24))?;
            let per_obj = s.u8_at(p, $crate::fastfile_layout!($family, s, 13, 25))?;
            let stable = s.u8_at(p, $crate::fastfile_layout!($family, s, 14, 26))?;
            let custom_sampler_flags = s.u8_at(p, $crate::fastfile_layout!($family, s, 15, 27))?;
            let arg_count = usize::from(per_prim) + usize::from(per_obj) + usize::from(stable);
            let argument_start = s.technique_argument_count();
            let mut captured = 0u16;
            let mut arguments_truncated = false;

            $crate::fastfile_iw_t5!(
                $family,
                {
                    $crate::fastfile_walk_stage!($family, s, "pass.vertex_decl");
                    asset_ptr_at(s, links, AssetType::VertexDecl, p.at(0))?;
                    $crate::fastfile_walk_stage!($family, s, "pass.vertex_shader");
                    asset_ptr_at(s, links, AssetType::VertexShader, p.at(s.layout(4, 8)))?;
                    $crate::fastfile_walk_stage!($family, s, "pass.pixel_shader");
                    asset_ptr_at(s, links, AssetType::PixelShader, p.at(s.layout(8, 16)))?;
                    $crate::fastfile_walk_stage!($family, s, "pass.args");
                },
                {
                    load_nested_vertex_decl(s, links, p.at(0))?;
                    load_nested_shader(s, links, NestedShaderKind::Vertex, p.at(4))?;
                    load_nested_shader(s, links, NestedShaderKind::Pixel, p.at(8))?;
                }
            );
            if $crate::fastfile_iw_t5!(
                $family,
                { s.begin_body(p.at($crate::fastfile_layout!($family, s, 16, 32)))? },
                { always_alloc(s, p.at(16))? }
            ) {
                let arg_size =
                    $crate::fastfile_layout!($family, s, sz::MATERIAL_SHADER_ARGUMENT, 16);
                let arg_union = $crate::fastfile_layout!($family, s, 4, 8);
                let args = s.alloc_load(4, arg_size * arg_count)?;
                $crate::fastfile_iw_t5!($family, {}, {
                    s.fixup_slot(p.at(16), args)?;
                });
                for i in 0..arg_count {
                    let a = args.at(i * arg_size);
                    let ty = s.u16_at(a, 0)?;
                    let mut argument = TechniqueArgumentGeometry::default();

                    for (offset, byte) in argument.raw.iter_mut().enumerate() {
                        *byte = s.u8_at(
                            a,
                            if offset < 4 {
                                offset
                            } else {
                                arg_union + offset - 4
                            },
                        )?;
                    }
                    let is_literal = $crate::fastfile_iw_t5!(
                        $family,
                        {
                            ty == mtl_arg::LITERAL_VERTEX_CONST
                                || ty == mtl_arg::LITERAL_PIXEL_CONST
                        },
                        { ty == sz::LITERAL_VERTEX_CONST || ty == sz::LITERAL_PIXEL_CONST }
                    );
                    if is_literal {
                        let literal = $crate::fastfile_iw_t5!(
                            $family,
                            {
                                match s.ptr_at(a, arg_union)? {
                                    ZonePtr::Null => None,
                                    ZonePtr::Offset(body) => {
                                        s.begin_body(a.at(arg_union))?;
                                        Some(s.resolve_alias(body))
                                    }
                                    ZonePtr::Following | ZonePtr::Insert => {
                                        s.begin_body(a.at(arg_union))?;
                                        Some(s.alloc_load(4, 16)?)
                                    }
                                }
                            },
                            {
                                if s.begin_body(a.at(4))? {
                                    Some(s.alloc_load(4, 16)?)
                                } else {
                                    None
                                }
                            }
                        );
                        if let Some(literal) = literal {
                            for (index, word) in argument.literal_words.iter_mut().enumerate() {
                                *word = s.u32_at(literal, index * 4)?;
                            }
                            argument.literal_present = true;
                        }
                    } else {
                        $crate::fastfile_iw4_other!(
                            $family,
                            {
                                if s.u16_at(a, arg_union)?
                                    == asset_iw4::material::CODE_CONST_MODEL_LIGHTING
                                {
                                    *_uses_model_lighting_const = true;
                                }
                            },
                            {}
                        );
                    }
                    if s.push_technique_argument(argument) {
                        captured = captured.saturating_add(1);
                    } else {
                        arguments_truncated = true;
                    }
                }
            } else if arg_count != 0 {
                s.note_technique_arguments_truncated(arg_count.min(u16::MAX as usize) as u16);
                arguments_truncated = true;
            }

            Ok(TechniquePassGeometry {
                tech_slot,
                pass_index,
                technique_flags,
                vertex_decl_slot: p.at(0),
                vertex_shader_slot: p.at($crate::fastfile_layout!($family, s, 4, 8)),
                pixel_shader_slot: p.at($crate::fastfile_layout!($family, s, 8, 16)),
                per_prim_arg_count: per_prim,
                per_obj_arg_count: per_obj,
                stable_arg_count: stable,
                custom_sampler_flags,
                argument_start,
                argument_count: captured,
                arguments_truncated,
            })
        }

        pub(super) fn load_shader(s: &mut ZoneStream<'_>) -> Result<()> {
            $crate::fastfile_walk_stage!($family, s, "shader");
            let p = s.alloc_load(
                4,
                $crate::fastfile_layout!(
                    $family,
                    s,
                    $crate::fastfile_iw_t5!($family, { sz::PIXEL_SHADER }, { sz::VERTEX_SHADER }),
                    32
                ),
            )?;
            $crate::fastfile_iw_t5!(
                $family,
                {
                    s.push(XFILE_BLOCK_VIRTUAL)?;
                },
                {}
            );
            follow_name(s, p, 0)?;
            let load_def = p.at($crate::fastfile_layout!($family, s, 8, 16));
            let program_words =
                s.u16_at(load_def, $crate::fastfile_layout!($family, s, 4, 8))? as usize;
            $crate::fastfile_walk_stage!($family, s, "shader.program");
            let program = s.plain_array(load_def, 0, 4, 4, program_words)?;
            let name = match s.ptr_at(p, 0)? {
                ZonePtr::Offset(name) => Some(s.resolve_alias(name)),
                _ => None,
            };
            s.record_shader($crate::fastfile_iw_t5!(
                $family,
                {
                    crate::zone::ShaderGeometry {
                        name,
                        program,
                        program_words,
                    }
                },
                {
                    crate::zone::ShaderGeometry {
                        header: Some(p),
                        name,
                        program,
                        program_words,
                    }
                }
            ));
            $crate::fastfile_iw_t5!($family, { s.pop() }, { Ok(()) })
        }

        pub(super) fn load_vertex_decl(s: &mut ZoneStream<'_>) -> Result<()> {
            $crate::fastfile_walk_stage!($family, s, "vertex_decl");
            let p = s.alloc_load(
                4,
                $crate::fastfile_layout!($family, s, sz::VERTEX_DECL, 176),
            )?;
            $crate::fastfile_iw_t5!(
                $family,
                {
                    s.push(XFILE_BLOCK_VIRTUAL)?;
                },
                {}
            );
            let stream_count = s.u8_at(
                p,
                $crate::fastfile_layout!(
                    $family,
                    s,
                    $crate::fastfile_iw4_other!(
                        $family,
                        { asset_iw4::vertex_decl::OFFSET_STREAM_COUNT },
                        { sz::VERTEX_DECL_STREAM_COUNT_OFF }
                    ),
                    8
                ),
            )?;
            let has_optional_source = s.u8_at(
                p,
                $crate::fastfile_layout!(
                    $family,
                    s,
                    $crate::fastfile_iw4_other!(
                        $family,
                        { asset_iw4::vertex_decl::OFFSET_HAS_OPTIONAL_SOURCE },
                        { sz::VERTEX_DECL_HAS_OPTIONAL_SOURCE_OFF }
                    ),
                    9
                ),
            )?;
            let mut routing = [[0u8; 2];
                $crate::fastfile_iw4_other!($family, { asset_iw4::vertex_decl::ROUTING_COUNT }, {
                    sz::VERTEX_DECL_ROUTING_COUNT
                })];
            for (index, pair) in routing.iter_mut().enumerate() {
                let offset = $crate::fastfile_layout!(
                    $family,
                    s,
                    $crate::fastfile_iw4_other!(
                        $family,
                        { asset_iw4::vertex_decl::OFFSET_ROUTING_DATA },
                        { sz::VERTEX_DECL_ROUTING_OFF }
                    ),
                    16
                ) + index * 2;
                pair[0] = s.u8_at(p, offset)?;
                pair[1] = s.u8_at(p, offset + 1)?;
            }
            $crate::fastfile_iw_t5!(
                $family,
                {
                    {
                        follow_name(s, p, 0)?;
                        let name = match s.ptr_at(p, 0)? {
                            ZonePtr::Offset(name) => Some(s.resolve_alias(name)),
                            _ => None,
                        };
                        s.record_vertex_decl(crate::zone::VertexDeclGeometry {
                            name,
                            stream_count,
                            has_optional_source,
                            routing,
                        });
                        s.pop()
                    }
                },
                {
                    {
                        s.record_vertex_decl(crate::zone::VertexDeclGeometry {
                            header: Some(p),
                            stream_count,
                            has_optional_source,
                            routing,
                        });
                        Ok(())
                    }
                }
            )
        }

        pub(super) fn load_material(
            s: &mut ZoneStream<'_>,
            links: &mut dyn AssetLinkSink,
        ) -> Result<()> {
            $crate::fastfile_walk_stage!($family, s, "material");

            let p = s.alloc_load(
                4,
                $crate::fastfile_family!(
                    $family,
                    { s.layout(sz::MATERIAL, 120) },
                    { s.layout(sz::MATERIAL, 128) },
                    { sz::MATERIAL }
                ),
            )?;
            let texture_count_off = $crate::fastfile_family!(
                $family,
                { s.layout(72, 80) },
                { s.layout(sz::MATERIAL_TEXTURE_COUNT_OFF, 86) },
                { sz::MATERIAL_TEXTURE_COUNT_OFF }
            );
            let texture_count = s.u8_at(p, texture_count_off)? as usize;
            let constant_count = s.u8_at(p, texture_count_off + 1)? as usize;
            let state_bits_count = s.u8_at(p, texture_count_off + 2)? as usize;

            s.push(XFILE_BLOCK_VIRTUAL)?;
            follow_name(s, p, 0)?;
            $crate::fastfile_walk_stage!($family, s, "material.technique_set");
            asset_ptr_at(
                s,
                links,
                AssetType::TechniqueSet,
                p.at($crate::fastfile_family!(
                    $family,
                    { s.layout(80, 88) },
                    { s.layout(sz::MATERIAL_TECHNIQUE_SET_OFF, 96) },
                    { sz::MATERIAL_TECHNIQUE_SET_OFF }
                )),
            )?;

            let mut textures = None;
            $crate::fastfile_walk_stage!($family, s, "material.textures");
            if s.begin_body(p.at($crate::fastfile_family!(
                $family,
                { s.layout(84, 96) },
                { s.layout(sz::MATERIAL_TEXTURE_TABLE_OFF, 104) },
                { sz::MATERIAL_TEXTURE_TABLE_OFF }
            )))? {
                let texture_def =
                    $crate::fastfile_layout!($family, s, sz::MATERIAL_TEXTURE_DEF, 16);
                let arr = s.alloc_load(4, texture_def * texture_count)?;
                $crate::fastfile_iw_t5!($family, {}, {
                    s.fixup_slot(p.at(sz::MATERIAL_TEXTURE_TABLE_OFF), arr)?;
                });
                textures = Some(arr);
                let semantic_off = $crate::fastfile_iw4_other!($family, { 7 }, {
                    sz::MATERIAL_TEXTURE_DEF_SEMANTIC_OFF
                });
                let image_off =
                    $crate::fastfile_iw4_other!($family, { 8 }, { sz::MATERIAL_TEXTURE_DEF_U_OFF });
                let water_semantic =
                    $crate::fastfile_iw4_other!($family, { 11 }, { sz::SEMANTIC_WATER });
                for i in 0..texture_count {
                    let b = arr.at(i * texture_def);
                    if s.u8_at(b, semantic_off)? == water_semantic {
                        load_water(s, links, b.at(image_off))?;
                    } else {
                        asset_ptr_at(s, links, AssetType::Image, b.at(image_off))?;
                    }
                }
            }

            $crate::fastfile_walk_stage!($family, s, "material.constants");
            let constants = $crate::fastfile_iw_t5!(
                $family,
                {
                    s.plain_array(
                        p,
                        $crate::fastfile_family!(
                            $family,
                            { s.layout(88, 104) },
                            { s.layout(sz::MATERIAL_CONSTANT_TABLE_OFF, 112) },
                            { sz::MATERIAL_CONSTANT_TABLE_OFF }
                        ),
                        16,
                        sz::MATERIAL_CONSTANT_DEF,
                        constant_count,
                    )?
                },
                {
                    s.with_align_site(AlignWasteSite::MatConstants, |s| {
                        s.plain_array(
                            p,
                            sz::MATERIAL_CONSTANT_TABLE_OFF,
                            16,
                            sz::MATERIAL_CONSTANT_DEF,
                            constant_count,
                        )
                    })?
                }
            );
            $crate::fastfile_walk_stage!($family, s, "material.state_bits");
            let state_bits = s.plain_array(
                p,
                $crate::fastfile_family!(
                    $family,
                    { s.layout(92, 112) },
                    { s.layout(sz::MATERIAL_STATE_BITS_OFF, 120) },
                    { sz::MATERIAL_STATE_BITS_OFF }
                ),
                4,
                sz::GFX_STATE_BITS,
                state_bits_count,
            )?;

            $crate::fastfile_iw_t5!($family, {}, {
                let name = match s.ptr_at(p, 0)? {
                    ZonePtr::Offset(name) => Some(s.resolve_alias(name)),
                    _ => None,
                };
            });
            let mut state_bits_entry = [0u8; sz::TECHNIQUE_SLOT_COUNT];
            let state_bits_entry_off = $crate::fastfile_family!(
                $family,
                { s.layout(asset_iw4::material::MATERIAL_STATE_BITS_ENTRY, 32) },
                { s.layout(sz::MATERIAL_STATE_BITS_ENTRY_OFF, 32) },
                { sz::MATERIAL_STATE_BITS_ENTRY_OFF }
            );
            for (index, entry) in state_bits_entry.iter_mut().enumerate() {
                *entry = s.u8_at(p, state_bits_entry_off + index)?;
            }

            $crate::fastfile_iw_t5!(
                $family,
                {
                    let name = match s.ptr_at(p, 0)? {
                        ZonePtr::Offset(name) => Some(s.resolve_alias(name)),
                        _ => None,
                    };
                },
                {}
            );
            let mut geometry = MaterialGeometry {
                name,
                state_bits,
                state_bits_count,
                state_bits_entry: Some(state_bits_entry),
                textures,
                texture_count,
                constants,
                constant_count,
                ..Default::default()
            };
            let draw_surf_off = $crate::fastfile_iw_t5!($family, { s.layout(8, 16) }, { 16 });
            geometry.draw_surf = u64::from(s.u32_at(p, draw_surf_off)?)
                | (u64::from(s.u32_at(p, draw_surf_off + 4)?) << 32);
            $crate::fastfile_family!(
                $family,
                {
                    geometry.header = Some(p);
                    geometry.sort_key = s.u8_at(p, s.layout(5, 9))?;
                    geometry.info_game_flags = s.u8_at(p, s.layout(4, 8))?;
                    geometry.texture_atlas =
                        [s.u8_at(p, s.layout(6, 10))?, s.u8_at(p, s.layout(7, 11))?];
                    geometry.surface_type_bits = Some(s.u32_at(
                        p,
                        s.layout(asset_iw4::material::MATERIAL_SURFACE_TYPE_BITS, 24),
                    )?);
                    geometry.state_flags =
                        s.u8_at(p, s.layout(asset_iw4::material::MATERIAL_STATE_FLAGS, 83))?;
                    geometry.camera_region =
                        s.u8_at(p, s.layout(asset_iw4::material::MATERIAL_CAMERA_REGION, 84))?;
                    geometry.technique_set = Some(p.at(s.layout(80, 88)));
                    geometry.texture_stride = s.layout(sz::MATERIAL_TEXTURE_DEF, 16);
                },
                {
                    geometry.header = Some(p);
                    geometry.sort_key = s.u8_at(p, s.layout(5, 9))?;
                },
                {
                    geometry.surface_type_bits = s.u32_at(p, 0x18)?;
                    geometry.layered_surface_types = s.u32_at(p, 0x1c)?;
                    geometry.sort_key = s.u8_at(p, 9)?;
                    geometry.texture_atlas = [s.u8_at(p, 10)?, s.u8_at(p, 11)?];
                    geometry.info_game_flags = s.u8_at(p, sz::MATERIAL_INFO_GAME_FLAGS_OFF)?;
                    geometry.state_flags = s.u8_at(p, sz::MATERIAL_STATE_FLAGS_OFF)?;
                    geometry.camera_region = s.u8_at(p, sz::MATERIAL_CAMERA_REGION_OFF)?;
                }
            );
            s.record_material(geometry);
            s.pop()
        }

        fn load_water(
            s: &mut ZoneStream<'_>,
            links: &mut dyn AssetLinkSink,
            slot: Ptr,
        ) -> Result<()> {
            $crate::fastfile_walk_stage!($family, s, "water");
            if !s.begin_body(slot)? {
                return Ok(());
            }
            let water = s.alloc_load(4, $crate::fastfile_layout!($family, s, sz::WATER, 96))?;
            let width = s
                .i32_at(water, $crate::fastfile_layout!($family, s, 12, 32))?
                .max(0) as usize;
            let height = s
                .i32_at(water, $crate::fastfile_layout!($family, s, 16, 36))?
                .max(0) as usize;
            let count = width.saturating_mul(height);
            if $crate::fastfile_family!(
                $family,
                { s.wire_format() == crate::Iw4WireFormat::X64 },
                { s.wire_format() == crate::wire::Iw5WireFormat::X64 },
                { false }
            ) {
                s.plain_array(water, 8, 4, 4, count)?;
                s.plain_array(water, 16, 4, 4, count)?;
                s.plain_array(water, 24, 4, 4, count)?;
            } else {
                s.plain_array(water, 4, 4, 8, count)?;
                s.plain_array(water, 8, 4, 4, count)?;
            }
            asset_ptr_at(
                s,
                links,
                AssetType::Image,
                water.at($crate::fastfile_layout!($family, s, 64, 88)),
            )
        }

        pub(super) fn load_image(s: &mut ZoneStream<'_>) -> Result<()> {
            $crate::fastfile_walk_stage!($family, s, "image");
            let p = s.alloc_load(4, $crate::fastfile_layout!($family, s, sz::GFX_IMAGE, 40))?;
            let map_type = s.u8_at(p, $crate::fastfile_layout!($family, s, 4, 8))?;
            let semantic = s.u8_at(p, $crate::fastfile_layout!($family, s, 5, 9))?;
            let category = s.u8_at(p, $crate::fastfile_layout!($family, s, 6, 10))?;
            // In IW5 only bit 0 means sRGB; other flags include 0x2 and 0x10.
            let use_srgb_reads = s.u8_at(p, $crate::fastfile_layout!($family, s, 7, 11))?
                & $crate::fastfile_iw5_other!($family, { 1 }, { 255 })
                != 0;
            let width = s.u16_at(p, $crate::fastfile_layout!($family, s, 20, 24))?;
            let height = s.u16_at(p, $crate::fastfile_layout!($family, s, 22, 26))?;
            let depth = s.u16_at(p, $crate::fastfile_layout!($family, s, 24, 28))?;

            s.push(XFILE_BLOCK_VIRTUAL)?;

            let name_off = $crate::fastfile_family!(
                $family,
                { s.layout(28, 32) },
                { s.layout(sz::GFX_IMAGE_NAME_OFF, 32) },
                { sz::GFX_IMAGE_NAME_OFF }
            );
            follow_name(s, p, name_off)?;
            let name = match s.ptr_at(p, name_off)? {
                ZonePtr::Offset(name) => Some(s.resolve_alias(name)),
                _ => None,
            };

            let mut level_count = 0;
            let mut format = 0;
            let mut source_offset = 0;
            let mut source_len = 0;
            $crate::fastfile_walk_stage!($family, s, "image.load_def");
            if begin_temp_body(s, p)? {
                let d = s.alloc_load(
                    4,
                    $crate::fastfile_iw_t5!($family, { sz::GFX_IMAGE_LOAD_DEF }, {
                        sz::GFX_IMAGE_LOAD_DEF_HEAD
                    }),
                )?;
                level_count = s.u8_at(d, 0)?;
                let (format_off, source_len_off) =
                    $crate::fastfile_iw_t5!($family, { (8, 12) }, { (4, 8) });
                format = s.u32_at(d, format_off)?;
                source_len = s.u32_at(d, source_len_off)? as usize;
                source_offset = s.cursor();
                s.alloc_load(1, source_len)?;
            }
            s.pop()?;

            s.record_image(GfxImageGeometry {
                name,
                map_type,
                semantic,
                category,
                use_srgb_reads,
                width,
                height,
                depth,
                level_count,
                format,
                source_offset,
                source_len,
            });
            s.pop()
        }
    };
}
