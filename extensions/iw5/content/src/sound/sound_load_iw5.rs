use crate::zone::decoder::{Iw5ZoneImageExt, Iw5ZoneMemory};
use asset_audio::{CapturedAlias, CapturedSndCurve, InspectedSoundFile, MSS_PCM};
use asset_core::FamilyId;
use asset_iw4::snd_alias::{SND_CURVE_KNOT_COUNT, SND_CURVE_KNOT_STRIDE, SND_CURVE_KNOTS};
use ext_iw5_fastfile::{AssetLinkSink, AssetType, Ptr, ZonePtr, ZoneStream, size as sz};
use std::collections::HashMap;

#[derive(Default)]
pub struct Iw5SoundCapture {
    common: asset_audio::NativeSoundCaptureState,
    last_curve_name: Option<String>,
    loaded_by_ptr: HashMap<(u8, u32), String>,
    curve_by_ptr: HashMap<(u8, u32), String>,
}

asset_audio::define_native_sound_capture_glue! {
    capture: Iw5SoundCapture,
    sink: Iw5SoundSink,
    loader: load_sound_catalog_iw5,
    ff: ext_iw5_fastfile,
    game: "iw5",
    display: "IW5",
    resolve_iw5: true,
    header_fn: iw5_header,
    memory: Iw5ZoneMemory,
    resolve_deref: false
}

impl AssetLinkSink for Iw5SoundCapture {
    fn loaded(
        &mut self,
        _s: &ZoneStream<'_>,
        ty: AssetType,
        slot: Ptr,
        insert_slot: Option<Ptr>,
    ) -> ext_iw5_fastfile::Result<()> {
        let record = |map: &mut HashMap<(u8, u32), String>, name: Option<String>| {
            if let Some(name) = name {
                map.insert(file_key(slot), name.clone());
                if let Some(ins) = insert_slot {
                    map.insert(file_key(ins), name);
                }
            }
        };
        if ty == AssetType::LoadedSound {
            record(
                &mut self.loaded_by_ptr,
                self.common.last_loaded_name.clone(),
            );
        } else if ty == AssetType::SoundCurve {
            record(&mut self.curve_by_ptr, self.last_curve_name.clone());
        }
        Ok(())
    }

    fn alias(&mut self, ty: AssetType, slot: Ptr, target: Ptr) -> ext_iw5_fastfile::Result<()> {
        let map = match ty {
            AssetType::LoadedSound => &mut self.loaded_by_ptr,
            AssetType::SoundCurve => &mut self.curve_by_ptr,
            _ => return Ok(()),
        };
        if let Some(name) = map.get(&file_key(target)).cloned() {
            map.insert(file_key(slot), name);
        }
        Ok(())
    }

    fn capture_raw_file(
        &mut self,
        name: &str,
        data: &[u8],
        zlib_compressed: bool,
    ) -> ext_iw5_fastfile::Result<()> {
        self.common
            .catalog
            .ingest_rawfile(name, data, zlib_compressed);
        Ok(())
    }

    fn capture_loaded_sound(
        &mut self,
        s: &ZoneStream<'_>,
        header: Ptr,
        pcm: Ptr,
        data_len: usize,
    ) -> ext_iw5_fastfile::Result<()> {
        let name = name_at(s, header, 0).unwrap_or_default();
        let (format, rate, bits, channels, samples, block_size) =
            if s.wire_format() == ext_iw5_fastfile::Iw5WireFormat::X64 {
                let format = i32::from(s.u16_at(header, 8).unwrap_or(0));
                let channels = i32::from(s.u16_at(header, 10).unwrap_or(0));
                let rate = s.u32_at(header, 12).unwrap_or(0);
                let block_size = u32::from(s.u16_at(header, 20).unwrap_or(0));
                let bits = i32::from(s.u16_at(header, 22).unwrap_or(0));
                let samples = if format == MSS_PCM && block_size != 0 {
                    (data_len / block_size as usize) as u32
                } else {
                    0
                };
                (format, rate, bits, channels, samples, block_size)
            } else {
                (
                    s.i32_at(header, 4).unwrap_or(0),
                    s.u32_at(header, 16).unwrap_or(0),
                    s.i32_at(header, 20).unwrap_or(0),
                    s.i32_at(header, 24).unwrap_or(0),
                    s.u32_at(header, 28).unwrap_or(0),
                    s.u32_at(header, 32).unwrap_or(0),
                )
            };
        let pcm_bytes =
            asset_audio::capture_pcm_bytes(data_len, || s.slice_at(pcm, 0, data_len).ok());
        self.common.ingest_loaded_pcm(
            FamilyId::new("iw5"),
            name,
            format,
            rate,
            bits,
            channels,
            samples,
            block_size,
            pcm_bytes,
            Vec::new(),
        );
        Ok(())
    }

    fn bind_last_loaded_to_sound_file(&mut self, file: Ptr) -> ext_iw5_fastfile::Result<()> {
        self.common.bind_loaded(file_key(file));
        Ok(())
    }

    fn bind_streamed_sound_file(
        &mut self,
        file: Ptr,
        dir: &str,
        name: &str,
    ) -> ext_iw5_fastfile::Result<()> {
        self.common.bind_streamed(file_key(file), dir, name);
        Ok(())
    }

    fn capture_snd_curve(
        &mut self,
        s: &ZoneStream<'_>,
        header: Ptr,
    ) -> ext_iw5_fastfile::Result<()> {
        let name = name_at(s, header, 0).unwrap_or_default();
        let n = (s
            .u16_at(header, s.layout(SND_CURVE_KNOT_COUNT, 8))
            .unwrap_or(0) as usize)
            .min(16);
        let knots_off = s.layout(SND_CURVE_KNOTS, 12);
        let knots = asset_audio::capture_curve_knots(n, knots_off, SND_CURVE_KNOT_STRIDE, |off| {
            Ok::<_, std::convert::Infallible>(s.f32_at(header, off).unwrap_or(0.0))
        })
        .expect("infallible curve read");
        self.last_curve_name = Some(name.clone());
        self.curve_by_ptr.insert(file_key(header), name.clone());
        if !name.is_empty() {
            self.common
                .catalog
                .ingest_curve(CapturedSndCurve { name, knots });
        }
        Ok(())
    }

    fn capture_sound(
        &mut self,
        s: &ZoneStream<'_>,
        list: Ptr,
        count: usize,
        head: Option<Ptr>,
    ) -> ext_iw5_fastfile::Result<()> {
        let stride = s.layout(sz::SND_ALIAS, 152);
        self.capture_sound_list(s, list, count, head, 0, stride)
    }
}

impl Iw5SoundCapture {
    fn capture_alias_row(&self, s: &ZoneStream<'_>, row: Ptr) -> CapturedAlias {
        let ((loaded_name, streamed, file_type, file_exists, file_name, _, _), loaded) = self
            .resolve_sound_file_binding(
                s,
                row,
                s.layout(sz::SND_ALIAS_SOUND_FILE_OFF, 40),
                s.layout(4, 8),
                |q| {
                    self.loaded_by_ptr
                        .get(&file_key(q))
                        .or_else(|| self.loaded_by_ptr.get(&file_key(s.resolve_alias(q))))
                        .cloned()
                },
                inspect_sound_file,
            );
        let curve_off = s.layout(sz::SND_ALIAS_VOLUME_FALLOFF_CURVE_OFF, 120);
        let lookup_curve = |ptr: Ptr| {
            self.curve_by_ptr
                .get(&file_key(ptr))
                .and_then(|name| self.common.catalog.curve_in(FamilyId::new("iw5"), name))
                .cloned()
        };
        let volume_falloff = lookup_curve(row.at(curve_off)).or_else(|| {
            let ZonePtr::Offset(p) = s.ptr_at(row, curve_off).ok()? else {
                return None;
            };
            lookup_curve(s.resolve_alias(p)).or_else(|| lookup_curve(p))
        });
        let f32_at = |x86, x64, d| s.f32_at(row, s.layout(x86, x64)).unwrap_or(d);
        let i32_at = |x86, x64| s.i32_at(row, s.layout(x86, x64)).unwrap_or(0);
        let flags = s.u32_at(row, s.layout(sz::SND_ALIAS_FLAGS_OFF, 84)).ok();
        CapturedAlias {
            secondary: name_at(s, row, s.layout(sz::SND_ALIAS_SECONDARY_OFF, 16)),
            chain: name_at(s, row, s.layout(sz::SND_ALIAS_CHAIN_OFF, 24)),
            mixer_group: name_at(s, row, s.layout(sz::SND_ALIAS_MIXER_GROUP_OFF, 32)),
            loaded_name,
            loaded,
            streamed,
            file_type,
            file_exists,
            file_name,
            sequence: i32_at(sz::SND_ALIAS_SEQUENCE_OFF, 48),
            vol_min: f32_at(sz::SND_ALIAS_VOL_MIN_OFF, 52, 0.0),
            vol_max: f32_at(sz::SND_ALIAS_VOL_MAX_OFF, 56, 0.0),
            vol_mod_index: s
                .u32_at(row, s.layout(sz::SND_ALIAS_VOL_MOD_INDEX_OFF, 60))
                .ok(),
            pitch_min: f32_at(sz::SND_ALIAS_PITCH_MIN_OFF, 64, 0.0),
            pitch_max: f32_at(sz::SND_ALIAS_PITCH_MAX_OFF, 68, 0.0),
            dist_min: f32_at(sz::SND_ALIAS_DIST_MIN_OFF, 72, 0.0),
            dist_max: f32_at(sz::SND_ALIAS_DIST_MAX_OFF, 76, 0.0),
            flags,
            looping: flags.map(|f| f & 1 != 0),
            channel_id: flags.map(|f| (f >> 9) & 0x3f),
            probability: f32_at(sz::SND_ALIAS_PROBABILITY_OFF, 100, 1.0),
            start_delay: i32_at(sz::SND_ALIAS_START_DELAY_OFF, 112),
            volume_falloff,
            speaker_map: match s
                .ptr_at(row, s.layout(sz::SND_ALIAS_SPEAKER_MAP_OFF, 144))
                .ok()
            {
                Some(ZonePtr::Offset(p)) => name_at(s, s.resolve_alias(p), s.layout(4, 8)),
                _ => None,
            },
            stereo_speaker_gains: stereo_speaker_gains(s, row),
            entity_limit_count: None,
            ..CapturedAlias::default()
        }
    }
}

fn inspect_sound_file(s: &ZoneStream<'_>, file: Ptr) -> InspectedSoundFile {
    asset_audio::inspect_native_sound_file(
        s.u8_at(file, 0).ok(),
        s.u8_at(file, 1).ok(),
        || inspect_loaded_union(s, file, s.layout(4, 8), 0),
        || {
            let dir = name_at(s, file, s.layout(4, 8)).unwrap_or_default();
            let name = name_at(s, file, s.layout(8, 16)).unwrap_or_default();
            let file_name = if dir.is_empty() {
                name.clone()
            } else {
                format!("{dir}/{name}")
            };
            let streamed = (!name.is_empty()).then_some((dir, name));
            (streamed, (!file_name.is_empty()).then_some(file_name))
        },
    )
}

fn stereo_speaker_gains(s: &ZoneStream<'_>, row: Ptr) -> Option<[[f32; 2]; 2]> {
    if s.wire_format() != ext_iw5_fastfile::Iw5WireFormat::X86 {
        return None;
    }
    let ZonePtr::Offset(map) = s.ptr_at(row, sz::SND_ALIAS_SPEAKER_MAP_OFF).ok()? else {
        return None;
    };
    let map = s.resolve_alias(map);
    asset_audio::capture_stereo_speaker_gains(|offset| s.u32_at(map, offset).ok())
}
