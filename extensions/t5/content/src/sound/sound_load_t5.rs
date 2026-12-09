use crate::zone::decoder::{T5ZoneImageExt, T5ZoneMemory};
use asset_audio::{CapturedAlias, CapturedSndCurve, InspectedSoundFile, MSS_PCM};
use asset_core::FamilyId;
use ext_t5_fastfile::{AssetLinkSink, AssetType, Ptr, ZonePtr, ZoneStream, size as sz};

#[derive(Default)]
pub struct T5SoundCapture {
    common: asset_audio::NativeSoundCaptureState,
}

asset_audio::define_native_sound_capture_glue! {
    capture: T5SoundCapture,
    sink: T5SoundSink,
    loader: load_sound_catalog_t5,
    ff: ext_t5_fastfile,
    game: "t5",
    display: "T5",
    resolve_iw5: false,
    header_fn: t5_header,
    memory: T5ZoneMemory,
    resolve_deref: true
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
            self.common.catalog.ingest_curve(CapturedSndCurve {
                name: format!("t5/curve/{i}"),
                knots,
            });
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
        let name = name_at(s, header, sz::LOADED_SOUND_NAME_OFF).unwrap_or_default();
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
        let format = if t5_format == sz::SND_ASSET_FORMAT_PCMS16 {
            MSS_PCM
        } else {
            t5_format
        };
        let seek_table = if t5_format == sz::SND_ASSET_FORMAT_WMA {
            read_seek_table(s, asset)
        } else {
            Vec::new()
        };
        self.common.ingest_loaded_pcm(
            FamilyId::new("t5"),
            name,
            format,
            rate,
            16,
            channels,
            samples,
            block_size,
            pcm_bytes,
            seek_table,
        );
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
        self.capture_sound_list(
            s,
            list,
            count,
            head,
            sz::SND_ALIAS_LIST_NAME_OFF,
            sz::SND_ALIAS,
        )
    }
}

impl T5SoundCapture {
    fn capture_alias_row(&self, s: &ZoneStream<'_>, row: Ptr) -> CapturedAlias {
        let ((loaded_name, streamed, file_type, file_exists, file_name, _, _), loaded) = self
            .resolve_sound_file_binding(
                s,
                row,
                sz::SND_ALIAS_SOUND_FILE_OFF,
                sz::SOUND_FILE_UNION_OFF,
                |_| None,
                inspect_sound_file,
            );
        let u16_unit =
            |off, denom: f32| s.u16_at(row, off).map(|v| v as f32 / denom).unwrap_or(0.0);
        let flags = s.u32_at(row, sz::SND_ALIAS_FLAGS_OFF).ok();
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
            vol_min: u16_unit(sz::SND_ALIAS_VOL_MIN_OFF, 65535.0),
            vol_max: u16_unit(sz::SND_ALIAS_VOL_MAX_OFF, 65535.0),
            pitch_min: u16_unit(sz::SND_ALIAS_PITCH_MIN_OFF, 32767.0),
            pitch_max: u16_unit(sz::SND_ALIAS_PITCH_MAX_OFF, 32767.0),
            dist_min: u16_unit(sz::SND_ALIAS_DIST_MIN_OFF, 1.0),
            dist_max: u16_unit(sz::SND_ALIAS_DIST_MAX_OFF, 1.0),
            flags,
            looping: flags.map(|f| f & 1 != 0),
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
                distance_max: u16_unit(sz::SND_ALIAS_PRIORITY_DISTANCE_OFF, 1.0),
            }),
            limit_count: s.u8_at(row, sz::SND_ALIAS_LIMIT_COUNT_OFF).ok(),
            entity_limit_count: s.u8_at(row, sz::SND_ALIAS_ENTITY_LIMIT_COUNT_OFF).ok(),
            ..CapturedAlias::default()
        }
    }
}

fn inspect_sound_file(s: &ZoneStream<'_>, file: Ptr) -> InspectedSoundFile {
    asset_audio::inspect_native_sound_file(
        s.u8_at(file, sz::SOUND_FILE_TYPE_OFF).ok(),
        s.u8_at(file, sz::SOUND_FILE_EXISTS_OFF).ok(),
        || inspect_loaded_union(s, file, sz::SOUND_FILE_UNION_OFF, sz::LOADED_SOUND_NAME_OFF),
        || {
            let name = name_at(s, file, sz::SOUND_FILE_UNION_OFF)
                .or_else(|| match s.ptr_at(file, sz::SOUND_FILE_UNION_OFF).ok() {
                    Some(ZonePtr::Offset(p)) => {
                        name_at(s, s.resolve_alias(p), sz::STREAMED_SOUND_FILENAME_OFF)
                    }
                    _ => None,
                })
                .unwrap_or_default();
            let streamed = (!name.is_empty()).then(|| (String::new(), name.clone()));
            (streamed, (!name.is_empty()).then_some(name))
        },
    )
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
    let Ok(bytes) = s.slice_at(s.resolve_alias(p), 0, count * 4) else {
        return Vec::new();
    };
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect()
}

fn normalize_streamed((dir, name): (String, String)) -> (String, String) {
    if !dir.is_empty() {
        return (dir, name);
    }
    let path = name.replace('\\', "/");
    let relative = path
        .strip_prefix("sound/")
        .or_else(|| path.split_once('/')?.1.strip_prefix("sound/"));
    if let Some((directory, file)) = relative.and_then(|r| r.rsplit_once('/')) {
        return (directory.to_owned(), file.to_owned());
    }
    (dir, name)
}
