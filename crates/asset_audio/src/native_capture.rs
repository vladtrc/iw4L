//! Shared capture operations for native family adapters.
use crate::{FamilyId, SoundCatalog};

pub fn capture_loaded_edge(
    sound_file: Option<&str>,
    file_type: Option<u8>,
    file_u: Option<&str>,
    file_u_deref: Option<&str>,
    loaded_name: Option<&str>,
) -> crate::LoadedSoundEdge {
    use asset_core::{AssetEdge, AssetEdgeReason};
    match sound_file {
        None | Some("null") => AssetEdge::Absent,
        Some("following" | "insert") => {
            AssetEdge::Unresolved(AssetEdgeReason::TempFieldNotAliasable)
        }
        Some("offset") => match file_type {
            Some(2) | Some(3) => AssetEdge::Absent,
            Some(1) => {
                if loaded_name.is_some_and(|n| {
                    n.rsplit(['/', '\\'])
                        .next()
                        .unwrap_or(n)
                        .eq_ignore_ascii_case("null.wav")
                }) {
                    return AssetEdge::Absent;
                }
                match file_u {
                    Some("null") | None => AssetEdge::Absent,
                    Some("following") | Some("insert") => {
                        if loaded_name.is_some_and(|name| !name.is_empty()) {
                            AssetEdge::Unresolved(AssetEdgeReason::CatalogMiss)
                        } else {
                            AssetEdge::Unresolved(AssetEdgeReason::TempFieldNotAliasable)
                        }
                    }
                    Some("offset") => {
                        let stub =
                            file_u_deref == Some("following") || file_u_deref == Some("insert");
                        if stub && !loaded_name.is_some_and(|name| !name.is_empty()) {
                            AssetEdge::Unresolved(AssetEdgeReason::TempFieldNotAliasable)
                        } else {
                            AssetEdge::Unresolved(AssetEdgeReason::CatalogMiss)
                        }
                    }
                    _ => AssetEdge::Unresolved(AssetEdgeReason::CatalogMiss),
                }
            }
            _ => AssetEdge::Absent,
        },
        _ => AssetEdge::Absent,
    }
}

pub fn capture_pcm_bytes<'a>(data_len: usize, read: impl FnOnce() -> Option<&'a [u8]>) -> Vec<u8> {
    if data_len == 0 {
        Vec::new()
    } else {
        read().map(<[u8]>::to_vec).unwrap_or_default()
    }
}

pub fn remember_loaded_name(
    catalog: &mut SoundCatalog,
    last: &mut Option<String>,
    name: &str,
) -> bool {
    if name.is_empty() {
        catalog.capture_gaps += 1;
        *last = None;
        false
    } else {
        *last = Some(name.to_owned());
        true
    }
}

pub fn ingest_captured_aliases(
    catalog: &mut SoundCatalog,
    name: String,
    aliases: Vec<crate::CapturedAlias>,
    game: FamilyId,
) {
    if name.is_empty() {
        catalog.capture_gaps += 1;
        return;
    }
    catalog.ingest_sound(crate::CapturedSound {
        name,
        aliases,
        game,
        zone: catalog.capture_zone_for_ingest(),
    });
}

pub struct InspectedSoundFile {
    pub file_type: Option<u8>,
    pub file_exists: Option<u8>,
    pub loaded_name: Option<String>,
    pub streamed: Option<(String, String)>,
    pub file_name: Option<String>,
}
pub type SoundFileBinding = (
    Option<String>,
    Option<(String, String)>,
    Option<u8>,
    Option<u8>,
    Option<String>,
    Option<&'static str>,
    Option<&'static str>,
);
pub fn merge_sound_file_binding(
    loaded: Option<String>,
    streamed: Option<(String, String)>,
    inspected: InspectedSoundFile,
    file_u: Option<&'static str>,
    file_u_deref: Option<&'static str>,
) -> SoundFileBinding {
    let loaded = if matches!(file_u_deref, Some("following" | "insert"))
        || matches!(file_u, Some("following" | "insert"))
    {
        loaded
    } else {
        loaded.or(inspected.loaded_name)
    };
    let streamed = streamed.or(inspected.streamed);
    let file_name = loaded.clone().or(inspected.file_name).or_else(|| {
        streamed.as_ref().map(|(dir, name)| {
            if dir.is_empty() {
                name.clone()
            } else {
                format!("{dir}/{name}")
            }
        })
    });
    (
        loaded,
        streamed,
        inspected.file_type,
        inspected.file_exists,
        file_name,
        file_u,
        file_u_deref,
    )
}
pub fn capture_curve_knots<E>(
    count: usize,
    offset: usize,
    stride: usize,
    mut read: impl FnMut(usize) -> Result<f32, E>,
) -> Result<Vec<(f32, f32)>, E> {
    let mut knots = Vec::with_capacity(count);
    for i in 0..count {
        let off = offset + i * stride;
        knots.push((read(off)?, read(off + 4)?));
    }
    Ok(knots)
}

pub fn inspect_native_sound_file(
    file_type: Option<u8>,
    file_exists: Option<u8>,
    loaded: impl FnOnce() -> Option<String>,
    streamed: impl FnOnce() -> (Option<(String, String)>, Option<String>),
) -> InspectedSoundFile {
    let mut facts = InspectedSoundFile {
        file_type,
        file_exists,
        loaded_name: None,
        streamed: None,
        file_name: None,
    };
    match file_type {
        Some(1) => {
            facts.loaded_name = loaded();
            facts.file_name = facts.loaded_name.clone();
        }
        Some(2 | 3) => (facts.streamed, facts.file_name) = streamed(),
        _ => {}
    }
    facts
}

#[derive(Default)]
pub struct NativeSoundCaptureState {
    pub catalog: SoundCatalog,
    pub last_loaded_name: Option<String>,
    pub file_to_loaded: std::collections::HashMap<(u8, u32), String>,
    pub file_to_streamed: std::collections::HashMap<(u8, u32), (String, String)>,
}
impl NativeSoundCaptureState {
    pub fn for_zone(path: &std::path::Path, game: FamilyId) -> Self {
        let mut capture = Self::default();
        capture
            .catalog
            .set_capture_zone(crate::ZoneOwner::from_zone_path(path));
        capture.catalog.set_capture_game(game);
        capture
    }

    pub fn finish(mut self, resolve_iw5_metadata: bool) -> SoundCatalog {
        self.catalog.resolve_loaded_edges();
        if resolve_iw5_metadata {
            self.catalog.resolve_curve_knots();
            self.catalog.resolve_ent_channels();
        }
        self.catalog.publish();
        self.catalog
    }

    pub fn bind_loaded(&mut self, key: (u8, u32)) {
        if let Some(name) = self.last_loaded_name.clone() {
            self.file_to_loaded.insert(key, name);
        } else {
            self.catalog.capture_gaps += 1;
        }
    }

    pub fn bind_streamed(&mut self, key: (u8, u32), dir: &str, name: &str) {
        self.file_to_streamed
            .insert(key, (dir.to_owned(), name.to_owned()));
    }
}
pub fn open_sound_capture_zone(
    path: &std::path::Path,
    game: FamilyId,
    display: &str,
) -> Result<std::sync::Arc<asset_transport::ZoneImage>, String> {
    let image = asset_transport::open_zone_shared(path).map_err(|e| e.to_string())?;
    if image.game != game {
        return Err(format!(
            "load_sound_catalog_{}: {} is {:?}, not {display}",
            game.as_str(),
            path.display(),
            image.game
        ));
    }
    Ok(image)
}
#[derive(Default)]
pub struct SoundCaptureWalk {
    walked: usize,
    stopped_at: Option<(usize, &'static str)>,
}
impl SoundCaptureWalk {
    pub fn begin(&mut self, index: usize, name: &'static str) {
        self.stopped_at = Some((index, name));
    }
    pub fn end(&mut self) {
        self.walked += 1;
        self.stopped_at = None;
    }
    pub fn report(&self, game: &str, error: impl std::fmt::Display) {
        if let Some((idx, name)) = self.stopped_at {
            diag::info!(
                Zone,
                "{game} sound catalog: stopped at asset {idx} ({name}) after {} walked: {error}",
                self.walked
            );
        }
    }
}
