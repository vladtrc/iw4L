use crate::zone::decoder::Iw5ZoneImageExt;
use std::collections::HashMap;
use std::path::Path;

use crate::zone::decoder::Iw5ZoneMemory;
use asset_audio::{
    CapturedAlias, CapturedSndCurve, InspectedSoundFile, LoadedSoundPcm, MSS_PCM, SoundCatalog,
};
use asset_core::FamilyId;
use asset_iw4::snd_alias::{SND_CURVE_KNOT_COUNT, SND_CURVE_KNOT_STRIDE, SND_CURVE_KNOTS};
use ext_iw5_fastfile::size as sz;
use ext_iw5_fastfile::{
    AssetLinkSink, AssetSink, AssetType, Ptr, ScriptStrings, ZonePtr, ZoneStream,
    load_asset_at_observed, load_zone,
};

#[derive(Default)]
pub struct Iw5SoundCapture {
    common: asset_audio::NativeSoundCaptureState,
    last_curve_name: Option<String>,
    loaded_by_ptr: HashMap<(u8, u32), String>,
    curve_by_ptr: HashMap<(u8, u32), String>,
}

impl Iw5SoundCapture {
    pub fn for_zone(path: &Path) -> Self {
        Self {
            common: asset_audio::NativeSoundCaptureState::for_zone(path, FamilyId::new("iw5")),
            ..Self::default()
        }
    }

    pub fn finish(self) -> SoundCatalog {
        self.common.finish(true)
    }
}

struct Iw5SoundSink {
    capture: Iw5SoundCapture,
    walk: asset_audio::SoundCaptureWalk,
}

impl AssetSink for Iw5SoundSink {
    fn set_script_strings(&mut self, _strings: ScriptStrings) {}

    fn load_asset(
        &mut self,
        s: &mut ZoneStream<'_>,
        index: usize,
        ty: AssetType,
        slot: Ptr,
    ) -> ext_iw5_fastfile::Result<()> {
        self.walk.begin(index, ty.name());
        load_asset_at_observed(s, ty, slot, &mut self.capture)?;
        self.walk.end();
        Ok(())
    }
}

impl AssetLinkSink for Iw5SoundCapture {
    fn loaded(
        &mut self,
        _s: &ZoneStream<'_>,
        ty: AssetType,
        slot: Ptr,
        insert_slot: Option<Ptr>,
    ) -> ext_iw5_fastfile::Result<()> {
        if ty == AssetType::LoadedSound
            && let Some(name) = self.common.last_loaded_name.clone()
        {
            self.loaded_by_ptr.insert(file_key(slot), name.clone());
            if let Some(ins) = insert_slot {
                self.loaded_by_ptr.insert(file_key(ins), name);
            }
        }
        if ty == AssetType::SoundCurve
            && let Some(name) = self.last_curve_name.clone()
        {
            self.curve_by_ptr.insert(file_key(slot), name.clone());
            if let Some(ins) = insert_slot {
                self.curve_by_ptr.insert(file_key(ins), name);
            }
        }
        Ok(())
    }

    fn alias(&mut self, ty: AssetType, slot: Ptr, target: Ptr) -> ext_iw5_fastfile::Result<()> {
        if ty == AssetType::LoadedSound
            && let Some(name) = self.loaded_by_ptr.get(&file_key(target)).cloned()
        {
            self.loaded_by_ptr.insert(file_key(slot), name);
        }
        if ty == AssetType::SoundCurve
            && let Some(name) = self.curve_by_ptr.get(&file_key(target)).cloned()
        {
            self.curve_by_ptr.insert(file_key(slot), name);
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
        let name = name_at(s, header, 0).unwrap_or(String::new());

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
                    s.u32_at(header, 4 + 12).unwrap_or(0),
                    s.i32_at(header, 4 + 16).unwrap_or(0),
                    s.i32_at(header, 4 + 20).unwrap_or(0),
                    s.u32_at(header, 4 + 24).unwrap_or(0),
                    s.u32_at(header, 4 + 28).unwrap_or(0),
                )
            };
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
        self.common.catalog.ingest_loaded(LoadedSoundPcm {
            name,
            game: FamilyId::new("iw5"),
            format,
            rate,
            bits,
            channels,
            samples,
            block_size,
            pcm: pcm_bytes.into(),
            zone: self.common.catalog.capture_zone_for_ingest(),
            seek_table: Vec::new(),
            external_media: None,
        });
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
        let name = name_at(s, header, 0).unwrap_or(String::new());
        let count = s
            .u16_at(header, s.layout(SND_CURVE_KNOT_COUNT, 8))
            .unwrap_or(0) as usize;
        let n = count.min(16);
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
        let name = name_at(s, list, 0).unwrap_or(String::new());
        let Some(arr) = head else {
            if count > 0 {
                self.common.catalog.capture_gaps += 1;
            }
            return Ok(());
        };
        let mut aliases = Vec::with_capacity(count);
        for i in 0..count {
            let row = arr.at(i * s.layout(sz::SND_ALIAS, 152));
            aliases.push(self.capture_alias_row(s, row));
        }
        asset_audio::ingest_captured_aliases(
            &mut self.common.catalog,
            name,
            aliases,
            FamilyId::new("iw5"),
        );
        Ok(())
    }
}

impl Iw5SoundCapture {
    fn capture_alias_row(&self, s: &ZoneStream<'_>, row: Ptr) -> CapturedAlias {
        let (loaded_name, streamed, file_type, file_exists, file_name, file_u, file_u_deref) =
            match s
                .ptr_at(row, s.layout(sz::SND_ALIAS_SOUND_FILE_OFF, 40))
                .ok()
            {
                Some(ZonePtr::Offset(p)) => {
                    let file = s.resolve_alias(p);
                    let key = file_key(file);
                    let loaded = self.common.file_to_loaded.get(&key).cloned();
                    let streamed = self.common.file_to_streamed.get(&key).cloned();
                    let inspected = inspect_sound_file(s, file);
                    let u = s.ptr_at(file, s.layout(4, 8)).ok();
                    let loaded = loaded.or_else(|| match u {
                        Some(ZonePtr::Offset(q)) => {
                            self.loaded_by_ptr.get(&file_key(q)).cloned().or_else(|| {
                                self.loaded_by_ptr
                                    .get(&file_key(s.resolve_alias(q)))
                                    .cloned()
                            })
                        }
                        _ => None,
                    });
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
        let sound_file = s
            .ptr_at(row, s.layout(sz::SND_ALIAS_SOUND_FILE_OFF, 40))
            .ok();
        let loaded = asset_audio::capture_loaded_edge(
            zone_ptr_kind(sound_file),
            file_type,
            file_u,
            file_u_deref,
            loaded_name.as_deref(),
        );
        let curve_field = row.at(s.layout(sz::SND_ALIAS_VOLUME_FALLOFF_CURVE_OFF, 120));
        let volume_falloff = self
            .curve_by_ptr
            .get(&file_key(curve_field))
            .and_then(|name| self.common.catalog.curve_in(FamilyId::new("iw5"), name))
            .cloned()
            .or_else(|| {
                match s
                    .ptr_at(row, s.layout(sz::SND_ALIAS_VOLUME_FALLOFF_CURVE_OFF, 120))
                    .ok()
                {
                    Some(ZonePtr::Offset(p)) => {
                        let target = s.resolve_alias(p);
                        self.curve_by_ptr
                            .get(&file_key(target))
                            .or_else(|| self.curve_by_ptr.get(&file_key(p)))
                            .cloned()
                            .and_then(|name| {
                                self.common
                                    .catalog
                                    .curve_in(FamilyId::new("iw5"), &name)
                                    .cloned()
                            })
                    }
                    _ => None,
                }
            });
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
            sequence: s
                .i32_at(row, s.layout(sz::SND_ALIAS_SEQUENCE_OFF, 48))
                .unwrap_or(0),
            vol_min: s
                .f32_at(row, s.layout(sz::SND_ALIAS_VOL_MIN_OFF, 52))
                .unwrap_or(0.0),
            vol_max: s
                .f32_at(row, s.layout(sz::SND_ALIAS_VOL_MAX_OFF, 56))
                .unwrap_or(0.0),
            vol_mod_index: s
                .u32_at(row, s.layout(sz::SND_ALIAS_VOL_MOD_INDEX_OFF, 60))
                .ok(),
            pitch_min: s
                .f32_at(row, s.layout(sz::SND_ALIAS_PITCH_MIN_OFF, 64))
                .unwrap_or(0.0),
            pitch_max: s
                .f32_at(row, s.layout(sz::SND_ALIAS_PITCH_MAX_OFF, 68))
                .unwrap_or(0.0),
            dist_min: s
                .f32_at(row, s.layout(sz::SND_ALIAS_DIST_MIN_OFF, 72))
                .unwrap_or(0.0),
            dist_max: s
                .f32_at(row, s.layout(sz::SND_ALIAS_DIST_MAX_OFF, 76))
                .unwrap_or(0.0),
            flags: s.u32_at(row, s.layout(sz::SND_ALIAS_FLAGS_OFF, 84)).ok(),
            looping: s
                .u32_at(row, s.layout(sz::SND_ALIAS_FLAGS_OFF, 84))
                .ok()
                .map(|flags| flags & 1 != 0),
            channel_id: s
                .u32_at(row, s.layout(sz::SND_ALIAS_FLAGS_OFF, 84))
                .ok()
                .map(|flags| (flags >> 9) & 0x3f),
            probability: s
                .f32_at(row, s.layout(sz::SND_ALIAS_PROBABILITY_OFF, 100))
                .unwrap_or(1.0),
            start_delay: s
                .i32_at(row, s.layout(sz::SND_ALIAS_START_DELAY_OFF, 112))
                .unwrap_or(0),
            volume_falloff,
            speaker_map: speaker_map_name(s, row),
            stereo_speaker_gains: stereo_speaker_gains(s, row),
            entity_limit_count: None,
            ..CapturedAlias::default()
        }
    }
}

fn inspect_sound_file(s: &ZoneStream<'_>, file: Ptr) -> InspectedSoundFile {
    let file_type = s.u8_at(file, 0).ok();
    let file_exists = s.u8_at(file, 1).ok();
    asset_audio::inspect_native_sound_file(
        file_type,
        file_exists,
        || match s.ptr_at(file, s.layout(4, 8)).ok() {
            Some(ZonePtr::Offset(p)) => {
                let target = s.resolve_alias(p);
                match s.u32_at(target, 0).ok().map(ZonePtr::decode) {
                    Some(ZonePtr::Following) | Some(ZonePtr::Insert) => None,
                    _ => name_at(s, target, 0),
                }
            }
            _ => None,
        },
        || {
            let dir = name_at(s, file, s.layout(4, 8)).unwrap_or(String::new());
            let name = name_at(s, file, s.layout(8, 16)).unwrap_or(String::new());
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

fn speaker_map_name(s: &ZoneStream<'_>, row: Ptr) -> Option<String> {
    match s
        .ptr_at(row, s.layout(sz::SND_ALIAS_SPEAKER_MAP_OFF, 144))
        .ok()?
    {
        ZonePtr::Offset(p) => name_at(s, s.resolve_alias(p), s.layout(4, 8)),
        _ => None,
    }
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

fn offset_deref_kind(s: &ZoneStream<'_>, p: Ptr) -> Option<&'static str> {
    match s.u32_at(p, 0).ok().map(ZonePtr::decode) {
        Some(ZonePtr::Following) => Some("following"),
        Some(ZonePtr::Insert) => Some("insert"),
        Some(ZonePtr::Null) => Some("null"),
        Some(ZonePtr::Offset(_)) => Some("offset"),
        None => None,
    }
}

pub fn load_sound_catalog_iw5(path: &Path) -> Result<SoundCatalog, String> {
    let image = asset_audio::open_sound_capture_zone(path, FamilyId::new("iw5"), "IW5")?;
    let header = image.iw5_header().map_err(|e| e.to_string())?;
    let mut memory = Iw5ZoneMemory::for_header(&header);
    let mut stream = memory.stream(&image.bytes).map_err(|e| e.to_string())?;
    let mut sink = Iw5SoundSink {
        capture: Iw5SoundCapture::for_zone(path),
        walk: Default::default(),
    };
    if let Err(e) = load_zone(&mut stream, &mut sink) {
        sink.walk.report("iw5", e);
    }
    Ok(sink.capture.finish())
}

impl asset_audio::NativeSoundCapture for Iw5SoundCapture {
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
