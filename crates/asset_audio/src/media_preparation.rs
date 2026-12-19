//! CPU-only immutable PCM product acquisition and offline stream preparation.
use crate::{FamilyId, PcmBuffer, PcmError, SoundCatalog};
use asset_transport::NamespaceSoundIwd;

// Bump when PCM decode, layout or trim rules change.
pub const PCM_CONVERSION_REVISION: u32 = 2;

#[derive(Clone, Debug)]
pub enum MediaPrepareError {
    Decode,
    UnsupportedCodec(crate::ExternalAudioCodec),
    MetadataMismatch,
    Native(crate::NativeAudioError),
    InvalidPcm(PcmError),
    Read,
}

impl From<crate::pcm::DecodeError> for MediaPrepareError {
    fn from(error: crate::pcm::DecodeError) -> Self {
        match error {
            crate::pcm::DecodeError::Decode => Self::Decode,
            crate::pcm::DecodeError::Native(error) => Self::Native(error),
            crate::pcm::DecodeError::Read => Self::Read,
            crate::pcm::DecodeError::UnsupportedCodec(codec) => Self::UnsupportedCodec(codec),
            crate::pcm::DecodeError::MetadataMismatch => Self::MetadataMismatch,
            crate::pcm::DecodeError::Pcm(error) => Self::InvalidPcm(error),
        }
    }
}

fn external_stream_key(sound: &crate::LoadedSoundPcm) -> Option<String> {
    let source = sound.external_media.as_ref()?;
    let codec = match source.codec {
        crate::ExternalAudioCodec::PcmS16 => 0u64,
        crate::ExternalAudioCodec::Flac => 1u64,
        crate::ExternalAudioCodec::Unsupported(value) => (1u64 << 32) | u64::from(value),
    };
    Some(asset_transport::artifact_cache::cooked_key(
        "audio_external_pcm_v1",
        &[
            sound.game().as_str().as_bytes(),
            source.path.to_string_lossy().as_bytes(),
            &asset_transport::file_revision(&source.path).to_le_bytes(),
            &source.offset.to_le_bytes(),
            &source.size.to_le_bytes(),
            &source.frames.to_le_bytes(),
            &source.rate.to_le_bytes(),
            &source.channels.to_le_bytes(),
            &codec.to_le_bytes(),
            &PCM_CONVERSION_REVISION.to_le_bytes(),
        ],
    ))
}

/// Linear PCM already has immutable zero-copy backing in the loaded bank.
/// Every other loaded encoding has one decoded product, keyed by the
/// content and all conversion/trim inputs rather than by a catalog slot.
fn loaded_pcm_key(sound: &crate::LoadedSoundPcm) -> Option<String> {
    if sound.external_media.is_some() {
        return external_stream_key(sound);
    }
    if matches!(
        crate::audio_family(sound.game()).and_then(|family| family.decoder.encoding(sound)),
        Some(crate::LoadedAudioEncoding::Pcm),
    ) {
        return None;
    }
    let seek: Vec<u8> = sound
        .seek_table
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    Some(asset_transport::artifact_cache::cooked_key(
        "audio_loaded_pcm_v1",
        &[
            sound.game().as_str().as_bytes(),
            &sound.encoded_content_id(),
            &PCM_CONVERSION_REVISION.to_le_bytes(),
            &sound.format().to_le_bytes(),
            &sound.rate.to_le_bytes(),
            &sound.bits().to_le_bytes(),
            &sound.channels().to_le_bytes(),
            &sound.samples.to_le_bytes(),
            &sound.block_size.to_le_bytes(),
            &seek,
        ],
    ))
}

// A deterministic source codec rejection is a cooked outcome, not a missing
// product. Do not probe optional positive/negative keys as pack misses.
fn cooked_stream(key: &str) -> Option<Result<PcmBuffer, String>> {
    if let Some(pcm) =
        asset_transport::cooked_bundle::MappedCache::open_optional("audio_stream", key)
            .and_then(PcmBuffer::from_packed_pcm)
    {
        return Some(Ok(pcm));
    }
    let rejected =
        asset_transport::cooked_bundle::MappedCache::open_optional("audio_stream_reject", key)?;
    Some(Err(std::str::from_utf8(&rejected).ok()?.to_owned()))
}

fn store_stream(key: &str, result: &Result<PcmBuffer, MediaPrepareError>) -> Result<(), String> {
    match result {
        Ok(pcm) => {
            asset_transport::cache_put_with("audio_stream", key, |out| pcm.write_packed_pcm(out))
        }
        // I/O errors and transient memory pressure must not become permanent
        // codec rejections in an otherwise valid map pack.
        Err(
            MediaPrepareError::Read
            | MediaPrepareError::InvalidPcm(crate::pcm_buffer::PcmError::MemoryLimit),
        ) => Err(format!(
            "cannot bake stream {key}: {:?}",
            result.as_ref().err()
        )),
        Err(error) => {
            asset_transport::cache_put("audio_stream_reject", key, format!("{error:?}").as_bytes())
        }
    }
}

fn prepare_cooked_or_source(
    key: &str,
    decode: impl FnOnce() -> Result<PcmBuffer, MediaPrepareError>,
) -> Result<PcmBuffer, MediaPrepareError> {
    use asset_transport::iwpack;
    if iwpack::selected_pack_active() || iwpack::recording() {
        if let Some(result) = cooked_stream(key) {
            return result.map_err(|reason| {
                diag::warn!(Audio, "audio: cooked stream rejection {key}: {reason}");
                MediaPrepareError::Decode
            });
        }
        if iwpack::selected_pack_active() {
            if !iwpack::selected_contains("audio_stream", key) {
                let _ = iwpack::selected_product("audio_stream", key); // explicit incomplete-pack miss
            }
            diag::warn!(
                Audio,
                "audio: selected iwpack is missing or has invalid stream {key}"
            );
            return Err(MediaPrepareError::Read);
        }
    }
    let result = decode();
    if iwpack::recording()
        && let Err(error) = store_stream(key, &result)
    {
        diag::warn!(Audio, "iwpack stream {key}: {error}");
    }
    result
}

pub fn prepare_loaded(sound: &crate::LoadedSoundPcm) -> Result<PcmBuffer, MediaPrepareError> {
    let decode =
        || crate::pcm::native_decode::prepare_loaded(sound).map_err(MediaPrepareError::from);
    if let Some(key) = loaded_pcm_key(sound) {
        return prepare_cooked_or_source(&key, decode);
    }
    decode()
}

fn decode_iwd_source(
    iwd: &NamespaceSoundIwd,
    ns: FamilyId,
    rel: &str,
) -> Result<PcmBuffer, MediaPrepareError> {
    let bytes = match iwd.read_sound_source(ns, rel) {
        Some(Ok(bytes)) => bytes,
        Some(Err(error)) => {
            diag::warn!(Audio, "audio: IWD read {rel} failed: {error}");
            return Err(MediaPrepareError::Read);
        }
        None => return Err(MediaPrepareError::Read),
    };
    crate::pcm::native_decode::prepare_streamed(ns, &bytes).map_err(MediaPrepareError::from)
}

pub fn prepare_streamed(
    iwd: Option<&NamespaceSoundIwd>,
    ns: FamilyId,
    dir: &str,
    name: &str,
) -> Result<PcmBuffer, MediaPrepareError> {
    let iwd = iwd.ok_or(MediaPrepareError::Read)?;
    let rel = format!("{dir}/{name}");
    let Some(key) = iwd
        .index(ns)
        .and_then(|index| index.cooked_pcm_key(&rel, ns, PCM_CONVERSION_REVISION))
    else {
        diag::warn!(
            Audio,
            "audio: streamed IWD miss {}:{rel} (typed gap)",
            ns.as_str()
        );
        return Err(MediaPrepareError::Read);
    };
    prepare_cooked_or_source(&key, || decode_iwd_source(iwd, ns, &rel))
}

#[derive(Default)]
struct StreamBake {
    decoded: usize,
    reused: usize,
    rejected: usize,
    bytes: u64,
}

impl StreamBake {
    fn one(
        &mut self,
        key: &str,
        label: &str,
        decode: impl FnOnce() -> Result<PcmBuffer, MediaPrepareError>,
        stage: &asset_transport::progress::StageHandle,
    ) -> Result<(), String> {
        if stage.is_canceled() {
            return Err("audio stream bake canceled".into());
        }
        if let Some(result) = cooked_stream(key) {
            self.reused += 1;
            if result.is_err() {
                self.rejected += 1;
            }
        } else {
            let result = decode();
            store_stream(key, &result).map_err(|error| format!("{label}: {error}"))?;
            self.decoded += 1;
            match result {
                Ok(pcm) => {
                    let bytes = (pcm.len() as u64).saturating_mul(2);
                    self.bytes += bytes;
                    stage.add_bytes(bytes);
                }
                Err(error) => {
                    self.rejected += 1;
                    diag::warn!(Audio, "iwpack: source stream {label} rejected: {error:?}");
                }
            }
        }
        stage.advance(1);
        if (self.decoded + self.reused).is_multiple_of(512) {
            diag::info!(
                Audio,
                "iwpack: stream bake {}/{} decoded/reused, {} rejected, {:.0} MiB new PCM",
                self.decoded,
                self.reused,
                self.rejected,
                self.bytes as f64 / (1 << 20) as f64
            );
        }
        Ok(())
    }
}

struct MediaInventory<'a> {
    streams: std::collections::BTreeMap<String, (FamilyId, String)>,
    loaded: std::collections::BTreeMap<String, &'a crate::LoadedSoundPcm>,
    missing: std::collections::BTreeSet<(FamilyId, String)>,
}

fn media_inventory<'a>(bank: &'a SoundCatalog, iwd: &NamespaceSoundIwd) -> MediaInventory<'a> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut streams = BTreeMap::new();
    let mut missing = BTreeSet::new();
    for (alias, sound) in bank.sounds().iter().enumerate() {
        for variant in 0..sound.aliases.len() {
            let Ok(Some(crate::BoundSoundMedia::Streamed {
                namespace,
                dir,
                name,
            })) = bank
                .bind_published_alias(alias, variant)
                .and_then(|bound| bound.media())
            else {
                continue;
            };
            let rel = format!("{dir}/{name}");
            if let Some(key) = iwd
                .index(namespace)
                .and_then(|index| index.cooked_pcm_key(&rel, namespace, PCM_CONVERSION_REVISION))
            {
                streams.entry(key).or_insert((namespace, rel));
            } else {
                missing.insert((namespace, rel.to_ascii_lowercase()));
            }
        }
    }
    let loaded: BTreeMap<_, _> = bank
        .loaded_sounds()
        .iter()
        .filter_map(|sound| loaded_pcm_key(sound).map(|key| (key, sound)))
        .collect();
    MediaInventory {
        streams,
        loaded,
        missing,
    }
}

/// Validate directory coverage before publication without faulting the PCM
/// payload pages. The actual mapped product is integrity-checked on access.
pub fn validate_cooked_media(bank: &SoundCatalog, iwd: &NamespaceSoundIwd) -> Result<(), String> {
    use asset_transport::iwpack;
    if !iwpack::selected_pack_active() {
        return Err("audio media admission requires a selected pack".into());
    }
    let inventory = media_inventory(bank, iwd);
    for key in inventory.streams.keys().chain(inventory.loaded.keys()) {
        let pcm = iwpack::selected_contains("audio_stream", key);
        let rejected = iwpack::selected_contains("audio_stream_reject", key);
        if pcm == rejected {
            return Err(format!(
                "selected iwpack has missing or ambiguous audio outcome {key}; recook required"
            ));
        }
    }
    diag::info!(
        Audio,
        "iwpack: audio coverage admitted {} streams and {} loaded products ({} source alias gaps)",
        inventory.streams.len(),
        inventory.loaded.len(),
        inventory.missing.len()
    );
    Ok(())
}

/// Bake the complete published map sound catalog before admission. Alias
/// variants, not a sampled playback sequence, define reachable IWD media.
/// External ranges and non-PCM loaded encodings are decoded here too.
pub fn cook_map_streams(
    bank: &SoundCatalog,
    iwd: &NamespaceSoundIwd,
    stage: &asset_transport::progress::StageHandle,
) -> Result<(), String> {
    if !asset_transport::iwpack::recording() {
        return Err("audio stream bake requires pack recording".into());
    }
    let MediaInventory {
        streams,
        loaded,
        missing,
    } = media_inventory(bank, iwd);
    stage.set_total((streams.len() + loaded.len()) as u64);
    diag::info!(
        Audio,
        "iwpack: baking {} IWD streams and {} loaded decode/ranges ({} source alias gaps)",
        streams.len(),
        loaded.len(),
        missing.len()
    );
    for (namespace, rel) in &missing {
        diag::warn!(
            Audio,
            "iwpack: authored stream absent {}:{rel}",
            namespace.as_str()
        );
    }

    // A single sequential decoder bounds offline scratch/PCM residency. Each
    // outcome immediately becomes an immutable product and drops heap samples.
    let mut bake = StreamBake::default();
    for (key, (namespace, rel)) in streams {
        bake.one(
            &key,
            &rel,
            || decode_iwd_source(iwd, namespace, &rel),
            stage,
        )?;
    }
    for (key, sound) in loaded {
        bake.one(
            &key,
            &sound.name,
            || crate::pcm::native_decode::prepare_loaded(sound).map_err(MediaPrepareError::from),
            stage,
        )?;
    }
    diag::info!(
        Audio,
        "iwpack: audio stream bake complete decoded={} reused={} rejected={} source_gaps={} new_pcm_mib={:.1}",
        bake.decoded,
        bake.reused,
        bake.rejected,
        missing.len(),
        bake.bytes as f64 / (1 << 20) as f64
    );
    Ok(())
}
