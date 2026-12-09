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

    #[allow(clippy::too_many_arguments)]
    pub fn ingest_loaded_pcm(
        &mut self,
        game: FamilyId,
        name: String,
        format: i32,
        rate: u32,
        bits: i32,
        channels: i32,
        samples: u32,
        block_size: u32,
        pcm_bytes: Vec<u8>,
        seek_table: Vec<u32>,
    ) {
        if !remember_loaded_name(&mut self.catalog, &mut self.last_loaded_name, &name)
            || pcm_bytes.is_empty()
        {
            return;
        }
        self.catalog.ingest_loaded(crate::LoadedSoundPcm {
            name,
            game,
            format,
            rate,
            bits,
            channels,
            samples,
            block_size,
            pcm: pcm_bytes.into(),
            zone: self.catalog.capture_zone_for_ingest(),
            seek_table,
            external_media: None,
        });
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

#[macro_export]
macro_rules! define_native_sound_capture_glue {
    (
        capture: $Capture:ident, sink: $Sink:ident, loader: $loader:ident, ff: $ff:ident,
        game: $game:literal, display: $display:literal, resolve_iw5: $resolve_iw5:expr,
        header_fn: $header_fn:ident, memory: $Memory:ident, resolve_deref: $resolve_deref:expr
    ) => {
        impl $Capture {
            pub fn for_zone(path: &std::path::Path) -> Self {
                Self {
                    common: $crate::NativeSoundCaptureState::for_zone(
                        path,
                        asset_core::FamilyId::new($game),
                    ),
                    ..Self::default()
                }
            }
            pub fn finish(self) -> $crate::SoundCatalog {
                self.common.finish($resolve_iw5)
            }
            fn capture_sound_list(
                &mut self,
                s: &$ff::ZoneStream<'_>,
                list: $ff::Ptr,
                count: usize,
                head: Option<$ff::Ptr>,
                name_off: usize,
                row_stride: usize,
            ) -> $ff::Result<()> {
                let name = name_at(s, list, name_off).unwrap_or_default();
                let Some(arr) = head else {
                    if count > 0 {
                        self.common.catalog.capture_gaps += 1;
                    }
                    return Ok(());
                };
                let aliases = (0..count)
                    .map(|i| self.capture_alias_row(s, arr.at(i * row_stride)))
                    .collect();
                $crate::ingest_captured_aliases(
                    &mut self.common.catalog,
                    name,
                    aliases,
                    asset_core::FamilyId::new($game),
                );
                Ok(())
            }
            fn resolve_sound_file_binding(
                &self,
                s: &$ff::ZoneStream<'_>,
                row: $ff::Ptr,
                sound_file_off: usize,
                union_off: usize,
                extra_loaded: impl FnOnce($ff::Ptr) -> Option<String>,
                inspect: impl FnOnce(&$ff::ZoneStream<'_>, $ff::Ptr) -> $crate::InspectedSoundFile,
            ) -> ($crate::SoundFileBinding, $crate::LoadedSoundEdge) {
                let sound_file = s.ptr_at(row, sound_file_off).ok();
                let binding = match sound_file {
                    Some($ff::ZonePtr::Offset(p)) => {
                        let file = s.resolve_alias(p);
                        let key = file_key(file);
                        let u = s.ptr_at(file, union_off).ok();
                        let loaded =
                            self.common
                                .file_to_loaded
                                .get(&key)
                                .cloned()
                                .or_else(|| match u {
                                    Some($ff::ZonePtr::Offset(q)) => extra_loaded(q),
                                    _ => None,
                                });
                        let file_u_deref = match u {
                            Some($ff::ZonePtr::Offset(q)) => offset_deref_kind(s, q),
                            _ => None,
                        };
                        $crate::merge_sound_file_binding(
                            loaded,
                            self.common.file_to_streamed.get(&key).cloned(),
                            inspect(s, file),
                            zone_ptr_kind(u),
                            file_u_deref,
                        )
                    }
                    Some($ff::ZonePtr::Null) => (None, None, None, None, None, Some("null"), None),
                    other => (None, None, Some(0), None, None, zone_ptr_kind(other), None),
                };
                let edge = $crate::capture_loaded_edge(
                    zone_ptr_kind(sound_file),
                    binding.2,
                    binding.5,
                    binding.6,
                    binding.0.as_deref(),
                );
                (binding, edge)
            }
        }
        struct $Sink {
            capture: $Capture,
            walk: $crate::SoundCaptureWalk,
        }
        impl $ff::AssetSink for $Sink {
            fn set_script_strings(&mut self, _: $ff::ScriptStrings) {}
            fn load_asset(
                &mut self,
                s: &mut $ff::ZoneStream<'_>,
                index: usize,
                ty: $ff::AssetType,
                slot: $ff::Ptr,
            ) -> $ff::Result<()> {
                self.walk.begin(index, ty.name());
                $ff::load_asset_at_observed(s, ty, slot, &mut self.capture)?;
                self.walk.end();
                Ok(())
            }
        }
        fn file_key(p: $ff::Ptr) -> (u8, u32) {
            (p.block, p.offset)
        }
        fn zone_ptr_kind(p: Option<$ff::ZonePtr>) -> Option<&'static str> {
            Some(match p? {
                $ff::ZonePtr::Null => "null",
                $ff::ZonePtr::Offset(_) => "offset",
                $ff::ZonePtr::Following => "following",
                $ff::ZonePtr::Insert => "insert",
            })
        }
        fn offset_deref_kind(s: &$ff::ZoneStream<'_>, p: $ff::Ptr) -> Option<&'static str> {
            let target = if $resolve_deref {
                s.resolve_alias(p)
            } else {
                p
            };
            zone_ptr_kind(s.u32_at(target, 0).ok().map($ff::ZonePtr::decode))
        }
        fn name_at(s: &$ff::ZoneStream<'_>, parent: $ff::Ptr, field: usize) -> Option<String> {
            match s.ptr_at(parent, field).ok()? {
                $ff::ZonePtr::Offset(q) => s
                    .cstr(s.resolve_alias(q))
                    .ok()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
                _ => None,
            }
        }
        fn inspect_loaded_union(
            s: &$ff::ZoneStream<'_>,
            file: $ff::Ptr,
            union_off: usize,
            name_off: usize,
        ) -> Option<String> {
            let Some($ff::ZonePtr::Offset(p)) = s.ptr_at(file, union_off).ok() else {
                return None;
            };
            let target = s.resolve_alias(p);
            match s.u32_at(target, 0).ok().map($ff::ZonePtr::decode) {
                Some($ff::ZonePtr::Following | $ff::ZonePtr::Insert) => None,
                _ => name_at(s, target, name_off),
            }
        }
        pub fn $loader(path: &std::path::Path) -> Result<$crate::SoundCatalog, String> {
            let image =
                $crate::open_sound_capture_zone(path, asset_core::FamilyId::new($game), $display)?;
            let header = image.$header_fn().map_err(|e| e.to_string())?;
            let mut memory = $Memory::for_header(&header);
            let mut stream = memory.stream(&image.bytes).map_err(|e| e.to_string())?;
            let mut sink = $Sink {
                capture: $Capture::for_zone(path),
                walk: Default::default(),
            };
            if let Err(e) = $ff::load_zone(&mut stream, &mut sink) {
                sink.walk.report($game, e);
            }
            Ok(sink.capture.finish())
        }
        impl $crate::NativeSoundCapture for $Capture {
            fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
                self
            }
            fn catalog_mut(&mut self) -> Option<&mut $crate::SoundCatalog> {
                Some(&mut self.common.catalog)
            }
            fn finish(self: Box<Self>) -> Result<$crate::SoundCatalog, String> {
                Ok((*self).finish())
            }
        }
    };
}
