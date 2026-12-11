use asset_iw4::size as sz;

use super::{AssetLinkSink, asset_ptr_at_linked, follow_name};
use crate::asset_type::AssetType;
use crate::zone::{Ptr, Result, XFILE_BLOCK_TEMP, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream};

crate::impl_fastfile_sound_loaders!(iw4);

/// Shared `snd_alias_list` / `LoadedSound` / `SndCurve` loaders for IW4 and IW5.
#[macro_export]
macro_rules! impl_fastfile_sound_loaders {
    ($family:ident) => {
        const SAT_LOADED: u8 = 1;

        pub(super) fn load_sound(
            s: &mut ZoneStream<'_>,
            links: &mut dyn AssetLinkSink,
        ) -> Result<()> {
            let p = s.alloc_load(4, s.layout(sz::SND_ALIAS_LIST, 24))?;
            let count = s.i32_at(p, s.layout(8, 16))?.max(0) as usize;
            s.push(XFILE_BLOCK_VIRTUAL)?;
            follow_name(s, p, 0)?;
            $crate::fastfile_iw4_other!(
                $family,
                {
                    s.record_sound_list_name(match s.ptr_at(p, 0)? {
                        ZonePtr::Offset(q) => Some(s.resolve_alias(q)),
                        _ => None,
                    });
                },
                {}
            );

            let head_off = s.layout(4, 8);
            let head = if s.begin_body(p.at(head_off))? {
                let alias =
                    $crate::fastfile_iw4_other!($family, { s.layout(sz::SND_ALIAS, 136) }, {
                        s.layout(sz::SND_ALIAS, 152)
                    });
                let arr = s.alloc_load(4, alias * count)?;
                $crate::fastfile_iw4_other!(
                    $family,
                    {
                        s.fixup_slot(p.at(head_off), arr)?;
                    },
                    {}
                );
                for i in 0..count {
                    load_snd_alias(s, links, arr.at(i * alias))?;
                }
                Some(arr)
            } else {
                $crate::fastfile_iw4_other!(
                    $family,
                    {
                        match s.ptr_at(p, head_off)? {
                            ZonePtr::Offset(arr) => Some(s.resolve_alias(arr)),
                            _ => None,
                        }
                    },
                    { None }
                )
            };
            links.capture_sound(s, p, count, head)?;
            s.pop()
        }

        fn load_snd_alias(
            s: &mut ZoneStream<'_>,
            links: &mut dyn AssetLinkSink,
            p: Ptr,
        ) -> Result<()> {
            let (n0, n1, n2, n3, n4, sf_off, sm_off, sm_size) = $crate::fastfile_iw4_other!(
                $family,
                {
                    (
                        0,
                        s.layout(4, 8),
                        s.layout(8, 16),
                        s.layout(12, 24),
                        s.layout(16, 32),
                        s.layout(20, 40),
                        s.layout(96, 128),
                        s.layout(sz::SPEAKER_MAP, 80),
                    )
                },
                {
                    (
                        sz::SND_ALIAS_ALIAS_NAME_OFF,
                        s.layout(sz::SND_ALIAS_SUBTITLE_OFF, 8),
                        s.layout(sz::SND_ALIAS_SECONDARY_OFF, 16),
                        s.layout(sz::SND_ALIAS_CHAIN_OFF, 24),
                        s.layout(sz::SND_ALIAS_MIXER_GROUP_OFF, 32),
                        s.layout(sz::SND_ALIAS_SOUND_FILE_OFF, 40),
                        s.layout(sz::SND_ALIAS_SPEAKER_MAP_OFF, 144),
                        s.layout(sz::SPEAKER_MAP, 64),
                    )
                }
            );
            $crate::fastfile_walk_stage!($family, s, "snd_alias.names");
            for off in [n0, n1, n2, n3, n4] {
                follow_name(s, p, off)?;
            }
            $crate::fastfile_walk_stage!($family, s, "snd_alias.sound_file");
            if s.begin_body(p.at(sf_off))? {
                let file = load_sound_file(s, links)?;
                s.fixup_slot(p.at(sf_off), file)?;
            }
            $crate::fastfile_walk_stage!($family, s, "snd_alias.curve");
            $crate::fastfile_iw4_other!(
                $family,
                {
                    asset_ptr_at_linked(s, links, AssetType::SoundCurve, p.at(s.layout(80, 104)))?;
                },
                {
                    asset_ptr_at(
                        s,
                        links,
                        AssetType::SoundCurve,
                        p.at(s.layout(sz::SND_ALIAS_VOLUME_FALLOFF_CURVE_OFF, 120)),
                    )?;
                }
            );
            $crate::fastfile_walk_stage!($family, s, "snd_alias.speaker_map");
            if s.begin_body(p.at(sm_off))? {
                let sm = s.alloc_load(4, sm_size)?;
                $crate::fastfile_iw4_other!(
                    $family,
                    {
                        s.fixup_slot(p.at(sm_off), sm)?;
                    },
                    {}
                );
                s.follow_string(sm, s.layout(4, 8))?;
                $crate::fastfile_iw4_other!(
                    $family,
                    {
                        if s.wire_format() == crate::Iw4WireFormat::X64 {
                            for i in 0..4 {
                                let row = sm.at(16 + i * 16);
                                s.plain_array(row, 8, 4, 8, s.u8_at(row, 0)? as usize)?;
                            }
                        }
                    },
                    {
                        if s.wire_format() == Iw5WireFormat::X64 {
                            for i in 0..4 {
                                let map = sm.at(16 + i * 12);
                                s.plain_array(map, 4, 4, 8, s.u32_at(map, 0)? as usize)?;
                            }
                        }
                    }
                );
            }
            Ok(())
        }

        fn load_sound_file(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<Ptr> {
            let p = s.alloc_load(4, s.layout(sz::SOUND_FILE, 24))?;
            let (dir_off, name_off) = (s.layout(4, 8), s.layout(8, 16));
            if s.u8_at(p, 0)? == SAT_LOADED {
                let loaded = $crate::fastfile_iw4_other!(
                    $family,
                    { asset_ptr_at_linked(s, links, AssetType::LoadedSound, p.at(dir_off))? },
                    { load_asset_at_observed(s, AssetType::LoadedSound, p.at(dir_off), links)? }
                );
                if loaded {
                    links.bind_last_loaded_to_sound_file(p)?;
                }
            } else {
                follow_name(s, p, dir_off)?;
                follow_name(s, p, name_off)?;
                links.bind_streamed_sound_file(
                    p,
                    cstr_at(s, p, dir_off).unwrap_or(""),
                    cstr_at(s, p, name_off).unwrap_or(""),
                )?;
            }
            Ok(p)
        }

        fn cstr_at<'a>(s: &'a ZoneStream<'_>, parent: Ptr, field: usize) -> Option<&'a str> {
            match s.ptr_at(parent, field).ok()? {
                ZonePtr::Offset(q) => s.cstr(s.resolve_alias(q)).ok(),
                ZonePtr::Null => Some(""),
                _ => None,
            }
        }

        pub(super) fn load_loaded_sound(
            s: &mut ZoneStream<'_>,
            links: &mut dyn AssetLinkSink,
        ) -> Result<()> {
            $crate::fastfile_walk_stage!($family, s, "loaded_sound");
            let p = s.alloc_load(4, s.layout(sz::LOADED_SOUND, 64))?;
            let data_len = s.u32_at(p, s.layout(12, 32))? as usize;
            s.push(XFILE_BLOCK_VIRTUAL)?;
            follow_name(s, p, 0)?;
            s.push(XFILE_BLOCK_TEMP)?;
            let pcm_ptr = s.plain_array(p, s.layout(40, 56), 1, 1, data_len)?;
            $crate::fastfile_walk_stage!($family, s, "loaded_sound.pcm");
            links.capture_loaded_sound(
                s,
                p,
                pcm_ptr.unwrap_or(p),
                pcm_ptr.map_or(0, |_| data_len),
            )?;
            s.pop()?;
            s.pop()
        }

        pub(super) fn load_snd_curve(
            s: &mut ZoneStream<'_>,
            links: &mut dyn AssetLinkSink,
        ) -> Result<()> {
            let p = s.alloc_load(4, s.layout(sz::SND_CURVE, 144))?;
            s.push(XFILE_BLOCK_VIRTUAL)?;
            follow_name(s, p, 0)?;
            links.capture_snd_curve(s, p)?;
            s.pop()
        }
    };
}
