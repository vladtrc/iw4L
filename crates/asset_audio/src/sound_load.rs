use std::path::Path;
use std::sync::Arc;

use fastfile_iw4::{
    AssetLinkSink, AssetSink, AssetType, Ptr, ScriptStrings, ZoneStream, load_asset_at_observed,
    load_zone,
};

use crate::FamilyId;
use crate::sound_catalog::SoundCatalog;
use crate::zone_sound::{ZoneSoundOrigin, ensure_zone_sound, prefetch_zone_sound};
use asset_transport::{GamesRoot, find_runtime_zone, find_zone_file, find_zone_file_version};
use asset_transport::{ZoneMemory, open_zone_shared};

struct SoundSink {
    catalog: SoundCatalog,
    walked: usize,
    stopped_at: Option<(usize, &'static str)>,
}

impl AssetSink for SoundSink {
    fn set_script_strings(&mut self, _strings: ScriptStrings) {}

    fn load_asset(
        &mut self,
        s: &mut ZoneStream<'_>,
        index: usize,
        ty: AssetType,
        slot: Ptr,
    ) -> fastfile_iw4::Result<()> {
        self.stopped_at = Some((index, ty.name()));
        load_asset_at_observed(s, ty, slot, self)?;
        self.walked += 1;
        self.stopped_at = None;
        Ok(())
    }
}

impl AssetLinkSink for SoundSink {
    fn loaded(
        &mut self,
        s: &ZoneStream<'_>,
        ty: AssetType,
        slot: Ptr,
        insert_slot: Option<Ptr>,
    ) -> fastfile_iw4::Result<()> {
        self.catalog.loaded(s, ty, slot, insert_slot)
    }

    fn alias(&mut self, ty: AssetType, slot: Ptr, target: Ptr) -> fastfile_iw4::Result<()> {
        self.catalog.alias(ty, slot, target)
    }

    fn capture_loaded_sound(
        &mut self,
        s: &ZoneStream<'_>,
        header: Ptr,
        pcm: Ptr,
        data_len: usize,
    ) -> fastfile_iw4::Result<()> {
        self.catalog.capture_loaded_sound(s, header, pcm, data_len)
    }

    fn bind_last_loaded_to_sound_file(&mut self, file: Ptr) -> fastfile_iw4::Result<()> {
        self.catalog.bind_last_loaded_to_sound_file(file)
    }

    fn bind_streamed_sound_file(
        &mut self,
        file: Ptr,
        dir: &str,
        name: &str,
    ) -> fastfile_iw4::Result<()> {
        self.catalog.bind_streamed_sound_file(file, dir, name)
    }

    fn capture_raw_file(
        &mut self,
        name: &str,
        data: &[u8],
        zlib_compressed: bool,
    ) -> fastfile_iw4::Result<()> {
        self.catalog.ingest_rawfile(name, data, zlib_compressed);
        Ok(())
    }

    fn capture_sound(
        &mut self,
        s: &ZoneStream<'_>,
        list: Ptr,
        count: usize,
        head: Option<Ptr>,
    ) -> fastfile_iw4::Result<()> {
        self.catalog.capture_sound(s, list, count, head)
    }

    fn capture_snd_curve(&mut self, s: &ZoneStream<'_>, header: Ptr) -> fastfile_iw4::Result<()> {
        self.catalog.capture_snd_curve(s, header)
    }
}

pub fn load_sound_catalog(path: &Path) -> Result<SoundCatalog, String> {
    let image = open_zone_shared(path).map_err(|e| e.to_string())?;
    let header = image.header().map_err(|e| e.to_string())?;
    let mut memory = ZoneMemory::for_header(&header);
    let mut stream = memory.stream(&image.bytes).map_err(|e| e.to_string())?;
    let mut sink = SoundSink {
        catalog: SoundCatalog::default(),
        walked: 0,
        stopped_at: None,
    };
    sink.catalog
        .set_capture_zone(crate::ZoneOwner::from_zone_path(path));
    sink.catalog.set_capture_game(crate::FamilyId::IW4);
    load_zone(&mut stream, &mut sink).map_err(|e| {
        format!(
            "sound catalog failed after {} assets at {:?}: {e}",
            sink.walked, sink.stopped_at
        )
    })?;
    sink.catalog.resolve_curve_knots();
    sink.catalog.resolve_ent_channels();
    sink.catalog.publish();
    Ok(sink.catalog)
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SoundZoneGap {
    pub namespace: FamilyId,

    pub zone: String,
    pub reason: String,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct LoadedSoundBank {
    pub catalog: SoundCatalog,
    pub gaps: Vec<SoundZoneGap>,
}

fn namespace_of_game(game: FamilyId) -> FamilyId {
    game
}

pub(crate) fn walk_zone_sound(path: &Path) -> Result<SoundCatalog, String> {
    let game = crate::zone_game_for_path(path)
        .ok_or_else(|| format!("{} is not a readable IWff envelope", path.display()))?;
    let family =
        crate::audio_family(game).ok_or_else(|| format!("unregistered audio family {game:?}"))?;
    (family.walk)(path)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Merge {
    Override,
    Missing,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Absent {
    Skip,
    Gap,
}

struct SoundSource {
    namespace: FamilyId,
    name: &'static str,
    found: Result<std::path::PathBuf, String>,
    merge: Merge,
    absent: Absent,
}

fn sound_sources(
    games: &GamesRoot,
    map: &Path,
    profile: asset_core::RuntimeProfile,
) -> (Vec<SoundSource>, Vec<SoundSource>) {
    let runtime = |name: &'static str, merge, absent| SoundSource {
        namespace: FamilyId::IW4,
        name,
        found: find_runtime_zone(games, map, name).map(|zone| zone.path),
        merge,
        absent,
    };
    let donor = |namespace, name: &'static str, version| SoundSource {
        namespace,
        name,
        found: find_zone_file_version(games, name, version).map(|zone| zone.path),
        merge: Merge::Missing,
        absent: Absent::Skip,
    };
    let before_map = if profile == asset_core::RuntimeProfile::Campaign {
        vec![
            runtime("code_post_gfx", Merge::Override, Absent::Gap),
            runtime("localized_code_post_gfx", Merge::Override, Absent::Skip),
            runtime("common", Merge::Override, Absent::Gap),
            runtime("localized_common", Merge::Override, Absent::Skip),
            runtime("patch", Merge::Override, Absent::Skip),
        ]
    } else {
        vec![
            runtime("code_post_gfx_mp", Merge::Override, Absent::Skip),
            runtime("localized_code_post_gfx_mp", Merge::Override, Absent::Skip),
            runtime("patch_mp", Merge::Override, Absent::Skip),
            runtime("common_mp", Merge::Override, Absent::Gap),
            runtime("localized_common_mp", Merge::Override, Absent::Gap),
        ]
    };
    let after_map = crate::audio_families()
        .iter()
        .filter(|(id, _)| {
            profile == asset_core::RuntimeProfile::Multiplayer && *id != FamilyId::IW4
        })
        .flat_map(|(id, policy)| {
            let version = asset_core::families()
                .get(id)
                .expect("registered audio family metadata")
                .zone_version();
            policy
                .common_zones
                .iter()
                .map(move |&name| donor(id, name, version))
        })
        .collect();
    (before_map, after_map)
}

fn sound_bank_key(
    map: &Path,
    profile: asset_core::RuntimeProfile,
    before: &[SoundSource],
    after: &[SoundSource],
) -> String {
    let mut hash = blake3::Hasher::new();
    hash.update(b"iw4l-audio-catalog-v1");
    hash.update(format!("{profile:?}").as_bytes());
    fn path_key(hash: &mut blake3::Hasher, path: &Path) {
        hash.update(path.as_os_str().as_encoded_bytes());
        if let Ok(metadata) = path.metadata() {
            hash.update(&metadata.len().to_le_bytes());
            if let Ok(time) = metadata.modified()
                && let Ok(duration) = time.duration_since(std::time::UNIX_EPOCH)
            {
                hash.update(&duration.as_nanos().to_le_bytes());
            }
        }
    }
    path_key(&mut hash, map);
    for (phase, sources) in [(0u8, before), (1, after)] {
        hash.update(&[phase]);
        for source in sources {
            hash.update(source.namespace.as_str().as_bytes());
            hash.update(source.name.as_bytes());
            if let Ok(path) = &source.found {
                path_key(&mut hash, path);
            }
        }
    }
    hash.finalize().to_hex().to_string()
}

pub struct SoundSources {
    cooked: Option<Result<LoadedSoundBank, String>>,
    cache_key: String,
    before_map: LoadedSoundBank,
    pending_before_map: Vec<PrefetchedSoundSource>,
    after_map: Vec<PrefetchedSoundSource>,
}

struct PrefetchedSoundSource {
    source: SoundSource,
    ready: Option<(Result<Arc<SoundCatalog>, String>, ZoneSoundOrigin)>,
}

impl PrefetchedSoundSource {
    fn new(source: SoundSource) -> Self {
        let ready = source.found.as_ref().ok().and_then(|path| {
            let allow_walk = !crate::audio_family(source.namespace)
                .is_some_and(|policy| policy.common_walk_only);
            prefetch_zone_sound(path, allow_walk)
        });
        Self { source, ready }
    }
}

fn origin_label(origin: ZoneSoundOrigin) -> String {
    match origin {
        ZoneSoundOrigin::Shared(walk) => format!("{walk} walk"),
        ZoneSoundOrigin::AudioOnly => "audio-only walk".to_owned(),
    }
}

pub fn gather_sound_sources(games: &GamesRoot, map: &Path) -> SoundSources {
    gather_sound_sources_filtered(games, map, |_| true)
}

pub fn gather_sound_sources_filtered(
    games: &GamesRoot,
    map: &Path,
    enabled: impl FnMut(FamilyId) -> bool,
) -> SoundSources {
    gather_sound_sources_for_profile(games, map, asset_core::RuntimeProfile::Multiplayer, enabled)
}

pub fn gather_sound_sources_for_profile(
    games: &GamesRoot,
    map: &Path,
    profile: asset_core::RuntimeProfile,
    mut enabled: impl FnMut(FamilyId) -> bool,
) -> SoundSources {
    let (before, after) = sound_sources(games, map, profile);
    let before: Vec<_> = before
        .into_iter()
        .filter(|source| enabled(source.namespace))
        .collect();
    let after: Vec<_> = after
        .into_iter()
        .filter(|source| enabled(source.namespace))
        .collect();
    let key = sound_bank_key(map, profile, &before, &after);
    if asset_transport::iwpack::selected_pack_active() {
        let cooked = (|| {
            let bytes = asset_transport::iwpack::selected_product("audio_catalog", &key)
                .ok_or_else(|| {
                    format!(
                        "selected iwpack is missing sound catalog for {}",
                        map.display()
                    )
                })?;
            let mut bank = bincode::deserialize::<LoadedSoundBank>(&bytes)
                .map_err(|error| format!("invalid cooked sound catalog: {error}"))?;
            if !bank.catalog.cooked_indices_valid() {
                return Err("invalid cooked sound indices".into());
            }
            bank.catalog.publish();
            Ok(bank)
        })();
        return SoundSources {
            cooked: Some(cooked),
            cache_key: key,
            before_map: LoadedSoundBank::default(),
            pending_before_map: Vec::new(),
            after_map: Vec::new(),
        };
    }
    let mut before_map = LoadedSoundBank::default();
    let mut pending_before_map = Vec::new();
    for source in before {
        let source = PrefetchedSoundSource::new(source);
        // Merge the ready prefix on the worker; keep later sources in order
        // if a common capture is still pending.
        if pending_before_map.is_empty() && (source.ready.is_some() || source.source.found.is_err())
        {
            if let Some(catalog) = before_map.take_source(source) {
                before_map.catalog.absorb_unresolved((*catalog).clone());
            }
        } else {
            pending_before_map.push(source);
        }
    }
    SoundSources {
        cooked: None,
        cache_key: key,
        before_map,
        pending_before_map,
        after_map: after.into_iter().map(PrefetchedSoundSource::new).collect(),
    }
}

impl LoadedSoundBank {
    fn take_source(&mut self, prefetched: PrefetchedSoundSource) -> Option<Arc<SoundCatalog>> {
        let PrefetchedSoundSource { source, ready } = prefetched;
        let path = match &source.found {
            Ok(path) => path,
            Err(error) => {
                match source.absent {
                    Absent::Skip => diag::info!(
                        Zone,
                        "sound bank: {} {} missing ({error})",
                        source.namespace.as_str(),
                        source.name
                    ),
                    Absent::Gap => self.gap(source.namespace, source.name, error.clone()),
                }
                return None;
            }
        };
        let common_only =
            crate::audio_family(source.namespace).is_some_and(|policy| policy.common_walk_only);
        let (catalog, origin) = if let Some(ready) = ready {
            ready
        } else if common_only {
            let Some(ready) = prefetch_zone_sound(path, false) else {
                self.gap(
                    source.namespace,
                    source.name,
                    format!("{}: common sound capture not published", path.display()),
                );
                return None;
            };
            ready
        } else {
            ensure_zone_sound(path)
        };
        match catalog {
            Ok(catalog) => {
                diag::info!(
                    Zone,
                    "sound bank: {} {} from the {} — {} aliases {} loaded",
                    source.namespace.as_str(),
                    source.name,
                    origin_label(origin),
                    catalog.sounds.len(),
                    catalog.loaded.len()
                );
                Some(catalog)
            }
            Err(error) => {
                self.gap(source.namespace, source.name, error);
                None
            }
        }
    }
}

pub fn compose_sound_bank(
    sources: SoundSources,
    zone: &str,
    namespace: FamilyId,
    map: Result<SoundCatalog, String>,
) -> Result<LoadedSoundBank, String> {
    let SoundSources {
        cooked,
        cache_key,
        before_map: mut bank,
        pending_before_map,
        after_map,
    } = sources;
    if let Some(bank) = cooked {
        return bank;
    }
    // Resolve in the original merge order. Sources owned by the common walk
    // (or already being captured) are resolved here, after that walk finishes,
    // never in a gameplay frame.
    for source in pending_before_map {
        if let Some(catalog) = bank.take_source(source) {
            bank.catalog.absorb_unresolved((*catalog).clone());
        }
    }
    match map {
        Ok(map) => {
            diag::info!(
                Zone,
                "sound bank: map zone {zone} ({}) — {} rawfiles, {} aliases",
                namespace.as_str(),
                map.rawfiles.len(),
                map.sounds.len()
            );
            match namespace {
                FamilyId::IW4 => bank.catalog.absorb_unresolved(map),
                _ => bank.catalog.absorb_missing_aliases_unresolved(map),
            }
        }
        Err(error) => bank.gap(namespace, zone, error),
    }
    for source in after_map {
        let merge = source.source.merge;
        let Some(catalog) = bank.take_source(source) else {
            continue;
        };
        let catalog = (*catalog).clone();
        match merge {
            Merge::Override => bank.catalog.absorb_unresolved(catalog),
            Merge::Missing => bank.catalog.absorb_missing_aliases_unresolved(catalog),
        }
    }
    bank.catalog.finalize();
    if asset_transport::iwpack::recording() {
        match bincode::serialize(&bank) {
            Ok(bytes) => {
                if let Err(error) = asset_transport::cache_put("audio_catalog", &cache_key, &bytes)
                {
                    diag::warn!(Zone, "cooked sound catalog: {error}");
                }
            }
            Err(error) => diag::warn!(Zone, "cooked sound catalog: {error}"),
        }
    }
    for gap in &bank.gaps {
        diag::warn!(
            Zone,
            "sound bank gap: {} `{}` — {}",
            gap.namespace.as_str(),
            gap.zone,
            gap.reason
        );
    }
    Ok(bank)
}

pub fn load_mp_sound_bank(games: &GamesRoot, zone: &str) -> Result<LoadedSoundBank, String> {
    let zone_ff = find_zone_file(games, zone)?;
    let mut sources = gather_sound_sources(games, &zone_ff.path);
    if let Some(bank) = sources.cooked.take() {
        return bank;
    }
    let namespace =
        crate::zone_game_for_path(&zone_ff.path).map_or(FamilyId::IW4, namespace_of_game);
    let (map, _) = ensure_zone_sound(&zone_ff.path);
    let map = map.map(|catalog| (*catalog).clone());
    compose_sound_bank(sources, zone, namespace, map)
}

impl LoadedSoundBank {
    fn gap(&mut self, namespace: FamilyId, zone: &str, reason: String) {
        self.gaps.push(SoundZoneGap {
            namespace,
            zone: zone.to_owned(),
            reason,
        });
    }

    pub fn gap_lines(&self) -> Vec<String> {
        self.gaps
            .iter()
            .map(|g| {
                format!(
                    "sound bank gap: {} `{}` — {}",
                    g.namespace.as_str(),
                    g.zone,
                    g.reason
                )
            })
            .collect()
    }
}
