use crate::zone::decoder::T5ZoneImageExt;
use std::path::Path;

use crate::zone::decoder::T5ZoneMemory;
use asset_audio::{
    CapturedAlias, CapturedSndCurve, InspectedSoundFile, LoadedSoundPcm, MSS_PCM, SoundCatalog,
};
use asset_core::FamilyId;
use ext_t5_fastfile::size as sz;
use ext_t5_fastfile::{
    AssetLinkSink, AssetSink, AssetType, Ptr, ScriptStrings, ZonePtr, ZoneStream,
    load_asset_at_observed, load_zone,
};

#[derive(Default)]
pub struct T5SoundCapture {
    common: asset_audio::NativeSoundCaptureState,
}

impl T5SoundCapture {
    pub fn for_zone(path: &Path) -> Self {
        Self {
            common: asset_audio::NativeSoundCaptureState::for_zone(path, FamilyId::new("t5")),
            ..Self::default()
        }
    }

    pub fn finish(self) -> SoundCatalog {
        self.common.finish(false)
    }
}

struct T5SoundSink {
    capture: T5SoundCapture,
    walk: asset_audio::SoundCaptureWalk,
}

impl AssetSink for T5SoundSink {
    fn set_script_strings(&mut self, _strings: ScriptStrings) {}

    fn load_asset(
        &mut self,
        s: &mut ZoneStream<'_>,
        index: usize,
        ty: AssetType,
        slot: Ptr,
    ) -> ext_t5_fastfile::Result<()> {
        self.walk.begin(index, ty.name());
        load_asset_at_observed(s, ty, slot, &mut self.capture)?;
        self.walk.end();
        Ok(())
    }
}

impl AssetLinkSink for T5SoundCapture {
    fn capture_snd_curves(
        &mut self,
        s: &ZoneStream<'_>,
        rows: Ptr,
        count: usize,
    ) -> ext_t5_fastfile::Result<()> {
        for i in 0..count {
            let row = rows.at(i * 100);
            let knots = asset_audio::capture_curve_knots(8, 36, 8, |off| s.f32_at(row, off))?;
            let name = format!("t5/curve/{i}");
            self.common
                .catalog
                .ingest_curve(CapturedSndCurve { name, knots });
        }
        Ok(())
    }

    fn capture_snd_groups(
        &mut self,
        s: &ZoneStream<'_>,
        rows: Ptr,
        count: usize,
    ) -> ext_t5_fastfile::Result<()> {
        let mut groups = Vec::with_capacity(count);
        for i in 0..count {
            let row = rows.at(i * 80);
            groups.push(asset_audio::MixerGroup {
                parent: s.i32_at(row, 68)?,
                attenuation: f32::from(s.u16_at(row, 78)?) / 65535.0,
            });
        }
        self.common
            .catalog
            .ingest_mixer_groups(FamilyId::new("t5"), groups);
        Ok(())
    }

    fn loaded(
        &mut self,
        _s: &ZoneStream<'_>,
        _ty: AssetType,
        _slot: Ptr,
        _insert_slot: Option<Ptr>,
    ) -> ext_t5_fastfile::Result<()> {
        Ok(())
    }

    fn alias(&mut self, _ty: AssetType, _slot: Ptr, _target: Ptr) -> ext_t5_fastfile::Result<()> {
        Ok(())
    }

    fn capture_raw_file(
        &mut self,
        name: &str,
        data: &[u8],
        zlib_compressed: bool,
    ) -> ext_t5_fastfile::Result<()> {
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
    ) -> ext_t5_fastfile::Result<()> {
        let name = name_at(s, header, sz::LOADED_SOUND_NAME_OFF).unwrap_or(String::new());
        let asset = header.at(sz::LOADED_SOUND_ASSET_OFF);
        let t5_format = s.i32_at(asset, sz::SND_ASSET_FORMAT_OFF).unwrap_or(-1);
        let rate = s.u32_at(asset, sz::SND_ASSET_FRAME_RATE_OFF).unwrap_or(0);
        let channels = s
            .u32_at(asset, sz::SND_ASSET_CHANNEL_COUNT_OFF)
            .unwrap_or(0) as i32;
        let samples = s.u32_at(asset, sz::SND_ASSET_FRAME_COUNT_OFF).unwrap_or(0);
        let block_size = s.u32_at(asset, sz::SND_ASSET_BLOCK_SIZE_OFF).unwrap_or(0);
        let pcm_bytes =
            asset_audio::capture_pcm_bytes(data_len, || s.slice_at(pcm, 0, data_len).ok());
        if !asset_audio::remember_loaded_name(
            &mut self.common.catalog,
            &mut self.common.last_loaded_name,
            &name,
        ) {
            return Ok(());
        }
        if pcm_bytes.is_empty() {
            return Ok(());
        }

        let (format, bits) = if t5_format == sz::SND_ASSET_FORMAT_PCMS16 {
            (MSS_PCM, 16)
        } else {
            (t5_format, 16)
        };
        let seek_table = if t5_format == sz::SND_ASSET_FORMAT_WMA {
            read_seek_table(s, asset)
        } else {
            Vec::new()
        };
        self.common.catalog.ingest_loaded(LoadedSoundPcm {
            name,
            game: FamilyId::new("t5"),
            format,
            rate,
            bits,
            channels,
            samples,
            block_size,
            pcm: pcm_bytes.into(),
            zone: self.common.catalog.capture_zone_for_ingest(),
            seek_table,
            external_media: None,
        });
        Ok(())
    }

    fn bind_last_loaded_to_sound_file(&mut self, file: Ptr) -> ext_t5_fastfile::Result<()> {
        self.common.bind_loaded(file_key(file));
        Ok(())
    }

    fn bind_streamed_sound_file(
        &mut self,
        file: Ptr,
        dir: &str,
        name: &str,
    ) -> ext_t5_fastfile::Result<()> {
        self.common.bind_streamed(file_key(file), dir, name);
        Ok(())
    }

    fn capture_sound(
        &mut self,
        s: &ZoneStream<'_>,
        list: Ptr,
        count: usize,
        head: Option<Ptr>,
    ) -> ext_t5_fastfile::Result<()> {
        let name = name_at(s, list, sz::SND_ALIAS_LIST_NAME_OFF).unwrap_or(String::new());
        let Some(arr) = head else {
            if count > 0 {
                self.common.catalog.capture_gaps += 1;
            }
            return Ok(());
        };
        let mut aliases = Vec::with_capacity(count);
        for i in 0..count {
            let row = arr.at(i * sz::SND_ALIAS);
            aliases.push(self.capture_alias_row(s, row));
        }
        asset_audio::ingest_captured_aliases(
            &mut self.common.catalog,
            name,
            aliases,
            FamilyId::new("t5"),
        );
        Ok(())
    }
}

impl T5SoundCapture {
    fn capture_alias_row(&self, s: &ZoneStream<'_>, row: Ptr) -> CapturedAlias {
        let (loaded_name, streamed, file_type, file_exists, file_name, file_u, file_u_deref) =
            match s.ptr_at(row, sz::SND_ALIAS_SOUND_FILE_OFF).ok() {
                Some(ZonePtr::Offset(p)) => {
                    let file = s.resolve_alias(p);
                    let key = file_key(file);
                    let loaded = self.common.file_to_loaded.get(&key).cloned();
                    let streamed = self.common.file_to_streamed.get(&key).cloned();
                    let inspected = inspect_sound_file(s, file);
                    let u = s.ptr_at(file, sz::SOUND_FILE_UNION_OFF).ok();
                    let file_u_deref = match u {
                        Some(ZonePtr::Offset(q)) => offset_deref_kind(s, q),
                        _ => None,
                    };
                    asset_audio::merge_sound_file_binding(
                        loaded,
                        streamed,
                        inspected,
                        zone_ptr_kind(u),
                        file_u_deref,
                    )
                }
                Some(ZonePtr::Null) => (None, None, None, None, None, Some("null"), None),
                other => (None, None, Some(0), None, None, zone_ptr_kind(other), None),
            };
        let sound_file = s.ptr_at(row, sz::SND_ALIAS_SOUND_FILE_OFF).ok();
        let loaded = asset_audio::capture_loaded_edge(
            zone_ptr_kind(sound_file),
            file_type,
            file_u,
            file_u_deref,
            loaded_name.as_deref(),
        );
        let vol_min = u16_unit(s, row, sz::SND_ALIAS_VOL_MIN_OFF, 65535.0);
        let vol_max = u16_unit(s, row, sz::SND_ALIAS_VOL_MAX_OFF, 65535.0);
        let pitch_min = u16_unit(s, row, sz::SND_ALIAS_PITCH_MIN_OFF, 32767.0);
        let pitch_max = u16_unit(s, row, sz::SND_ALIAS_PITCH_MAX_OFF, 32767.0);
        let dist_min = s
            .u16_at(row, sz::SND_ALIAS_DIST_MIN_OFF)
            .map(|v| v as f32)
            .unwrap_or(0.0);
        let dist_max = s
            .u16_at(row, sz::SND_ALIAS_DIST_MAX_OFF)
            .map(|v| v as f32)
            .unwrap_or(0.0);
        let probability = match s.u8_at(row, sz::SND_ALIAS_PROBABILITY_OFF).ok() {
            Some(0) | None => 1.0,
            Some(raw) => raw as f32 / 255.0,
        };
        CapturedAlias {
            secondary: name_at(s, row, sz::SND_ALIAS_SECONDARY_OFF),
            loaded_name,
            loaded,
            streamed: streamed.map(normalize_streamed),
            file_type,
            file_exists,
            file_name,
            sequence: 0,
            vol_min,
            vol_max,
            pitch_min,
            pitch_max,
            dist_min,
            dist_max,
            flags: s.u32_at(row, sz::SND_ALIAS_FLAGS_OFF).ok(),
            looping: s
                .u32_at(row, sz::SND_ALIAS_FLAGS_OFF)
                .ok()
                .map(|flags| flags & 1 != 0),
            probability,
            start_delay: s
                .u16_at(row, sz::SND_ALIAS_START_DELAY_OFF)
                .map(i32::from)
                .unwrap_or(0),

            distance_curve_names: s
                .u8_at(row, 76)
                .ok()
                .zip(s.u8_at(row, 78).ok())
                .map(|(dry, near)| [format!("t5/curve/{dry}"), format!("t5/curve/{near}")]),
            voice_priority: Some(asset_audio::VoicePriority {
                thresholds: [
                    s.u8_at(row, sz::SND_ALIAS_PRIORITY_MIN_THRESHOLD_OFF)
                        .unwrap_or(0),
                    s.u8_at(row, sz::SND_ALIAS_PRIORITY_MAX_THRESHOLD_OFF)
                        .unwrap_or(0),
                ],
                values: [
                    s.u8_at(row, sz::SND_ALIAS_PRIORITY_MIN_OFF).unwrap_or(0),
                    s.u8_at(row, sz::SND_ALIAS_PRIORITY_MAX_OFF).unwrap_or(0),
                ],
                distance_max: s
                    .u16_at(row, sz::SND_ALIAS_PRIORITY_DISTANCE_OFF)
                    .map(f32::from)
                    .unwrap_or(0.0),
            }),
            limit_count: s.u8_at(row, sz::SND_ALIAS_LIMIT_COUNT_OFF).ok(),
            entity_limit_count: s.u8_at(row, sz::SND_ALIAS_ENTITY_LIMIT_COUNT_OFF).ok(),
            ..CapturedAlias::default()
        }
    }
}

fn inspect_sound_file(s: &ZoneStream<'_>, file: Ptr) -> InspectedSoundFile {
    let file_type = s.u8_at(file, sz::SOUND_FILE_TYPE_OFF).ok();
    let file_exists = s.u8_at(file, sz::SOUND_FILE_EXISTS_OFF).ok();
    asset_audio::inspect_native_sound_file(
        file_type,
        file_exists,
        || match s.ptr_at(file, sz::SOUND_FILE_UNION_OFF).ok() {
            Some(ZonePtr::Offset(p)) => {
                let target = s.resolve_alias(p);
                match s.u32_at(target, 0).ok().map(ZonePtr::decode) {
                    Some(ZonePtr::Following) | Some(ZonePtr::Insert) => None,
                    _ => name_at(s, target, sz::LOADED_SOUND_NAME_OFF),
                }
            }
            _ => None,
        },
        || {
            let name = name_at(s, file, sz::SOUND_FILE_UNION_OFF)
                .or_else(|| match s.ptr_at(file, sz::SOUND_FILE_UNION_OFF).ok() {
                    Some(ZonePtr::Offset(p)) => {
                        name_at(s, s.resolve_alias(p), sz::STREAMED_SOUND_FILENAME_OFF)
                    }
                    _ => None,
                })
                .unwrap_or(String::new());
            let streamed = (!name.is_empty()).then(|| (String::new(), name.clone()));
            (streamed, (!name.is_empty()).then_some(name))
        },
    )
}

fn name_at(s: &ZoneStream<'_>, parent: Ptr, field: usize) -> Option<String> {
    match s.ptr_at(parent, field).ok()? {
        ZonePtr::Offset(q) => s
            .cstr(s.resolve_alias(q))
            .ok()
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        _ => None,
    }
}

fn u16_unit(s: &ZoneStream<'_>, row: Ptr, off: usize, denom: f32) -> f32 {
    s.u16_at(row, off).map(|v| v as f32 / denom).unwrap_or(0.0)
}

fn read_seek_table(s: &ZoneStream<'_>, asset: Ptr) -> Vec<u32> {
    let count = s
        .u32_at(asset, sz::SND_ASSET_SEEK_TABLE_COUNT_OFF)
        .unwrap_or(0) as usize;
    if count == 0 {
        return Vec::new();
    }
    let Ok(ZonePtr::Offset(p)) = s.ptr_at(asset, sz::SND_ASSET_SEEK_TABLE_OFF) else {
        return Vec::new();
    };
    let ptr = s.resolve_alias(p);
    let Ok(bytes) = s.slice_at(ptr, 0, count * 4) else {
        return Vec::new();
    };
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

fn file_key(p: Ptr) -> (u8, u32) {
    (p.block, p.offset)
}

fn zone_ptr_kind(p: Option<ZonePtr>) -> Option<&'static str> {
    Some(match p? {
        ZonePtr::Null => "null",
        ZonePtr::Offset(_) => "offset",
        ZonePtr::Following => "following",
        ZonePtr::Insert => "insert",
    })
}

fn offset_deref_kind(s: &ZoneStream<'_>, q: Ptr) -> Option<&'static str> {
    match s.u32_at(s.resolve_alias(q), 0).ok().map(ZonePtr::decode) {
        Some(ZonePtr::Following) => Some("following"),
        Some(ZonePtr::Insert) => Some("insert"),
        Some(ZonePtr::Null) => Some("null"),
        Some(ZonePtr::Offset(_)) => Some("offset"),
        None => None,
    }
}

pub fn load_sound_catalog_t5(path: &Path) -> Result<SoundCatalog, String> {
    let image = asset_audio::open_sound_capture_zone(path, FamilyId::new("t5"), "T5")?;
    let header = image.t5_header().map_err(|e| e.to_string())?;
    let mut memory = T5ZoneMemory::for_header(&header);
    let mut stream = memory.stream(&image.bytes).map_err(|e| e.to_string())?;
    let mut sink = T5SoundSink {
        capture: T5SoundCapture::for_zone(path),
        walk: Default::default(),
    };
    if let Err(e) = load_zone(&mut stream, &mut sink) {
        sink.walk.report("t5", e);
    }
    Ok(sink.capture.finish())
}

fn normalize_streamed((dir, name): (String, String)) -> (String, String) {
    if !dir.is_empty() {
        return (dir, name);
    }
    let path = name.replace('\\', "/");
    let relative = path.strip_prefix("sound/").or_else(|| {
        let (_, rest) = path.split_once('/')?;
        rest.strip_prefix("sound/")
    });
    if let Some((directory, file)) = relative.and_then(|relative| relative.rsplit_once('/')) {
        return (directory.to_owned(), file.to_owned());
    }
    (dir, name)
}

impl asset_audio::NativeSoundCapture for T5SoundCapture {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn catalog_mut(&mut self) -> Option<&mut SoundCatalog> {
        Some(&mut self.common.catalog)
    }
    fn finish(self: Box<Self>) -> Result<SoundCatalog, String> {
        Ok((*self).finish())
    }
}
