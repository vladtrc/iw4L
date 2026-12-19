use asset_iw4::size::{self as sz, fx_elem};

use super::{AssetLinkSink, asset_ptr_at, follow_name};
use crate::asset_type::AssetType;
use crate::zone::{FxEffectDefGeometry, Ptr, Result, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream};

crate::impl_fastfile_fx_loaders!(iw4);

/// Shared `FxEffectDef` loader instantiated for IW4, IW5, and T5 wire layouts.
#[macro_export]
macro_rules! impl_fastfile_fx_loaders {
    ($family:ident) => {
        pub(super) fn load_fx(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
            let (hdr_size, loop_off, oneshot_off, emit_off, elems_off) = $crate::fastfile_family!(
                $family,
                { (s.layout(sz::FX_EFFECT_DEF, 40), s.layout(16, 20), s.layout(20, 24), s.layout(24, 28), s.layout(28, 32)) },
                { (s.layout(sz::FX_EFFECT_DEF, 64), s.layout(sz::FX_EFFECT_LOOPING_OFF, 20), s.layout(sz::FX_EFFECT_ONESHOT_OFF, 24), s.layout(sz::FX_EFFECT_EMISSION_OFF, 28), s.layout(sz::FX_EFFECT_ELEMS_OFF, 56)) },
                { (sz::FX_EFFECT_DEF, sz::FX_EFFECT_DEF_LOOPING_OFF, sz::FX_EFFECT_DEF_ONESHOT_OFF, sz::FX_EFFECT_DEF_EMISSION_OFF, sz::FX_EFFECT_DEF_ELEMS_OFF) }
            );
            let p = s.alloc_load(4, hdr_size)?;
            let looping = s.i32_at(p, loop_off)?.max(0) as usize;
            let one_shot = s.i32_at(p, oneshot_off)?.max(0) as usize;
            let emission = s.i32_at(p, emit_off)?.max(0) as usize;
            let count = looping + one_shot + emission;

            s.push(XFILE_BLOCK_VIRTUAL)?;
            follow_name(s, p, 0)?;

            let mut elem_defs = None;
            if s.begin_body(p.at(elems_off))? {
                let elem = $crate::fastfile_layout!($family, s, sz::FX_ELEM_DEF, 288);
                let arr = s.alloc_load(4, elem * count)?;
                elem_defs = Some(arr);
                for i in 0..count {
                    load_fx_elem_def(s, links, arr.at(i * elem))?;
                }
            }

            let name = match s.ptr_at(p, 0)? {
                ZonePtr::Offset(name) => Some(s.resolve_alias(name)),
                _ => None,
            };
            links.capture_fx(
                s,
                FxEffectDefGeometry {
                    header: p, name, looping_count: looping as i32, one_shot_count: one_shot as i32,
                    emission_count: emission as i32, elem_defs, elem_def_count: count,
                },
            )?;
            s.pop()
        }

        fn load_fx_elem_def(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink, p: Ptr) -> Result<()> {
            let (type_off, vel_off, vis_off, visuals_off, impact_off, death_off, emitted_off) = $crate::fastfile_family!(
                $family,
                { (176, s.layout(180, 184), s.layout(184, 192), s.layout(188, 200), s.layout(216, 232), s.layout(220, 240), s.layout(224, 248)) },
                { (sz::FX_ELEM_TYPE_OFF, s.layout(sz::FX_ELEM_VEL_SAMPLES_OFF, 184), s.layout(sz::FX_ELEM_VIS_SAMPLES_OFF, 192), s.layout(sz::FX_ELEM_VISUALS_OFF, 200), s.layout(sz::FX_ELEM_EFFECT_ON_IMPACT_OFF, 232), s.layout(sz::FX_ELEM_EFFECT_ON_DEATH_OFF, 240), s.layout(sz::FX_ELEM_EFFECT_EMITTED_OFF, 248)) },
                { (sz::FX_ELEM_TYPE_OFF, sz::FX_ELEM_VEL_SAMPLES_OFF, sz::FX_ELEM_VIS_SAMPLES_OFF, sz::FX_ELEM_VISUALS_OFF, sz::FX_ELEM_EFFECT_ON_IMPACT_OFF, sz::FX_ELEM_EFFECT_ON_DEATH_OFF, sz::FX_ELEM_EFFECT_EMITTED_OFF) }
            );
            let elem_type = s.u8_at(p, type_off)?;
            let visual_count = s.u8_at(p, type_off + 1)? as usize;
            let vel_count = s.u8_at(p, type_off + 2)? as usize + 1;
            let vis_count = s.u8_at(p, type_off + 3)? as usize + 1;

            s.plain_array(p, vel_off, 4, sz::FX_ELEM_VEL_STATE_SAMPLE, vel_count)?;
            s.plain_array(p, vis_off, 4, sz::FX_ELEM_VIS_STATE_SAMPLE, vis_count)?;

            let vis = p.at(visuals_off);
            let is_decal = $crate::fastfile_iw_t5!($family, { elem_type == fx_elem::DECAL }, { elem_type == sz::FX_ELEM_DECAL });
            if is_decal {
                let mark = $crate::fastfile_layout!($family, s, sz::FX_ELEM_MARK_VISUALS, 16);
                let arr = $crate::fastfile_iw5_other!(
                    $family,
                    { if s.begin_body(vis)? { Some(s.alloc_load(4, mark * visual_count)?) } else { None } },
                    { s.follow_array(p, visuals_off, 4, mark, visual_count)? }
                );
                if let Some(arr) = arr {
                    let second_off = $crate::fastfile_layout!($family, s, 4, 8);
                    for i in 0..visual_count {
                        let m = arr.at(i * mark);
                        asset_ptr_at(s, links, AssetType::Material, m.at(0))?;
                        asset_ptr_at(s, links, AssetType::Material, m.at(second_off))?;
                    }
                }
            } else if visual_count > 1 {
                let visual = $crate::fastfile_layout!($family, s, sz::FX_ELEM_VISUALS, 8);
                let arr = $crate::fastfile_iw5_other!(
                    $family,
                    { if s.begin_body(vis)? { Some(s.alloc_load(4, visual * visual_count)?) } else { None } },
                    { s.follow_array(p, visuals_off, 4, visual, visual_count)? }
                );
                if let Some(arr) = arr {
                    for i in 0..visual_count {
                        load_fx_elem_visuals(s, links, arr.at(i * visual), elem_type)?;
                    }
                }
            } else {
                load_fx_elem_visuals(s, links, vis, elem_type)?;
            }

            follow_name(s, p, impact_off)?;
            follow_name(s, p, death_off)?;
            follow_name(s, p, emitted_off)?;

            $crate::fastfile_iw_t5!(
                $family,
                {
                    let (ext_off, vc_off, ic_off, v_off, i_off) = $crate::fastfile_iw4_other!(
                        $family,
                        { (s.layout(244, 272), 20, s.layout(28, 32), 24, s.layout(32, 40)) },
                        { (s.layout(sz::FX_ELEM_EXTENDED_OFF, 272), sz::FX_TRAIL_VERT_COUNT_OFF, s.layout(sz::FX_TRAIL_IND_COUNT_OFF, 32), sz::FX_TRAIL_VERTS_OFF, s.layout(sz::FX_TRAIL_INDS_OFF, 40)) }
                    );
                    let extended = p.at(ext_off);
                    if elem_type == fx_elem::TRAIL {
                        if s.begin_body(extended)? {
                            let t = s.alloc_load(4, s.layout(sz::FX_TRAIL_DEF, 48))?;
                            $crate::fastfile_iw4_other!($family, { s.fixup_slot(extended, t)?; }, {});
                            let vert_count = s.i32_at(t, vc_off)?.max(0) as usize;
                            let ind_count = s.i32_at(t, ic_off)?.max(0) as usize;
                            s.plain_array(t, v_off, 4, sz::FX_TRAIL_VERTEX, vert_count)?;
                            s.plain_array(t, i_off, 2, 2, ind_count)?;
                        }
                    } else if elem_type == fx_elem::SPARK_FOUNTAIN {
                        if s.begin_body(extended)? {
                            let b = s.alloc_load(4, sz::FX_SPARK_FOUNTAIN_DEF)?;
                            $crate::fastfile_iw4_other!($family, { s.fixup_slot(extended, b)?; }, { let _ = b; });
                        }
                    } else {
                        $crate::fastfile_iw5_other!(
                            $family,
                            {
                                if elem_type == fx_elem::SPOT_LIGHT {
                                    if s.begin_body(extended)? { s.alloc_load(4, sz::FX_SPOT_LIGHT_DEF)?; }
                                } else if s.begin_body(extended)? { s.alloc_load(1, 1)?; }
                            },
                            { if s.begin_body(extended)? { s.alloc_load(1, 1)?; } }
                        );
                    }
                },
                {
                    follow_name(s, p, sz::FX_ELEM_EFFECT_ATTACHED_OFF)?;
                    if s.begin_body(p.at(sz::FX_ELEM_TRAIL_DEF_OFF))? {
                        let t = s.alloc_load(4, sz::FX_TRAIL_DEF)?;
                        let vert_count = s.i32_at(t, 12)?.max(0) as usize;
                        let ind_count = s.i32_at(t, 20)?.max(0) as usize;
                        s.plain_array(t, 16, 4, sz::FX_TRAIL_VERTEX, vert_count)?;
                        s.plain_array(t, 24, 2, 2, ind_count)?;
                    }
                    follow_name(s, p, sz::FX_ELEM_SPAWN_SOUND_OFF)?;
                }
            );
            Ok(())
        }

        fn load_fx_elem_visuals(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink, p: Ptr, elem_type: u8) -> Result<()> {
            $crate::fastfile_iw_t5!(
                $family,
                {
                    if fx_elem::is_sprite(elem_type) {
                        asset_ptr_at(s, links, AssetType::Material, p)
                    } else if elem_type == fx_elem::MODEL {
                        asset_ptr_at(s, links, AssetType::XModel, p)
                    } else if elem_type == fx_elem::RUNNER || elem_type == fx_elem::SOUND {
                        follow_name(s, p, 0)
                    } else {
                        $crate::fastfile_iw5_other!(
                            $family,
                            { if elem_type == fx_elem::SPOT_LIGHT { asset_ptr_at(s, links, AssetType::LightDef, p) } else { Ok(()) } },
                            { Ok(()) }
                        )
                    }
                },
                {
                    match elem_type {
                        sz::FX_ELEM_MODEL => asset_ptr_at(s, links, AssetType::XModel, p),
                        sz::FX_ELEM_RUNNER | sz::FX_ELEM_SOUND => follow_name(s, p, 0),
                        sz::FX_ELEM_OMNI_LIGHT | sz::FX_ELEM_SPOT_LIGHT => Ok(()),
                        _ => asset_ptr_at(s, links, AssetType::Material, p),
                    }
                }
            )
        }
    };
}
