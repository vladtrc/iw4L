use asset_iw4::size as sz;

use super::{AssetLinkSink, follow_name};
use crate::zone::{Result, XAnimPartsGeometry, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream};

crate::impl_fastfile_xanim_loaders!(iw4);

/// Shared `XAnimParts` loader instantiated for IW4, IW5, and T5 wire layouts.
#[macro_export]
macro_rules! impl_fastfile_xanim_loaders {
    ($family:ident) => {
        pub(super) fn load_xanim_parts(
            s: &mut ZoneStream<'_>,
            links: &mut dyn AssetLinkSink,
        ) -> Result<()> {
            let p = s.alloc_load(4, $crate::fastfile_layout!($family, s, sz::XANIM_PARTS, 136))?;
            let counts = $crate::fastfile_layout!($family, s, 4, 8);
            let data_byte_count = s.u16_at(p, counts)? as usize;
            let data_short_count = s.u16_at(p, counts + 2)? as usize;
            let data_int_count = s.u16_at(p, counts + 4)? as usize;
            let random_data_byte_count = s.u16_at(p, counts + 6)? as usize;
            let random_data_int_count = s.u16_at(p, counts + 8)? as usize;
            let numframes = s.u16_at(p, counts + 10)?;
            let raw_flags = s.u8_at(p, counts + 12)?;
            let flags = $crate::fastfile_iw_t5!($family, { raw_flags }, { if raw_flags != 0 { 1 } else { 0 } });

            let (bone_base, notify_count_off, rds_off, idx_cnt_off, fps_off, freq_off) = $crate::fastfile_family!(
                $family,
                { (counts + 13, s.layout(27, 31), s.layout(32, 36), s.layout(36, 40), s.layout(40, 44), s.layout(44, 48)) },
                { (counts + 13, s.layout(sz::XANIM_NOTIFY_COUNT_OFF, 31), s.layout(32, 36), s.layout(36, 40), s.layout(40, 44), s.layout(44, 48)) },
                { (0x18, 0x22, 0x28, 0x2c, 0x30, 0x34) }
            );
            let mut bone_count = [0u8; 10];
            for (i, b) in bone_count.iter_mut().enumerate() {
                *b = s.u8_at(p, bone_base + i)?;
            }
            let notify_count = s.u8_at(p, notify_count_off)? as usize;
            let random_data_short_count = s.u32_at(p, rds_off)? as usize;
            let index_count = s.u32_at(p, idx_cnt_off)? as usize;
            let framerate = s.f32_at(p, fps_off)?;
            let frequency = s.f32_at(p, freq_off)?;

            s.push(XFILE_BLOCK_VIRTUAL)?;
            follow_name(s, p, 0)?;

            let (names_off, notify_off, delta_off, db_off, ds_off, di_off, rds_ptr, rdb_ptr, rdi_ptr, idx_off) = $crate::fastfile_family!(
                $family,
                { (s.layout(48, 56), s.layout(80, 120), s.layout(84, 128), s.layout(52, 64), s.layout(56, 72), s.layout(60, 80), s.layout(64, 88), s.layout(68, 96), s.layout(72, 104), s.layout(76, 112)) },
                { (s.layout(sz::XANIM_NAMES_OFF, 56), s.layout(sz::XANIM_NOTIFY_OFF, 120), s.layout(sz::XANIM_DELTA_PART_OFF, 128), s.layout(sz::XANIM_DATA_BYTE_OFF, 64), s.layout(sz::XANIM_DATA_SHORT_OFF, 72), s.layout(sz::XANIM_DATA_INT_OFF, 80), s.layout(sz::XANIM_RANDOM_DATA_SHORT_OFF, 88), s.layout(sz::XANIM_RANDOM_DATA_BYTE_OFF, 96), s.layout(sz::XANIM_RANDOM_DATA_INT_OFF, 104), s.layout(sz::XANIM_INDICES_OFF, 112)) },
                { (sz::XANIM_NAMES_OFF, sz::XANIM_NOTIFY_OFF, sz::XANIM_DELTA_PART_OFF, sz::XANIM_DATA_BYTE_OFF, sz::XANIM_DATA_SHORT_OFF, sz::XANIM_DATA_INT_OFF, sz::XANIM_RANDOM_DATA_SHORT_OFF, sz::XANIM_RANDOM_DATA_BYTE_OFF, sz::XANIM_RANDOM_DATA_INT_OFF, sz::XANIM_INDICES_OFF) }
            );

            let load_arr = |s: &mut ZoneStream<'_>, off: usize, align: usize, elem: usize, count: usize| -> Result<Option<crate::zone::Ptr>> {
                $crate::fastfile_iw4_other!($family, { s.plain_array(p, off, align, elem, count) }, { always_array(s, p.at(off), align, elem * count) })
            };

            let names = load_arr(s, names_off, 2, 2, bone_count[9] as usize)?;
            let notify = $crate::fastfile_iw4_other!(
                $family,
                { if s.begin_body(p.at(notify_off))? { Some(s.alloc_load(4, sz::XANIM_NOTIFY_INFO * notify_count)?) } else { None } },
                { always_array(s, p.at(notify_off), 4, sz::XANIM_NOTIFY_INFO * notify_count)? }
            );

            $crate::fastfile_iw4_other!(
                $family,
                {
                    let mut delta_trans = crate::XAnimDeltaTransGeometry::default();
                    let mut delta_quat2 = crate::XAnimDeltaQuatGeometry::default();
                    let mut delta_quat = crate::XAnimDeltaQuatGeometry::default();
                    if s.begin_body(p.at(delta_off))? {
                        (delta_trans, delta_quat2, delta_quat) = load_delta_part(s, numframes)?;
                    }
                },
                {
                    if let Some(delta) = always_array(s, p.at(delta_off), 4, $crate::fastfile_layout!($family, s, sz::XANIM_DELTA_PART, 24))? {
                        load_delta_part(s, delta, numframes as usize)?;
                    }
                }
            );

            let data_byte = load_arr(s, db_off, 1, 1, data_byte_count)?;
            let data_short = load_arr(s, ds_off, 2, 2, data_short_count)?;
            let data_int = load_arr(s, di_off, 4, 4, data_int_count)?;
            let random_data_short = load_arr(s, rds_ptr, 2, 2, random_data_short_count)?;
            let random_data_byte = load_arr(s, rdb_ptr, 1, 1, random_data_byte_count)?;
            let random_data_int = load_arr(s, rdi_ptr, 4, 4, random_data_int_count)?;

            let loaded_indices = if numframes < 256 {
                load_arr(s, idx_off, 1, 1, index_count)?
            } else {
                load_arr(s, idx_off, 2, 2, index_count)?
            };
            let indices = $crate::fastfile_iw5_other!(
                $family,
                { { let _ = loaded_indices; match s.ptr_at(p, idx_off)? { ZonePtr::Offset(arr) => Some(s.resolve_alias(arr)), _ => None } } },
                { loaded_indices }
            );
            let name = match s.ptr_at(p, 0)? {
                ZonePtr::Offset(name) => Some(s.resolve_alias(name)),
                _ => None,
            };

            let mut geometry = XAnimPartsGeometry {
                name, numframes, flags, bone_count, notify_count, framerate, frequency,
                names, notify, data_byte, data_byte_count, data_short, data_short_count,
                data_int, data_int_count, random_data_short, random_data_short_count,
                random_data_byte, random_data_byte_count, random_data_int, random_data_int_count,
                indices, index_count, indices_are_bytes: numframes < 256,
                ..Default::default()
            };
            $crate::fastfile_iw4_other!(
                $family,
                {
                    geometry.delta_trans = delta_trans;
                    geometry.delta_quat2 = delta_quat2;
                    geometry.delta_quat = delta_quat;
                },
                { let _ = &mut geometry; }
            );
            links.capture_xanim(s, geometry)?;
            s.pop()
        }

        $crate::fastfile_family!(
            $family,
            {
                fn load_delta_part(
                    s: &mut ZoneStream<'_>,
                    numframes: u16,
                ) -> Result<(crate::XAnimDeltaTransGeometry, crate::XAnimDeltaQuatGeometry, crate::XAnimDeltaQuatGeometry)> {
                    let p = s.alloc_load(4, s.layout(sz::XANIM_DELTA_PART, 24))?;
                    let trans = if s.begin_body(p.at(0))? { load_part_trans(s, numframes)? } else { Default::default() };
                    let quat2 = if s.begin_body(p.at(s.layout(4, 8)))? { load_delta_quat(s, numframes, 2)? } else { Default::default() };
                    let quat = if s.begin_body(p.at(s.layout(8, 16)))? { load_delta_quat(s, numframes, 4)? } else { Default::default() };
                    Ok((trans, quat2, quat))
                }

                fn load_part_trans(s: &mut ZoneStream<'_>, numframes: u16) -> Result<crate::XAnimDeltaTransGeometry> {
                    let head = s.alloc_load(4, s.layout(4, 8))?;
                    let (size, small, indices_are_bytes) = (s.u16_at(head, 0)?, s.u8_at(head, 2)?, numframes < 256);
                    if size == 0 {
                        return Ok(crate::XAnimDeltaTransGeometry { size, small, constant: Some(s.alloc_load(4, 12)?), indices_are_bytes, ..Default::default() });
                    }
                    let n = size as usize + 1;
                    let fr = s.alloc_load(4, s.layout(28, 32))?;
                    let indices = if indices_are_bytes { s.alloc_load(1, n)? } else { s.alloc_load(2, 2 * n)? };
                    let frames = if s.begin_body(fr.at(24))? {
                        Some(if small != 0 { s.alloc_load(1, 3 * n)? } else { s.alloc_load(4, 6 * n)? })
                    } else { None };
                    Ok(crate::XAnimDeltaTransGeometry { size, small, constant: None, mins_step: Some(fr), frames, indices: Some(indices), indices_are_bytes })
                }

                fn load_delta_quat(s: &mut ZoneStream<'_>, numframes: u16, components: usize) -> Result<crate::XAnimDeltaQuatGeometry> {
                    let head = s.alloc_load(4, s.layout(4, 8))?;
                    let (size, indices_are_bytes) = (s.u16_at(head, 0)?, numframes < 256);
                    if size == 0 {
                        return Ok(crate::XAnimDeltaQuatGeometry { size, constant: Some(s.alloc_load(2, 2 * components)?), indices_are_bytes, ..Default::default() });
                    }
                    let n = size as usize + 1;
                    let fr = s.alloc_load(4, s.layout(4, 8))?;
                    let indices = if indices_are_bytes { s.alloc_load(1, n)? } else { s.alloc_load(2, 2 * n)? };
                    let frames = if s.begin_body(fr.at(0))? { Some(s.alloc_load(4, 2 * components * n)?) } else { None };
                    Ok(crate::XAnimDeltaQuatGeometry { size, constant: None, frames, indices: Some(indices), indices_are_bytes })
                }
            },
            {
                fn load_delta_part(s: &mut ZoneStream<'_>, p: crate::zone::Ptr, numframes: usize) -> Result<()> {
                    load_part_trans(s, p.at(0), numframes)?;
                    load_delta_quat(s, p.at(s.layout(4, 8)), numframes, 4)?;
                    load_delta_quat(s, p.at(s.layout(8, 16)), numframes, 8)
                }

                fn load_part_trans(s: &mut ZoneStream<'_>, slot: crate::zone::Ptr, numframes: usize) -> Result<()> {
                    if !super::always_alloc(s, slot)? { return Ok(()); }
                    let head = s.alloc_load(4, s.layout(4, 8))?;
                    s.fixup_slot(slot, head)?;
                    let (size, small_trans) = (s.u16_at(head, 0)? as usize, s.u8_at(head, 2)?);
                    if size != 0 {
                        let frames = s.alloc_load(4, s.layout(28, 32))?;
                        if numframes >= 0x100 { s.alloc_load(2, 2 * (size + 1))?; } else { s.alloc_load(1, size + 1)?; }
                        load_dynamic_frames(s, frames.at(24), size, small_trans)?;
                    } else { s.alloc_load(4, 12)?; }
                    Ok(())
                }

                fn load_delta_quat(s: &mut ZoneStream<'_>, slot: crate::zone::Ptr, numframes: usize, bytes_per_quat: usize) -> Result<()> {
                    if !super::always_alloc(s, slot)? { return Ok(()); }
                    let head = s.alloc_load(4, s.layout(4, 8))?;
                    s.fixup_slot(slot, head)?;
                    let size = s.u16_at(head, 0)? as usize;
                    if size != 0 {
                        let data = s.alloc_load(4, s.layout(4, 8))?;
                        if numframes >= 0x100 { s.alloc_load(2, 2 * (size + 1))?; } else { s.alloc_load(1, size + 1)?; }
                        always_array(s, data.at(0), 4, bytes_per_quat * (size + 1))?;
                    } else { s.alloc_load(4, bytes_per_quat)?; }
                    Ok(())
                }
            },
            {
                fn load_delta_part(s: &mut ZoneStream<'_>, p: crate::zone::Ptr, numframes: usize) -> Result<()> {
                    load_part_trans(s, p.at(0), numframes)?;
                    load_delta_quat(s, p.at(4), numframes)
                }

                fn peek_delta_header(s: &mut ZoneStream<'_>) -> Result<(usize, u8)> {
                    s.align_pos(4)?;
                    let peek = s.peek(4);
                    if peek.len() < 4 {
                        return Err(crate::zone::ZoneError::Truncated { at: s.cursor(), needed: 4, len: s.len() });
                    }
                    Ok((u16::from_le_bytes([peek[0], peek[1]]) as usize, peek[2]))
                }

                fn load_part_trans(s: &mut ZoneStream<'_>, slot: crate::zone::Ptr, numframes: usize) -> Result<()> {
                    if !super::always_alloc(s, slot)? { return Ok(()); }
                    let (size, small_trans) = peek_delta_header(s)?;
                    let idx_bytes = if numframes >= 0x100 { 2 * (size + 1) } else { size + 1 };
                    let body = s.alloc_load(1, if size == 0 { 16 } else { 32 + idx_bytes })?;
                    s.fixup_slot(slot, body)?;
                    if size != 0 { load_dynamic_frames(s, body.at(28), size, small_trans)?; }
                    Ok(())
                }

                fn load_delta_quat(s: &mut ZoneStream<'_>, slot: crate::zone::Ptr, numframes: usize) -> Result<()> {
                    if !super::always_alloc(s, slot)? { return Ok(()); }
                    let (size, _) = peek_delta_header(s)?;
                    let idx_bytes = if numframes >= 0x100 { 2 * (size + 1) } else { size + 1 };
                    let body = s.alloc_load(1, if size == 0 { 8 } else { 8 + idx_bytes })?;
                    s.fixup_slot(slot, body)?;
                    if size != 0 { let _ = always_array(s, body.at(4), 4, 4 * (size + 1))?; }
                    Ok(())
                }
            }
        );

        $crate::fastfile_iw4_other!($family, {}, {
            fn load_dynamic_frames(s: &mut ZoneStream<'_>, slot: crate::zone::Ptr, size: usize, small_trans: u8) -> Result<()> {
                let count = if size != 0 { size + 1 } else { 0 };
                match s.ptr_at(slot, 0)? {
                    ZonePtr::Null => Ok(()),
                    ZonePtr::Offset(p) => { s.note_offset(p); Ok(()) }
                    ZonePtr::Following | ZonePtr::Insert => {
                        let body = if small_trans != 0 { s.alloc_load(1, 3 * count)? } else { s.alloc_load(4, 6 * count)? };
                        s.fixup_slot(slot, body)
                    }
                }
            }
        });
    };
}
