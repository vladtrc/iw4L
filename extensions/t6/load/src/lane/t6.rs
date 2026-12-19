use crate::material::t6_techset::{
    NativeTechniqueSets, T6Draw, T6MaterialBindings, T6TechniqueSet,
};
use crate::weapons::weapon_catalog::NativeWeaponCapture;
mod camouflage;
mod common_compile;
mod destructible;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use asset_core::{FamilyId, WalkLocalMaterialIndex};
use asset_material::TextureData;
use asset_transport::ZoneImage;
use asset_transport::progress::{LoadProgress, StageId};
use assets::{
    CommonCensus, LaneStatus, LoadedWorld, MaterialPopulation, PreparedCapability, ZoneLane,
};
use ext_t6_content::capture::{T6MaterialCapture, T6NativeMaterial, native_material_definition};
use ext_t6_fastfile::{AssetType, LoadedAsset, Ptr, ZoneLoad};

struct T6ModelCapture {
    pub skel: asset_model::ModelSkel,
    pub surface_materials: Vec<Option<String>>,
    pub view: bool,
}

#[derive(Default)]
struct T6Content {
    pub path: std::path::PathBuf,
    pub models: Vec<T6ModelCapture>,
    pub materials: BTreeMap<String, T6MaterialCapture>,
    pub sound_names: BTreeSet<String>,
    pub xanims: asset_anim::XAnimBuild,
    pub note_sounds: BTreeSet<String>,
    pub hands: Option<String>,
    pub techsets: BTreeMap<String, T6TechniqueSet>,
    pub fx: Vec<crate::presentation::fx_catalog::T6FxCapture>,
    pub fx_materials: BTreeMap<String, T6MaterialCapture>,
    pub camouflages: BTreeMap<String, Vec<asset_game::WeaponCamouflage>>,
    pub impact_fx: Option<asset_game::OwnedFxImpactTable>,
    pub report: Vec<String>,
}

const COLOR_MAP_HASH: u32 = 0xa0ab_1041;
const HANDS_ZONE: &str = "faction_seals_mp.ff";
const HANDS_MODEL: &str = "c_usa_mp_seal6_longsleeve_viewhands";
const ICON_ZONES: [&str; 3] = ["code_post_gfx_mp.ff", "patch_ui_mp.ff", "ui_mp.ff"];
const MATERIAL_TEXTURE_COUNT: usize = 84;
const MATERIAL_CONSTANT_COUNT: usize = 85;
const MATERIAL_TECHNIQUE_SET: u32 = 92;
const MATERIAL_TEXTURE_TABLE: usize = 96;
const MATERIAL_CONSTANT_TABLE: usize = 100;
const MATERIAL_STATE_BITS_ENTRY: usize = 48;
const MATERIAL_STATE_BITS_TABLE: usize = 104;
const MATERIAL_STATE_BITS: u32 = 20;
const MATERIAL_TEXTURE_DEF: u32 = 16;
const MATERIAL_CONSTANT_DEF: u32 = 32;
const IMAGE_STREAMED_PART_HASH: usize = 40;
const IMAGE_STREAMED_PART_COUNT: usize = 60;
const IMAGE_NAME: usize = 72;
const IMAGE_HASH: usize = 76;
const T6_TECHNIQUE_COUNT: usize = 36;
const FX_IMPACT_ROWS: u32 = 21;
const FX_IMPACT_ENTRY: u32 = 144;
const FX_IMPACT_NONFLESH: u32 = 32;
const FX_IMPACT_FIRST_EXPLOSION_ROW: usize = 11;
const FX_ELEM_DEF: u32 = 292;
const FX_ELEM_TYPE: usize = 184;
const FX_ELEM_VEL_SAMPLES: usize = 188;
const FX_ELEM_VIS_SAMPLES: usize = 192;
const FX_ELEM_VISUALS: u32 = 196;
const FX_ELEM_CHILDREN: [usize; 3] = [224, 228, 232];
const FX_ELEM_VEL_SAMPLE: usize = 96;
const FX_ELEM_VIS_SAMPLE: usize = 48;
const FX_EFFECT_DEF_ELEMS: usize = 28;
const FX_ELEM_LAST_SPRITE: u8 = 6;
const FX_ELEM_MODEL: u8 = 7;
const FX_ELEM_SOUND: u8 = 10;
const FX_ELEM_DECAL: u8 = 11;
const FX_ELEM_RUNNER: u8 = 12;

fn schema() -> Result<&'static ext_t6_fastfile::schema::Schema, String> {
    Ok(ext_t6_fastfile::schema::compiled())
}

fn header_u32(header: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(header.get(at..at + 4)?.try_into().ok()?))
}

fn decode_ptr(raw: u32) -> Option<Ptr> {
    (raw != 0 && raw < 0xFFFF_FFFE).then(|| Ptr {
        block: ((raw - 1) >> 29) as u8,
        offset: (raw - 1) & 0x1FFF_FFFF,
    })
}

fn header_ptr(header: &[u8], at: usize) -> Option<Ptr> {
    decode_ptr(header_u32(header, at)?)
}

fn header_str<'z>(load: &'z ZoneLoad, header: &[u8], at: usize) -> Option<&'z str> {
    core::str::from_utf8(load.blocks.cstr(header_ptr(header, at)?).ok()?).ok()
}

fn asset_bytes<'z>(load: &'z ZoneLoad, header: &[u8]) -> Option<&'z [u8]> {
    load.blocks
        .bytes(header_ptr(header, 8)?, header_u32(header, 4)? as usize)
        .ok()
}

fn open_zone_reported(path: &Path, tag: &str, report: &mut Vec<String>) -> Option<ZoneLoad> {
    let image = match crate::zone::decoder::open_t6_zone(path) {
        Ok(image) => image,
        Err(error) => {
            report.push(format!("{tag}: {}: {error:?}", path.display()));
            return None;
        }
    };
    let (load, walked) = ext_t6_fastfile::load_zone(schema().ok()?, &image.bytes, |_, _| true);
    if let Err(error) = walked {
        report.push(format!("{tag}: {} walk: {error:?}", path.display()));
    }
    Some(load)
}

fn open_zone_strict(path: &Path, tag: &str) -> Result<ZoneLoad, String> {
    let image = crate::zone::decoder::open_t6_zone(path).map_err(|e| format!("{tag}: {e:?}"))?;
    let (load, walk) = ext_t6_fastfile::load_zone(schema()?, &image.bytes, |_, _| true);
    walk.map_err(|e| format!("{tag}: {e:?}"))?;
    Ok(load)
}

fn find_asset<'a>(
    zones: &[&'a ZoneLoad],
    ty: AssetType,
    mut pred: impl FnMut(&'a ZoneLoad, &'a LoadedAsset) -> bool,
) -> Option<(&'a ZoneLoad, &'a LoadedAsset)> {
    zones.iter().find_map(|&zone| {
        zone.assets
            .iter()
            .find(|asset| asset.ty == ty && pred(zone, asset))
            .map(|asset| (zone, asset))
    })
}

fn authored_image(
    name: String,
    map_type: u8,
    header: &[u8],
    width: u16,
    height: u16,
    depth: u16,
    level_count: u8,
    format: u32,
    payload: Vec<u8>,
    decoded: Option<Arc<TextureData>>,
) -> asset_material::AuthoredImage {
    asset_material::AuthoredImage {
        namespace: crate::ID,
        name: asset_core::AssetRef::Real(name),
        map_type,
        semantic: header[5],
        category: header[6],
        use_srgb_reads: false,
        width,
        height,
        depth,
        level_count,
        format,
        payload: payload.into(),
        decoded,
        common_owned: false,
        decoded_variant: None,
        decoded_by: None,
        pending_decode: None,
    }
}

// T6 hides destructible pieces bone by bone, while surface culling drops a whole
// surface on any hidden bone. A surface that also carries a shown bone (the
// Nuketown car body with its `_d` mirrors) must keep drawing, so its bones leave the mask.
fn surface_cull_safe(
    hide: xmodel_runtime::HidePartBits,
    surface_part_bits: &[[u32; 6]],
) -> xmodel_runtime::HidePartBits {
    let mut words = *hide.words();
    for bits in surface_part_bits {
        if bits.iter().zip(hide.words()).any(|(b, h)| b & !h != 0) {
            for (word, b) in words.iter_mut().zip(bits) {
                *word &= !b;
            }
        }
    }
    xmodel_runtime::HidePartBits::from_words(words)
}

fn t6_script_model_instance(
    placement: &asset_world::ScriptModelPlacement,
    scene_assets: &mut asset_world::MapXModelSceneCatalog,
    definitions: &BTreeMap<String, Arc<xmodel_runtime::DestructibleDef>>,
) -> asset_world::ScriptModelSceneInstance {
    use glam::{EulerRot, Quat, Vec3};
    let definition = definitions.get(&placement.destructible_def).cloned();
    // Some placements name an editor proxy. Use the authored model when that proxy is absent.
    let mut current_model = asset_world::MapXModelAssetKey(placement.model.clone());
    if let Some(def) = &definition
        && scene_assets.get(&current_model).is_none()
    {
        let model = asset_world::MapXModelAssetKey(def.model.clone());
        if matches!(
            scene_assets.get(&model),
            Some(asset_world::MapXModelSceneAsset::Captured { .. })
        ) {
            current_model = model;
        }
    }
    if scene_assets.get(&current_model).is_none() {
        scene_assets.insert(
            current_model.clone(),
            asset_world::MapXModelSceneAsset::Unavailable {
                reason: "T6 script model XModel is not in the map zone".to_owned(),
            },
        );
    }
    let mut dobj_state =
        xmodel_runtime::DObjSemanticState::bind_pose(current_model.0.clone(), 1, 1);
    if let Some(def) = &definition
        && current_model.0 == def.model
        && let Some(asset_world::MapXModelSceneAsset::Captured { family, skel }) =
            scene_assets.get(&current_model)
        && *family == crate::ID
    {
        let health: Vec<_> = def.pieces.iter().map(|piece| piece.health as i16).collect();
        dobj_state.hide_part_bits = surface_cull_safe(
            def.hide_parts(&health, &skel.bone_names),
            &skel.surface_part_bits,
        );
    }
    let [pitch, yaw, roll] = placement.angles.map(f32::to_radians);
    asset_world::ScriptModelSceneInstance {
        world: asset_core::atlas::WorldId(0),
        id: placement.id,
        dobj_state,
        current_model,
        transform: asset_world::ModelTransform {
            translation: Vec3::from_array(placement.origin),
            rotation: Quat::from_euler(EulerRot::ZYX, yaw, pitch, roll),
            scale: Vec3::ONE,
        },
        lighting_origin: placement.lighting_origin.unwrap_or(placement.origin),
        metadata: asset_world::ScriptModelMetadata {
            gameobject: placement.gameobject.clone(),
            targetname: placement.targetname.clone(),
            script_noteworthy: placement.script_noteworthy.clone(),
            destructible_type: placement.destructible_type.clone(),
            destructible_def: placement.destructible_def.clone(),
            destructible: definition,
            target: placement.target.clone(),
            script_exploder: placement.script_exploder.clone(),
            brush_link: placement.brush_link.clone(),
            script_accumulate: placement.script_accumulate,
            script_threshold: placement.script_threshold,
            script_destructable_area: placement.script_destructable_area.clone(),
            script_fxid: placement.script_fxid.clone(),
        },
    }
}

fn melee_model(load: &ZoneLoad) -> Option<String> {
    use ext_t6_fastfile::weapon::{WeaponView, def, weap_anim};
    let weapon = load
        .assets
        .iter()
        .filter_map(|asset| WeaponView::new(load, asset))
        .find(|w| w.name() == Some(crate::weapons::weapon_t6::MELEE_WEAPON))?;
    weapon
        .xanim(weap_anim::MELEE as u32)
        .filter(|s| !s.is_empty())?;
    Some(crate::weapons::weapon_catalog::captured::t6_model_name(
        weapon.def_asset_array_name(def::GUN_XMODEL, 0)?,
    ))
}

fn xanim_notes<'z>(load: &'z ZoneLoad, header: &[u8]) -> Vec<&'z str> {
    let count = u32::from(header.get(34).copied().unwrap_or(0));
    let Some(notify) = header_u32(header, 96).and_then(decode_ptr) else {
        return Vec::new();
    };
    (0..count)
        .filter_map(|i| {
            let id = load.blocks.bytes(notify.at(8 * i), 2).ok()?;
            load.script_string(u16::from_le_bytes([id[0], id[1]]))
        })
        .collect()
}

fn capture_wanted_xanims(
    load: &ZoneLoad,
    others: &[ZoneLoad],
    prefix: &str,
    wanted: &mut BTreeSet<String>,
    xanims: &mut asset_anim::XAnimBuild,
    mut on_captured: impl FnMut(&ZoneLoad, &LoadedAsset),
) -> usize {
    let mut captured = 0;
    for load in std::iter::once(load).chain(others) {
        for asset in &load.assets {
            if asset.ty == AssetType::XAnimParts
                && header_str(load, &asset.header, 0)
                    .is_some_and(|name| wanted.remove(&name.to_ascii_lowercase()))
                && crate::anim::capture::capture(xanims, crate::ID, prefix, load, asset)
            {
                captured += 1;
                on_captured(load, asset);
            }
        }
    }
    captured
}

fn capture_xanims(load: &ZoneLoad, others: &[ZoneLoad], content: &mut T6Content) {
    use crate::weapons::weapon_catalog::captured::{
        XANIM_PREFIX, t6_attachment_xanim_names, t6_weapon_xanim_names,
    };
    let mut wanted = BTreeSet::new();
    for weapon in load
        .assets
        .iter()
        .filter_map(|a| ext_t6_fastfile::weapon::WeaponView::new(load, a))
        .filter(|w| w.name().is_some())
    {
        wanted.extend(t6_weapon_xanim_names(weapon));
        wanted.extend(t6_attachment_xanim_names(weapon));
    }
    let total = wanted.len();
    let note_sounds = &mut content.note_sounds;
    let captured = capture_wanted_xanims(
        load,
        others,
        XANIM_PREFIX,
        &mut wanted,
        &mut content.xanims,
        |l, a| {
            note_sounds.extend(
                xanim_notes(l, &a.header)
                    .into_iter()
                    .filter_map(|n| {
                        asset_game::parse_prefixed_notetrack(n, asset_game::T5_NOTE_SOUND_PREFIX)
                    })
                    .map(str::to_owned),
            );
        },
    );
    content.report.push(format!(
        "t6 xanims: {captured} of {total} weapon animations captured; {} notetrack sounds",
        content.note_sounds.len()
    ));
}

fn capture_player_animation(
    load: &ZoneLoad,
    others: &[ZoneLoad],
    xanims: &mut asset_anim::XAnimBuild,
    report: &mut Vec<String>,
) -> asset_anim::PlayerAnimSources {
    const PATHS: [&str; 3] = [
        asset_anim::MULTIPLAYER_ANIMTREE_PATH,
        asset_anim::PLAYERANIM_SCRIPT_PATH,
        asset_anim::PLAYERANIM_TYPES_PATH,
    ];
    let mut sources = asset_anim::PlayerAnimSources::default();
    for load in std::iter::once(load).chain(others) {
        for asset in load.assets.iter().filter(|a| a.ty == AssetType::RawFile) {
            let Some(name) = header_str(load, &asset.header, 0).filter(|n| PATHS.contains(n))
            else {
                continue;
            };
            match asset_bytes(load, &asset.header) {
                Some(data) => sources.capture(crate::ID, name, data, false),
                None => report.push(format!(
                    "T6 character animation source {name}: invalid raw file"
                )),
            }
        }
    }
    sources.compile();
    report.push(sources.compile_report_line());
    report.push(sources.parse_report_line());
    let mut wanted: BTreeSet<_> = sources
        .compiled()
        .and_then(|tree| tree.as_ref().ok())
        .into_iter()
        .flat_map(|tree| tree.nodes())
        .filter(|node| node.child_count == 0)
        .map(|node| node.name.clone())
        .collect();
    let total = wanted.len();
    let captured = capture_wanted_xanims(load, others, "", &mut wanted, xanims, |_, _| {});
    report.push(format!(
        "T6 character animations: {captured} of {total} clips captured"
    ));
    sources
}

fn prepare_sound_capture<'a>(
    path: &'a Path,
    load: &'a ZoneLoad,
    claim: Option<asset_audio::ZoneSoundCapture>,
) -> impl FnOnce(&mut T6Content) + 'a {
    let mut names: BTreeSet<String> = crate::weapons::weapon_t6::T6_EQUIPMENT_SOUNDS
        .iter()
        .map(|&name| name.to_owned())
        .collect();
    for weapon in load
        .assets
        .iter()
        .filter_map(|a| ext_t6_fastfile::weapon::WeaponView::new(load, a))
        .filter(|w| w.name().is_some())
    {
        names.extend(crate::weapons::weapon_catalog::captured::t6_weapon_sound_names(weapon));
        names.extend(crate::weapons::weapon_catalog::captured::t6_attachment_sound_names(weapon));
    }
    let (banks, mut report) = crate::sound::t6_sound_banks(path);
    let foley = foley_zone(path, &mut report);
    let code = open_zone_reported(
        &path.with_file_name("code_post_gfx_mp.ff"),
        "t6 sound source",
        &mut report,
    );
    move |content| {
        names.extend(content.note_sounds.iter().cloned());
        let loads: Vec<&ZoneLoad> = std::iter::once(load).chain(&foley).chain(&code).collect();
        names.extend(
            crate::sound::t6_sound_names(&loads)
                .into_iter()
                .filter(|name| name.starts_with("mus_") || name.starts_with("uin_")),
        );
        let (catalog, filled, gaps) =
            crate::sound::capture_t6_sounds(path, &loads, &banks, names.iter().map(String::as_str));
        report.push(format!(
            "t6 sounds: {} of {} weapon aliases read (+{} secondary layers, {} audio assets) from {} sound banks; {} gaps",
            filled.iter().filter(|name| names.contains(*name)).count(),
            names.len(),
            filled.iter().filter(|name| !names.contains(*name)).count(),
            catalog.loaded_sounds().len(),
            banks.len(),
            gaps.len()
        ));
        report.extend(gaps.into_iter().take(32));
        if let Some(mut capture) = claim {
            capture
                .native_mut::<crate::sound::policy::T6SoundCapture>()
                .expect("T6 sound capture")
                .catalog = Some(catalog);
            capture.deposit(Ok(()));
        } else {
            report.push("t6 sounds: common_mp sound source already claimed".to_owned());
        }
        content.sound_names = filled.into_iter().collect();
        content.report.extend(report);
    }
}

fn foley_zone(common: &Path, report: &mut Vec<String>) -> Option<ZoneLoad> {
    let dir = common.parent()?;
    let smallest = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| {
            let n = e.file_name();
            let s = n.to_string_lossy();
            s.starts_with("mp_") && s.ends_with(".ff")
        })
        .filter_map(|e| Some((e.metadata().ok()?.len(), e.path())))
        .min()
        .map(|(_, path)| path);
    let Some(path) = smallest else {
        report.push(format!(
            "t6 sounds: no map zone in {} for weapon foley",
            dir.display()
        ));
        return None;
    };
    let load = open_zone_reported(&path, "t6 sounds", report)?;
    report.push(format!("t6 sounds: weapon foley from {}", path.display()));
    Some(load)
}

pub struct T6Lane;

impl T6Lane {
    pub const GAME: FamilyId = crate::ID;
    pub const CAPABILITIES: &'static [(PreparedCapability, LaneStatus)] = &[
        (PreparedCapability::Envelope, LaneStatus::SupportedPopulated),
        (
            PreparedCapability::PreparedWorld,
            LaneStatus::MissingDecoder,
        ),
        (
            PreparedCapability::CollisionSpawns,
            LaneStatus::MissingDecoder,
        ),
        (
            PreparedCapability::WeaponCatalog,
            LaneStatus::SupportedPopulated,
        ),
        (
            PreparedCapability::BodySkeleton,
            LaneStatus::SupportedPopulated,
        ),
        (
            PreparedCapability::PlayableFfa,
            LaneStatus::UnsupportedByRuntimeProfile,
        ),
    ];
}

fn open_ipaks(zone: &Path, report: &mut Vec<String>) -> Vec<crate::zone::ipak::IPak> {
    let Some(dir) = zone.parent() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        report.push(format!("t6 content: cannot read {}", dir.display()));
        return Vec::new();
    };
    let mut paths: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("ipak"))
        })
        .collect();
    paths.sort();
    paths
        .iter()
        .filter_map(|path| match crate::zone::ipak::IPak::open(path) {
            Ok(ipak) => Some(ipak),
            Err(error) => {
                report.push(format!("t6 content: {error}"));
                None
            }
        })
        .collect()
}

fn t6_sampler_state(state: u8) -> u8 {
    (state & !0b111) | (state & 0b111).min(2)
}

/// CAC needs to validate that native textures exist and can be decoded, not
/// retain their pixel storage. The same decoder supplies that evidence.
#[derive(Default)]
struct DecodedTextures {
    rows: BTreeMap<String, Arc<TextureData>>,
    metadata_only: bool,
}

impl std::ops::Deref for DecodedTextures {
    type Target = BTreeMap<String, Arc<TextureData>>;
    fn deref(&self) -> &Self::Target {
        &self.rows
    }
}

impl std::ops::DerefMut for DecodedTextures {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.rows
    }
}

impl DecodedTextures {
    fn decode(
        &self,
        load: &ZoneLoad,
        image: &LoadedAsset,
        ipaks: &[crate::zone::ipak::IPak],
    ) -> Result<TextureData, String> {
        let mut texture = decode_map_image_with_tail(load, image, ipaks, true)?;
        if self.metadata_only {
            texture.data = None;
        }
        Ok(texture)
    }
}

fn read_technique_set(load: &ZoneLoad, header: &[u8]) -> Option<T6TechniqueSet> {
    use crate::material::t6_techset::{T6Argument, T6Pass, T6Technique, argument_type};
    let blocks = &load.blocks;
    let u16_le = |b: &[u8], at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
    let shader = |ptr: Option<Ptr>| -> Option<(String, Vec<u8>)> {
        let h = blocks.bytes(ptr?, 16).ok()?;
        let program = decode_ptr(header_u32(h, 8)?)?;
        let size = header_u32(h, 12)? as usize;
        Some((
            header_str(load, h, 0).unwrap_or("").to_owned(),
            blocks.bytes(program, size).ok()?.to_vec(),
        ))
    };
    let techniques = (0..T6_TECHNIQUE_COUNT)
        .map(|index| {
            let technique = decode_ptr(header_u32(header, 8 + 4 * index)?)?;
            let head = blocks.bytes(technique, 8).ok()?;
            let (flags, pass_count) = (u16_le(head, 4), u16_le(head, 6));
            let passes = (0..u32::from(pass_count))
                .map(|p| {
                    let pass = blocks.bytes(technique.at(8 + 24 * p), 24).ok()?;
                    let (vertex_name, vertex) = shader(decode_ptr(header_u32(pass, 4)?))?;
                    let (pixel_name, pixel) = shader(decode_ptr(header_u32(pass, 8)?))?;
                    let count = u32::from(pass[12]) + u32::from(pass[13]) + u32::from(pass[14]);
                    let table = decode_ptr(header_u32(pass, 20)?);
                    let arguments = (0..count)
                        .filter_map(|a| {
                            let raw = blocks.bytes(table?.at(12 * a), 12).ok()?;
                            let (kind, def) = (u16_le(raw, 0), header_u32(raw, 8)?);
                            let literal = matches!(
                                kind,
                                argument_type::LITERAL_VERTEX_CONST
                                    | argument_type::LITERAL_PIXEL_CONST
                            )
                            .then(|| {
                                let w = blocks.bytes(decode_ptr(def)?, 16).ok()?;
                                Some(core::array::from_fn(|i| header_u32(w, 4 * i).unwrap_or(0)))
                            })
                            .flatten();
                            Some(T6Argument {
                                kind,
                                offset: u16_le(raw, 2),
                                size: raw[4],
                                buffer: u16_le(raw, 6),
                                def,
                                literal,
                            })
                        })
                        .collect();
                    let layer_routing = match decode_ptr(header_u32(pass, 0)?) {
                        Some(decl) => {
                            let decl = blocks.bytes(decl, 36).ok()?;
                            decl[4..]
                                .as_chunks::<2>()
                                .0
                                .iter()
                                .take(usize::from(decl[0]))
                                .copied()
                                .filter(|[source, _]| (6..=9).contains(source))
                                .collect()
                        }
                        None => Vec::new(),
                    };
                    Some(T6Pass {
                        vertex_name,
                        vertex,
                        pixel_name,
                        pixel,
                        custom_sampler_flags: pass[15],
                        arguments,
                        layer_routing,
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            Some(T6Technique {
                flags,
                passes,
                reads_float_z: Default::default(),
            })
        })
        .collect();
    Some(T6TechniqueSet {
        name: header_str(load, header, 0)?
            .trim_start_matches(',')
            .to_owned(),
        world_vert_format: header[4],
        techniques,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ColourMapAlpha {
    Mask,
    Gloss,
}

fn resolve_material<'a>(
    load: &'a ZoneLoad,
    zones: &[&'a ZoneLoad],
    material: &'a LoadedAsset,
) -> Result<(&'a ZoneLoad, &'a LoadedAsset), String> {
    let raw_name = header_str(load, &material.header, 0).ok_or("T6 material name missing")?;
    let Some(name) = raw_name.strip_prefix(',') else {
        return Ok((load, material));
    };
    find_asset(zones, AssetType::Material, |z, a| {
        header_str(z, &a.header, 0) == Some(name)
    })
    .ok_or_else(|| format!("T6 material {name}: definition missing"))
}

struct T6MaterialHeader<'a> {
    material: &'a LoadedAsset,
    technique_set: String,
    state: crate::material::t6_techset::T6MaterialState,
}

fn capture_material_header<'a>(
    load: &ZoneLoad,
    zones: &[&ZoneLoad],
    address: Option<Ptr>,
    material: &'a LoadedAsset,
    techsets: &mut BTreeMap<String, T6TechniqueSet>,
    report: &mut Vec<String>,
) -> Option<T6MaterialHeader<'a>> {
    let techset = material
        .field(MATERIAL_TECHNIQUE_SET)
        .map(|index| &load.assets[index])
        .or_else(|| load.asset_at(address?.at(MATERIAL_TECHNIQUE_SET)))?;
    let technique_set = header_str(load, &techset.header, 0)?
        .trim_start_matches(',')
        .to_owned();
    if !techsets.contains_key(&technique_set) {
        let defined = |set: &T6TechniqueSet| set.techniques.iter().any(Option::is_some);
        let read = read_technique_set(load, &techset.header)
            .filter(defined)
            .or_else(|| {
                zones.iter().find_map(|zone| {
                    zone.assets
                        .iter()
                        .filter(|a| {
                            a.ty == AssetType::TechniqueSet
                                && header_str(zone, &a.header, 0)
                                    .is_some_and(|n| n.trim_start_matches(',') == technique_set)
                        })
                        .filter_map(|a| read_technique_set(zone, &a.header))
                        .find(defined)
                })
            });
        match read {
            Some(set) => {
                techsets.insert(technique_set.clone(), set);
            }
            None => {
                report.push(format!(
                    "t6 native: {technique_set}: technique set unreadable"
                ));
                return None;
            }
        }
    }
    let header = &material.header;
    let entries = header
        .get(MATERIAL_STATE_BITS_ENTRY..MATERIAL_STATE_BITS_ENTRY + 36)?
        .try_into()
        .ok()?;
    let count = usize::from(*header.get(86)?);
    let mut rows = Vec::with_capacity(count);
    if count > 0 {
        let table = decode_ptr(header_u32(header, MATERIAL_STATE_BITS_TABLE)?)?;
        for row in 0..count {
            let bytes = load
                .blocks
                .bytes(table.at(u32::try_from(row).ok()? * MATERIAL_STATE_BITS), 8)
                .ok()?;
            rows.push([header_u32(bytes, 0)?, header_u32(bytes, 4)?]);
        }
    }
    Some(T6MaterialHeader {
        material,
        technique_set,
        state: crate::material::t6_techset::T6MaterialState { entries, rows },
    })
}

impl T6MaterialHeader<'_> {
    fn decode(
        self,
        load: &ZoneLoad,
        zones: &[&ZoneLoad],
        colour_alpha: ColourMapAlpha,
        ipaks: &[crate::zone::ipak::IPak],
        decoded: &mut DecodedTextures,
        report: &mut Vec<String>,
    ) -> Option<T6NativeMaterial> {
        let Self {
            material,
            technique_set,
            state,
        } = self;
        let header = &material.header;
        let opaque = colour_alpha == ColourMapAlpha::Mask
            && state
                .first_bits(crate::material::t6_techset::T6_TECHNIQUE_LIT)
                .is_some_and(|bits| {
                    asset_material::MaterialDrawMode::from_state_bits([bits[0], 0])
                        == asset_material::MaterialDrawMode::Opaque
                });
        let count = u32::from(*header.get(MATERIAL_TEXTURE_COUNT)?);
        let table = decode_ptr(header_u32(header, MATERIAL_TEXTURE_TABLE)?);
        let mut textures = Vec::new();
        for index in 0..count {
            let def = table?.at(index * MATERIAL_TEXTURE_DEF);
            let Ok(bytes) = load.blocks.bytes(def, MATERIAL_TEXTURE_DEF as usize) else {
                continue;
            };
            let (name_hash, sampler_state, semantic) = (header_u32(bytes, 0)?, bytes[6], bytes[7]);
            let Some(image) = load.asset_in(material, def.at(12)) else {
                continue;
            };
            let wanted = header_str(load, &image.header, IMAGE_NAME)
                .unwrap_or("")
                .trim_start_matches(',');
            let (image_load, image) = if image.header[4] != 0 {
                (load, image)
            } else {
                find_asset(zones, AssetType::Image, |z, c| {
                    c.header[4] != 0
                        && header_str(z, &c.header, IMAGE_NAME)
                            .is_some_and(|n| n.trim_start_matches(',') == wanted)
                })
                .unwrap_or((load, image))
            };
            let image_name = header_str(image_load, &image.header, IMAGE_NAME)
                .unwrap_or("")
                .to_owned();
            let texels = match decoded.get(&image_name) {
                Some(texels) => texels.clone(),
                None => match decoded.decode(image_load, image, ipaks) {
                    Ok(texels) => {
                        let texels = Arc::new(texels);
                        decoded.insert(image_name.clone(), texels.clone());
                        texels
                    }
                    Err(error) => {
                        report.push(format!("T6 material image {image_name}: {error}"));
                        continue;
                    }
                },
            };
            let (image_name, texels) = if opaque && name_hash == COLOR_MAP_HASH {
                let name = format!("{image_name}$opaque");
                let texels = decoded
                    .entry(name.clone())
                    .or_insert_with(|| Arc::new(asset_material::with_opaque_alpha(&texels)))
                    .clone();
                (name, texels)
            } else {
                (image_name, texels)
            };
            textures.push(crate::material::t6_techset::T6Texture {
                name_hash,
                sampler_state: t6_sampler_state(sampler_state),
                semantic,
                image: image_name,
                texels,
            });
        }
        let constant_count = u32::from(*header.get(MATERIAL_CONSTANT_COUNT)?);
        let constant_table = decode_ptr(header_u32(header, MATERIAL_CONSTANT_TABLE)?);
        let constants = (0..constant_count)
            .filter_map(|index| {
                let bytes = load
                    .blocks
                    .bytes(
                        constant_table?.at(index * MATERIAL_CONSTANT_DEF),
                        MATERIAL_CONSTANT_DEF as usize,
                    )
                    .ok()?;
                Some(asset_material::MaterialConstant {
                    name_hash: header_u32(bytes, 0)?,
                    name: bytes[4..16].try_into().ok()?,
                    literal: core::array::from_fn(|i| {
                        f32::from_bits(header_u32(bytes, 16 + 4 * i).unwrap_or(0))
                    }),
                })
            })
            .collect();
        Some(T6NativeMaterial {
            header: material.header.clone(),
            technique_set,
            textures,
            constants,
            state,
        })
    }
}

fn capture_native_material(
    load: &ZoneLoad,
    zones: &[&ZoneLoad],
    address: Option<Ptr>,
    material: &LoadedAsset,
    colour_alpha: ColourMapAlpha,
    ipaks: &[crate::zone::ipak::IPak],
    techsets: &mut BTreeMap<String, T6TechniqueSet>,
    decoded: &mut DecodedTextures,
    report: &mut Vec<String>,
) -> Option<T6NativeMaterial> {
    capture_material_header(load, zones, address, material, techsets, report)
        .and_then(|h| h.decode(load, zones, colour_alpha, ipaks, decoded, report))
}

fn link_native_material(
    path: &Path,
    name: &str,
    material: &LoadedAsset,
    native: T6NativeMaterial,
    is_sky: bool,
    linked: &mut BTreeSet<String>,
    techsets: &BTreeMap<String, T6TechniqueSet>,
    materials: &mut asset_material::MaterialCatalog,
    report: &mut Vec<String>,
) -> Result<(usize, u8), String> {
    let set = &techsets[&native.technique_set];
    // Every material in this walk uses the same Lit graph for a given set.
    if linked.insert(native.technique_set) {
        materials.link_t6_technique_set(set, T6Draw::Lit, report);
    }
    let seed = materials.link_material(native_material_definition(
        path,
        name,
        &material.header,
        &set.name,
        is_sky,
    )?);
    let row = T6MaterialBindings {
        textures: &native.textures,
        constants: native.constants,
        state: &native.state,
    }
    .link(materials, seed, name, set, T6Draw::Lit, report)
    .map_err(|e| format!("T6 material link failed: {e:?}"))?;
    Ok((row, set.world_vert_format))
}

fn read_streamed_image(
    load: &ZoneLoad,
    image: &LoadedAsset,
    ipaks: &[crate::zone::ipak::IPak],
) -> Result<(String, Vec<u8>), String> {
    let name = header_str(load, &image.header, IMAGE_NAME)
        .ok_or("image without a name")?
        .to_owned();
    if image
        .header
        .get(IMAGE_STREAMED_PART_COUNT)
        .copied()
        .unwrap_or(0)
        == 0
    {
        return Err(format!("{name}: not streamed"));
    }
    let hash = header_u32(&image.header, IMAGE_HASH).ok_or("short image")?;
    let part = header_u32(&image.header, IMAGE_STREAMED_PART_HASH).ok_or("short image")?;
    let bytes = ipaks
        .iter()
        .find_map(|ipak| ipak.read(hash, part))
        .ok_or_else(|| format!("{name}: in no image package"))??;
    Ok((name, bytes))
}

fn decode_map_image(
    load: &ZoneLoad,
    asset: &LoadedAsset,
    ipaks: &[crate::zone::ipak::IPak],
) -> Result<TextureData, String> {
    decode_map_image_with_tail(load, asset, ipaks, false)
}

fn decode_map_image_with_tail(
    load: &ZoneLoad,
    asset: &LoadedAsset,
    ipaks: &[crate::zone::ipak::IPak],
    tail_stream: bool,
) -> Result<TextureData, String> {
    use wgpu_types::{Extent3d, TextureDimension, TextureFormat};
    if asset.header[IMAGE_STREAMED_PART_COUNT] != 0 {
        if asset.header[4] == 5 {
            let (_, bytes) = read_streamed_image(load, asset, ipaks)?;
            return asset_material::decode_iwi_cubemap_native(&bytes, false);
        }
        let hash = header_u32(&asset.header, IMAGE_HASH).ok_or("short image")?;
        let part = header_u32(&asset.header, IMAGE_STREAMED_PART_HASH).ok_or("short image")?;
        let name = header_str(load, &asset.header, IMAGE_NAME).ok_or("image without a name")?;
        let cache_key = format!(
            "t6-00000003-{hash:08x}-{part:08x}-{:016x}",
            asset_material::fnv1a64(name.as_bytes())
        );
        return asset_material::load_or_decode_iwi_texture_native(
            &cache_key,
            2,
            false,
            tail_stream,
            || read_streamed_image(load, asset, ipaks).map(|(_, bytes)| bytes),
        );
    }
    let source = asset
        .image_data
        .as_ref()
        .ok_or("T6 image has no pixel definition")?;
    let half = |at| u16::from_le_bytes(asset.header[at..at + 2].try_into().unwrap());
    let (width, height, depth) = (half(20), half(22), half(24));
    let name = header_str(load, &asset.header, IMAGE_NAME).unwrap_or("");
    if asset.header[4] == 5 {
        let format = match source.format {
            71 => u32::from_le_bytes(*b"DXT1"),
            77 => u32::from_le_bytes(*b"DXT5"),
            other => return Err(format!("T6 cubemap {name}: unsupported format {other}")),
        };
        return asset_material::decode_reflection_probe_cubemap(&authored_image(
            name.to_owned(),
            5,
            &asset.header,
            width,
            height,
            depth,
            source.level_count,
            format,
            source.payload.clone(),
            None,
        ));
    }
    if source.level_count != 1 || depth != 1 || width == 0 || height == 0 {
        return Err(format!("T6 image {name}: unsupported dimensions/mips"));
    }
    let data = match source.format {
        28 => source.payload.clone(),
        65 => source.payload.iter().flat_map(|&a| [0, 0, 0, a]).collect(),
        other => return Err(format!("T6 image {name}: unsupported format {other}")),
    };
    if data.len() != usize::from(width) * usize::from(height) * 4 {
        return Err(format!("T6 image {name}: pixel count mismatch"));
    }
    let mut image = TextureData::new(
        Extent3d {
            width: u32::from(width),
            height: u32::from(height),
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8Unorm,
        false,
    );
    image.sampler = Some(asset_material::linear_sampler());
    Ok(image)
}

fn capture_weapon_icons(
    common: &Path,
    loads: &[&ZoneLoad],
    ipaks: &[crate::zone::ipak::IPak],
    report: &mut Vec<String>,
) -> Vec<(String, asset_material::ZoneUiImage)> {
    use ext_t6_fastfile::weapon::{WeaponView, def, unique, variant};
    let mut wanted = BTreeSet::new();
    for load in loads {
        for asset in &load.assets {
            if let Some(weapon) = WeaponView::new(load, asset) {
                wanted.extend(
                    weapon
                        .attachment_uniques()
                        .filter_map(|u| u.asset_field_name(unique::OVERLAY_MATERIAL))
                        .chain(weapon.variant_asset_name(variant::OVERLAY_MATERIAL))
                        .map(str::to_ascii_lowercase),
                );
                for slot in [def::RETICLE_CENTER, def::RETICLE_SIDE, def::HUD_ICON] {
                    if let Some(name) = weapon.def_loaded_asset_name(slot) {
                        wanted.insert(
                            crate::weapons::weapon_catalog::captured::t6_model_name(name)
                                .to_ascii_lowercase(),
                        );
                    }
                }
            }
            if let Some(table) = crate::weapons::weapon_t6::capture_t6_string_table(load, asset) {
                let attachments = table.name.eq_ignore_ascii_case("mp/attachmentTable.csv");
                if attachments || asset_game::is_stats_table_name(&table.name) {
                    for row in 0..table.rows {
                        let cell = |col| {
                            table
                                .cells
                                .get(row * table.columns + col)
                                .map_or("", String::as_str)
                        };
                        if (attachments || cell(2).starts_with("weapon_")) && !cell(6).is_empty() {
                            wanted.insert(cell(6).to_ascii_lowercase());
                        }
                    }
                }
            }
        }
    }
    let extra: Vec<_> = ICON_ZONES
        .iter()
        .filter_map(|name| open_zone_reported(&common.with_file_name(name), "t6 icons", report))
        .collect();
    let (mut icons, mut failed) = (Vec::new(), Vec::new());
    let all: Vec<&ZoneLoad> = loads.iter().copied().chain(&extra).collect();
    for &load in &all {
        for asset in load.assets.iter().filter(|a| a.ty == AssetType::Material) {
            let Some(name) = header_str(load, &asset.header, 0).map(str::to_ascii_lowercase) else {
                continue;
            };
            let presentation = name.starts_with("loadscreen_mp_")
                || name.starts_with("faction_")
                || (name.starts_with("menu_mp_") && name.ends_with("_map_select_final"));
            if !wanted.remove(&name) && !presentation {
                continue;
            }
            match capture_icon(load, asset, &all, ipaks) {
                Ok(iwi) => icons.push((
                    name,
                    asset_material::ZoneUiImage {
                        iwi,
                        state: capture_ui_state(load, asset),
                    },
                )),
                Err(error) => failed.push(format!("{name}: {error}")),
            }
        }
    }
    for &load in &all {
        for asset in load.assets.iter().filter(|a| a.ty == AssetType::Image) {
            let Some(name) = header_str(load, &asset.header, IMAGE_NAME)
                .map(str::to_ascii_lowercase)
                .filter(|name| wanted.contains(name))
            else {
                continue;
            };
            match read_streamed_image(load, asset, ipaks).and_then(|(_, b)| checked_iwi(b)) {
                Ok(iwi) => {
                    wanted.remove(&name);
                    icons.push((name, asset_material::ZoneUiImage { iwi, state: None }));
                }
                Err(error) => failed.push(format!("{name}: {error}")),
            }
        }
    }
    report.push(format!(
        "t6 icons: {} UI images decoded; {} failed {failed:?}; {} in no zone read {wanted:?}",
        icons.len(),
        failed.len(),
        wanted.len()
    ));
    icons
}

fn capture_ui_state(
    load: &ZoneLoad,
    material: &LoadedAsset,
) -> Option<asset_material::runtime::CompiledPassState> {
    let header = &material.header;
    let row = *header.get(MATERIAL_STATE_BITS_ENTRY + 2)?;
    if row == u8::MAX || row >= *header.get(86)? {
        return None;
    }
    let table = decode_ptr(header_u32(header, MATERIAL_STATE_BITS_TABLE)?)?;
    let bytes = load
        .blocks
        .bytes(table.at(u32::from(row) * MATERIAL_STATE_BITS), 8)
        .ok()?;
    let state = asset_material::compile_material_state(
        FamilyId::new("t6"),
        [header_u32(bytes, 0)?, header_u32(bytes, 4)?],
    )
    .ok()?;
    state.unsupported_host_fields().is_none().then_some(state)
}

fn capture_icon(
    load: &ZoneLoad,
    material: &LoadedAsset,
    zones: &[&ZoneLoad],
    ipaks: &[crate::zone::ipak::IPak],
) -> Result<Arc<[u8]>, String> {
    let header = &material.header;
    let count = u32::from(*header.get(MATERIAL_TEXTURE_COUNT).ok_or("short material")?);
    let table = header_u32(header, MATERIAL_TEXTURE_TABLE)
        .and_then(decode_ptr)
        .ok_or("no textures")?;
    for index in 0..count {
        let def = table.at(index * MATERIAL_TEXTURE_DEF);
        if load.blocks.u32_at(def).ok() != Some(COLOR_MAP_HASH) {
            continue;
        }
        let image = load
            .asset_in(material, def.at(12))
            .ok_or("colour map without an image")?;
        let (name, bytes) = match read_streamed_image(load, image, ipaks) {
            Ok(read) => read,
            Err(error) => header_str(load, &image.header, IMAGE_NAME)
                .and_then(|name| name.strip_prefix(','))
                .and_then(|name| {
                    zones.iter().find_map(|zone| {
                        zone.assets
                            .iter()
                            .filter(|a| {
                                a.ty == AssetType::Image
                                    && header_str(zone, &a.header, IMAGE_NAME) == Some(name)
                            })
                            .find_map(|a| read_streamed_image(zone, a, ipaks).ok())
                    })
                })
                .ok_or(error)?,
        };
        return checked_iwi(bytes).map_err(|e| format!("{name}: {e}"));
    }
    Err("no colour map".to_owned())
}

fn checked_iwi(bytes: Vec<u8>) -> Result<Arc<[u8]>, String> {
    asset_material::decode_iwi_rgba(&bytes)?;
    Ok(bytes.into())
}

fn attachment_rest(offset: [f32; 3], angles: [f32; 3]) -> (glam::Quat, glam::Vec3) {
    let [pitch, yaw, roll] = angles.map(f32::to_radians);
    (
        glam::Quat::from_euler(glam::EulerRot::ZYX, yaw, pitch, roll),
        glam::Vec3::from_array(offset),
    )
}

fn capture_content(
    path: &Path,
    load: &ZoneLoad,
    others: &[ZoneLoad],
    ipaks: &[crate::zone::ipak::IPak],
    shell_only: bool,
) -> T6Content {
    use crate::model::model_skel_t6::{T6Model, capture_model_skel_t6};
    use crate::weapons::weapon_catalog::captured::{
        t6_attachment_ads_model, t6_attachment_models, t6_model_name,
    };
    use ext_t6_fastfile::weapon::{WeaponView, def};

    let mut content = T6Content {
        path: path.to_owned(),
        ..Default::default()
    };
    let zones: Vec<&ZoneLoad> = std::iter::once(load).chain(others).collect();
    let mut models: BTreeMap<&str, (&ZoneLoad, &LoadedAsset)> = BTreeMap::new();
    for &z in &zones {
        for asset in &z.assets {
            if let Some(name) = T6Model::new(z, asset).and_then(|m| m.name())
                && !name.starts_with(',')
            {
                models.entry(name).or_insert((z, asset));
            }
        }
    }
    let mut wanted: BTreeMap<String, (bool, bool)> = BTreeMap::new();
    let mut placements: BTreeMap<String, ([f32; 3], [f32; 3])> = BTreeMap::new();
    let mut copies: BTreeMap<String, (String, Option<String>)> = BTreeMap::new();
    for weapon in load
        .assets
        .iter()
        .filter_map(|a| WeaponView::new(load, a))
        .filter(|w| w.name().is_some())
    {
        for (name, view) in [
            (weapon.def_asset_array_name(def::GUN_XMODEL, 0), true),
            (weapon.def_asset_array_name(def::WORLD_MODEL, 0), false),
            (weapon.def_asset_name(def::PROJECTILE_MODEL), false),
            (
                weapon
                    .name()
                    .and_then(crate::weapons::weapon_t6::planted_model),
                false,
            ),
        ] {
            if let Some(name) = name {
                wanted.entry(t6_model_name(name)).or_insert((view, false));
            }
        }
        for unique in weapon.attachment_uniques() {
            let placed = [true, false]
                .into_iter()
                .flat_map(|view| {
                    t6_attachment_models(unique, view)
                        .into_iter()
                        .map(move |p| (p, view))
                })
                .chain(t6_attachment_ads_model(unique).map(|p| (p, true)));
            for (placed, view) in placed {
                placements.insert(placed.copy.clone(), (placed.offset, placed.angles));
                wanted.entry(placed.copy.clone()).or_insert((view, false));
                copies.insert(placed.copy, (placed.model, placed.tag));
            }
        }
        for view in [true, false] {
            for slot in 0..ext_t6_fastfile::weapon::variant::ATTACH_MODEL_COUNT {
                if let Some((name, offset, angles)) = weapon.attached_model(slot, view) {
                    let name = t6_model_name(name);
                    placements.entry(name.clone()).or_insert((offset, angles));
                    wanted.entry(name).or_insert((view, false));
                }
            }
        }
    }
    if !shell_only {
        for allies in ["seals", "fbi", "isa"] {
            for axis in ["pla", "pmc", "cd"] {
                for name in crate::presentation::teams::objective_visuals(Some(allies), Some(axis))
                    .model_names()
                {
                    if models.contains_key(name) {
                        wanted.entry(name.to_owned()).or_insert((false, false));
                    }
                }
            }
        }
    }
    if !wanted.is_empty() {
        wanted.insert(HANDS_MODEL.to_owned(), (true, true));
        if !shell_only && let Some(knife) = melee_model(load) {
            wanted.entry(knife).or_insert((true, false));
        }
    }
    let (mut failed, mut decoded, mut missing) = (0usize, 0usize, 0usize);
    let mut native_textures = DecodedTextures {
        metadata_only: shell_only,
        ..Default::default()
    };
    let wanted: Vec<_> = wanted.into_iter().collect();
    let jobs: Vec<_> = wanted
        .iter()
        .map(|(name, _)| {
            let source = copies.get(name).map_or(name.as_str(), |(m, _)| m.as_str());
            let &(load, asset) = models.get(source)?;
            T6Model::new(load, asset)
        })
        .collect();
    use rayon::prelude::*;
    let pool = assets::session_load::load_pool();
    let captured = pool.install(|| {
        jobs.par_iter()
            .map(|m| m.and_then(|m| capture_model_skel_t6(m, |_| None)))
            .collect::<Vec<_>>()
    });
    for ((name, (view, hands)), skel) in wanted.into_iter().zip(captured) {
        let copy = copies.get(&name);
        let source = copy.map_or(name.as_str(), |(m, _)| m.as_str());
        let Some(&(load, asset)) = models.get(source) else {
            content
                .report
                .push(format!("t6 content: {name}: in no zone read"));
            continue;
        };
        let Some(model) = T6Model::new(load, asset) else {
            continue;
        };
        let Some(mut skel) = skel else {
            failed += 1;
            content
                .report
                .push(format!("t6 content: {name}: model capture failed"));
            continue;
        };
        if let Some(&(offset, angles)) = placements.get(&name)
            && let Some(pose) = skel.pose.as_mut()
        {
            pose.root_rest = Some(attachment_rest(offset, angles));
        }
        if let Some((_, tag)) = copy {
            skel.name = name.clone();
            skel.mount_tag = tag.clone();
        }
        let mut surface_materials = Vec::with_capacity(model.surface_count());
        for surface in 0..model.surface_count() {
            let material = model
                .material_slot(surface)
                .and_then(|s| load.asset_in(asset, s));
            let material_name = material
                .and_then(|m| header_str(load, &m.header, 0))
                .map(str::to_owned);
            if let (Some(material), Some(material_name)) = (material, &material_name)
                && !content.materials.contains_key(material_name)
            {
                let reported = content.report.len();
                let native = model
                    .material_slot(surface)
                    .and_then(|s| load.blocks.ptr_at(s).ok().flatten())
                    .and_then(|address| {
                        capture_native_material(
                            load,
                            &zones,
                            Some(address),
                            material,
                            if hands {
                                ColourMapAlpha::Mask
                            } else {
                                ColourMapAlpha::Gloss
                            },
                            ipaks,
                            &mut content.techsets,
                            &mut native_textures,
                            &mut content.report,
                        )
                    });
                missing += content.report.len() - reported;
                decoded += native.as_ref().map_or(0, |c| c.textures.len());
                content
                    .materials
                    .insert(material_name.clone(), T6MaterialCapture { native });
            }
            surface_materials.push(material_name);
        }
        if hands {
            content.hands = Some(name.clone());
        }
        content.models.push(T6ModelCapture {
            skel,
            surface_materials,
            view,
        });
    }
    camouflage::capture(load, &zones, ipaks, &mut native_textures, &mut content);
    content.report.push(format!(
        "t6 content: {} models ({failed} failed), {} materials, {decoded} native textures decoded, {missing} missing; {} image packages",
        content.models.len(),
        content.materials.len(),
        ipaks.len()
    ));
    if !shell_only {
        content.impact_fx = capture_impact_table(&zones);
        capture_effects(&zones, ipaks, &mut content);
    }
    content
}

fn capture_impact_table(zones: &[&ZoneLoad]) -> Option<asset_game::OwnedFxImpactTable> {
    let (load, asset) = find_asset(zones, AssetType::ImpactFx, |_, _| true)?;
    let table = decode_ptr(header_u32(&asset.header, 4)?)?;
    let name_at = |cell: u32| {
        load.asset_at(table.at(cell * 4))
            .and_then(|fx| header_str(load, &fx.header, 0))
            .unwrap_or("")
            .to_owned()
    };
    let entries = (0..FX_IMPACT_ROWS)
        .map(|row| {
            let first = row * FX_IMPACT_ENTRY / 4;
            asset_game::OwnedFxImpactEntry {
                nonflesh: std::array::from_fn(|surf| name_at(first + surf as u32)),
                flesh: std::array::from_fn(|slot| {
                    name_at(first + FX_IMPACT_NONFLESH + slot as u32)
                }),
            }
        })
        .collect();
    Some(asset_game::OwnedFxImpactTable {
        namespace: crate::ID,
        name: header_str(load, &asset.header, 0)?.to_owned(),
        entries,
        capture_gaps: 0,
    })
}

fn capture_effects(
    zones: &[&ZoneLoad],
    ipaks: &[crate::zone::ipak::IPak],
    content: &mut T6Content,
) {
    let mut textures = DecodedTextures::default();
    let mut wanted: BTreeSet<String> = crate::weapons::weapon_t6::T6_EFFECTS
        .iter()
        .map(|&name| name.to_owned())
        .collect();
    wanted.insert("maps/mp_maps/fx_mp_exp_bomb".to_owned());
    if let Some(table) = &content.impact_fx {
        wanted.extend(
            table.entries[FX_IMPACT_FIRST_EXPLOSION_ROW..]
                .iter()
                .flat_map(|e| e.nonflesh.iter().chain(&e.flesh))
                .filter(|name| !name.is_empty())
                .cloned(),
        );
    }
    for &load in zones {
        for weapon in load
            .assets
            .iter()
            .filter(|a| a.ty == AssetType::Weapon)
            .filter_map(|a| ext_t6_fastfile::weapon::WeaponView::new(load, a))
        {
            use ext_t6_fastfile::weapon::def;
            wanted.extend(
                [def::VIEW_FLASH_EFFECT, def::WORLD_FLASH_EFFECT]
                    .into_iter()
                    .filter_map(|off| weapon.def_asset_name(off))
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned),
            );
        }
        match destructible::effect_names(load) {
            Ok(names) => wanted.extend(names),
            Err(error) => content.report.push(error),
        }
    }
    loop {
        let before = content.fx.len();
        for &load in zones {
            for asset in load.assets.iter().filter(|a| a.ty == AssetType::Fx) {
                let Some(name) = header_str(load, &asset.header, 0) else {
                    continue;
                };
                if !wanted.contains(name) || content.fx.iter().any(|fx| fx.name == name) {
                    continue;
                }
                match capture_effect(load, zones, asset, name, ipaks, &mut textures, content) {
                    Some(fx) => content.fx.push(fx),
                    None => content
                        .report
                        .push(format!("t6 effects: {name}: unreadable")),
                }
            }
        }
        for fx in &content.fx[before..] {
            for elem in &fx.elems {
                if elem.raw[FX_ELEM_TYPE] == FX_ELEM_RUNNER {
                    wanted.extend(elem.visuals.iter().filter(|v| !v.is_empty()).cloned());
                }
                for child in [
                    &elem.effect_on_impact,
                    &elem.effect_on_death,
                    &elem.effect_emitted,
                ] {
                    if !child.is_empty() {
                        wanted.insert(child.clone());
                    }
                }
            }
        }
        if content.fx.len() == before {
            break;
        }
    }
    let missing: Vec<_> = wanted
        .iter()
        .filter(|name| !content.fx.iter().any(|fx| fx.name == **name))
        .collect();
    content.report.push(format!(
        "t6 effects: {} captured, {} materials; in no zone read: {missing:?}",
        content.fx.len(),
        content.fx_materials.len()
    ));
}

fn capture_effect(
    load: &ZoneLoad,
    zones: &[&ZoneLoad],
    asset: &LoadedAsset,
    name: &str,
    ipaks: &[crate::zone::ipak::IPak],
    textures: &mut DecodedTextures,
    content: &mut T6Content,
) -> Option<crate::presentation::fx_catalog::T6FxCapture> {
    let header = &asset.header;
    let count = |at: usize| u16::from_le_bytes([header[at], header[at + 1]]) as u32;
    let elem_count = count(8) + count(10) + count(12);
    let mut fx = crate::presentation::fx_catalog::T6FxCapture {
        name: name.to_owned(),
        header: header.clone(),
        elems: Vec::new(),
    };
    if elem_count == 0 {
        return Some(fx);
    }
    let elems = decode_ptr(header_u32(header, FX_EFFECT_DEF_ELEMS)?)?;
    let blocks = &load.blocks;
    for i in 0..elem_count {
        let at = elems.at(i * FX_ELEM_DEF);
        let raw = blocks.bytes(at, FX_ELEM_DEF as usize).ok()?.to_vec();
        let (elem_type, visual_count) = (raw[FX_ELEM_TYPE], usize::from(raw[FX_ELEM_TYPE + 1]));
        let samples = |field: usize, n: usize, stride: usize| -> Vec<u8> {
            decode_ptr(header_u32(&raw, field).unwrap_or(0))
                .and_then(|p| blocks.bytes(p, n * stride).ok())
                .map_or_else(Vec::new, <[u8]>::to_vec)
        };
        let vel_samples = samples(
            FX_ELEM_VEL_SAMPLES,
            usize::from(raw[FX_ELEM_TYPE + 2]) + 1,
            FX_ELEM_VEL_SAMPLE,
        );
        let vis_samples = samples(
            FX_ELEM_VIS_SAMPLES,
            usize::from(raw[FX_ELEM_TYPE + 3]) + 1,
            FX_ELEM_VIS_SAMPLE,
        );
        let slots: Vec<Ptr> = if elem_type == FX_ELEM_DECAL || visual_count > 1 {
            let n = visual_count as u32 * if elem_type == FX_ELEM_DECAL { 2 } else { 1 };
            decode_ptr(header_u32(&raw, FX_ELEM_VISUALS as usize).unwrap_or(0))
                .map_or_else(Vec::new, |arr| (0..n).map(|v| arr.at(v * 4)).collect())
        } else if visual_count == 1 {
            vec![at.at(FX_ELEM_VISUALS)]
        } else {
            Vec::new()
        };
        let visuals = slots
            .into_iter()
            .map(|slot| {
                match elem_type {
                    0..=FX_ELEM_LAST_SPRITE | FX_ELEM_DECAL => {
                        let material = load.asset_in(asset, slot);
                        let name = material.and_then(|m| header_str(load, &m.header, 0));
                        if let (Some(material), Some(name)) = (material, name)
                            && !content.fx_materials.contains_key(name)
                        {
                            let native = load.blocks.ptr_at(slot).ok().flatten().and_then(|addr| {
                                capture_native_material(
                                    load,
                                    zones,
                                    Some(addr),
                                    material,
                                    ColourMapAlpha::Mask,
                                    ipaks,
                                    &mut content.techsets,
                                    textures,
                                    &mut content.report,
                                )
                            });
                            content
                                .fx_materials
                                .insert(name.to_owned(), T6MaterialCapture { native });
                        }
                        name.map(str::to_owned)
                    }
                    FX_ELEM_MODEL => load
                        .asset_in(asset, slot)
                        .and_then(|m| header_str(load, &m.header, 0))
                        .map(crate::weapons::weapon_catalog::captured::t6_model_name),
                    FX_ELEM_SOUND | FX_ELEM_RUNNER => blocks
                        .bytes(slot, 4)
                        .ok()
                        .and_then(|b| header_str(load, b, 0))
                        .map(str::to_owned),
                    _ => None,
                }
                .unwrap_or_default()
            })
            .collect();
        let child = |field| header_str(load, &raw, field).map_or_else(String::new, str::to_owned);
        fx.elems
            .push(crate::presentation::fx_catalog::T6FxElemCapture {
                vel_samples,
                vis_samples,
                visuals,
                effect_on_impact: child(FX_ELEM_CHILDREN[0]),
                effect_on_death: child(FX_ELEM_CHILDREN[1]),
                effect_emitted: child(FX_ELEM_CHILDREN[2]),
                raw,
            });
    }
    Some(fx)
}

fn capture_soldiers(
    path: &Path,
    factions: &[ZoneLoad],
    shared: &[ZoneLoad],
    ipaks: &[crate::zone::ipak::IPak],
    kits: asset_model::SoldierKits,
    materials: &mut asset_material::MaterialCatalog,
    report: &mut Vec<String>,
) -> Result<(asset_model::BodyMeshBuild, asset_model::FpvMeshBuild), String> {
    let mut bodies = asset_model::BodyMeshBuild::default();
    let mut fpv = asset_model::FpvMeshBuild::default();
    let zones: Vec<_> = factions.iter().chain(shared).collect();
    let mut decoded = DecodedTextures::default();
    let mut techsets = BTreeMap::new();
    let mut linked = BTreeSet::new();
    let mut bound = BTreeMap::new();
    for kit in [kits.allies.as_ref(), kits.axis.as_ref()]
        .into_iter()
        .flatten()
    {
        for (name, hands) in
            std::iter::once((&kit.body, false)).chain(kit.arms.as_ref().map(|n| (n, true)))
        {
            if if hands {
                fpv.contains(crate::ID, name)
            } else {
                bodies.get(name).is_some()
            } {
                continue;
            }
            let (load, asset, model) = factions
                .iter()
                .find_map(|load| {
                    load.assets.iter().find_map(|asset| {
                        let model = crate::model::model_skel_t6::T6Model::new(load, asset)?;
                        (model.name() == Some(name.as_str())).then_some((load, asset, model))
                    })
                })
                .ok_or_else(|| format!("T6 soldier {name}: model missing"))?;
            let mut rows = Vec::with_capacity(model.surface_count());
            for surface in 0..model.surface_count() {
                let slot = model
                    .material_slot(surface)
                    .ok_or("T6 soldier material slot missing")?;
                let material = load
                    .asset_in(asset, slot)
                    .ok_or("T6 soldier material missing")?;
                let raw_name = header_str(load, &material.header, 0)
                    .ok_or("T6 soldier material name missing")?;
                let material_name = asset_core::AssetRef::bare_name(raw_name);
                if let Some(&row) = bound.get(material_name) {
                    rows.push(Some(row));
                    continue;
                }
                let address = load
                    .blocks
                    .ptr_at(slot)
                    .map_err(|e| format!("T6 soldier material pointer: {e:?}"))?
                    .ok_or("T6 soldier material null")?;
                let (material_load, material) = resolve_material(load, &zones, material)?;
                let native = capture_native_material(
                    material_load,
                    &zones,
                    std::ptr::eq(material_load, load).then_some(address),
                    material,
                    ColourMapAlpha::Mask,
                    ipaks,
                    &mut techsets,
                    &mut decoded,
                    report,
                )
                .ok_or_else(|| {
                    format!("T6 soldier material {material_name}: native capture failed")
                })?;
                let (row, _) = link_native_material(
                    path,
                    material_name,
                    material,
                    native,
                    false,
                    &mut linked,
                    &techsets,
                    materials,
                    report,
                )?;
                let row = WalkLocalMaterialIndex::from_walk(row);
                bound.insert(material_name.to_owned(), row);
                rows.push(Some(row));
            }
            let skel = crate::model::model_skel_t6::capture_model_skel_t6(model, |s| rows[s])
                .ok_or_else(|| format!("T6 soldier {name}: skeleton capture failed"))?;
            report.push(format!(
                "T6 soldier {name}: {} bones, {} vertices, {} surfaces",
                skel.bones.len(),
                skel.positions.len(),
                skel.surface_materials.len()
            ));
            if hands {
                fpv.insert_in(crate::ID, skel, Some(materials));
            } else {
                bodies.insert_in(crate::ID, skel, Some(materials));
            }
        }
    }
    bodies.set_kits(kits);
    materials.resolve_technique_set_edges();
    Ok((bodies, fpv))
}

fn map_teams(
    path: &Path,
    report: &mut Vec<String>,
) -> Result<
    (
        asset_game::MapTeamSettings,
        Vec<ZoneLoad>,
        asset_model::SoldierKits,
    ),
    String,
> {
    use asset_core::{AssetKey, AssetKind};
    let patch = open_zone_reported(&path.with_file_name("patch_mp.ff"), "t6 content", report)
        .ok_or("T6 map table zone missing")?;
    let table = patch
        .assets
        .iter()
        .filter_map(|a| crate::weapons::weapon_t6::capture_t6_string_table(&patch, a))
        .find(|t| t.name == "mp/mapstable.csv")
        .ok_or("T6 map faction table missing")?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("T6 map name missing")?;
    let row = (0..table.rows)
        .find(|&r| table.cell(r as i32, 0) == stem)
        .ok_or("T6 map absent from faction table")?;
    let mut settings = asset_game::MapTeamSettings::default();
    let mut kits = asset_model::SoldierKits::default();
    let mut loads = Vec::new();
    for (index, column) in [1, 2].into_iter().enumerate() {
        let faction = table.cell(row as i32, column);
        let load = open_zone_strict(
            &path.with_file_name(format!("faction_{faction}_mp.ff")),
            &format!("T6 faction {faction}"),
        )?;
        let script_name = format!("maps/mp/teams/_teamset_{faction}.gsc");
        let script = load
            .assets
            .iter()
            .find(|a| {
                a.ty == AssetType::Script
                    && header_str(&load, &a.header, 0) == Some(script_name.as_str())
            })
            .ok_or("T6 faction script missing")?;
        let data = asset_bytes(&load, &script.header).ok_or("T6 faction script invalid")?;
        let properties = crate::presentation::teams::t6_team_properties(data)
            .ok_or("T6 faction properties unreadable")?;
        let value = |k: &str| properties.get(k).cloned();
        let key = |n, kind| value(n).and_then(|n| AssetKey::new(crate::ID, kind, n).ok());
        let color = value("g_TeamColor_").and_then(|s| {
            s.split_whitespace()
                .filter_map(|v| v.parse::<f32>().ok())
                .collect::<Vec<_>>()
                .try_into()
                .ok()
        });
        let icon = key("icons", AssetKind::Material);
        let name = key("g_TeamName_", AssetKind::Localize);
        let strings = asset_game::FactionStrings {
            name: value("strings/_name"),
            eliminated: value("strings/_eliminated"),
            forfeited: value("strings/_forfeited"),
        };
        let music = asset_game::TeamMusic {
            spawn: value("music/spawn_").map(|s| format!("mus_{}", s.to_ascii_lowercase())),
            victory: value("music/victory_").map(|s| format!("mus_{}", s.to_ascii_lowercase())),
            defeat: Some("mus_loss".into()),
            winning: Some("mus_time_running_out".into()),
            losing: Some("mus_time_running_out".into()),
        };
        let team = if index == 0 {
            settings.allies_charset = Some(faction.to_owned());
            settings.allies = icon;
            settings.allies_name = name;
            settings.allies_color = color;
            settings.allies_strings = strings;
            settings.allies_voice = value("voice");
            settings.allies_music = music;
            "allies"
        } else {
            settings.axis_charset = Some(faction.to_owned());
            settings.axis = icon;
            settings.axis_name = name;
            settings.axis_color = color;
            settings.axis_strings = strings;
            settings.axis_voice = value("voice");
            settings.axis_music = music;
            "axis"
        };
        if properties.contains_key("attackers") {
            settings.attackers = Some(team.into());
        }
        if properties.contains_key("defenders") {
            settings.defenders = Some(team.into());
        }
        report.push(format!(
            "T6 faction {team}: {faction}, voice={:?}, icon={:?}",
            value("voice"),
            value("icons")
        ));
        let names: Vec<String> = load
            .assets
            .iter()
            .filter_map(|a| {
                crate::model::model_skel_t6::T6Model::new(&load, a)?
                    .name()
                    .map(str::to_owned)
            })
            .collect();
        let mut faction_kits = asset_model::soldier_kits(&names);
        let kit = faction_kits
            .allies
            .take()
            .or(faction_kits.axis.take())
            .ok_or_else(|| format!("T6 faction {faction}: soldier model missing"))?;
        if index == 0 {
            kits.allies = Some(kit);
        } else {
            kits.axis = Some(kit);
        }
        loads.push(load);
        if let Some(localized) = path
            .parent()
            .and_then(Path::parent)
            .map(|z| {
                z.join("english")
                    .join(format!("en_faction_{faction}_mp.ff"))
            })
            .filter(|p| p.exists())
        {
            loads.push(open_zone_strict(&localized, "T6 localized faction")?);
        }
    }
    Ok((settings, loads, kits))
}

struct CommonBase {
    load: ZoneLoad,
    others: Vec<ZoneLoad>,
    ipaks: Vec<crate::zone::ipak::IPak>,
    catalog: asset_game::WeaponCatalog,
    seen: usize,
    captured: usize,
}

fn walk_common_base(
    path: &Path,
    image: &ZoneImage,
    progress: &LoadProgress,
    report: &mut Vec<String>,
) -> Result<CommonBase, String> {
    let schema = schema()?;
    let stage = progress.begin_scoped(StageId::CommonAssets, "t6_walk", None);
    let (load, walked) = ext_t6_fastfile::load_zone(schema, &image.bytes, |_, _| true);
    stage.done();
    if let Err(error) = walked {
        report.push(format!(
            "common_mp T6 walk: stopped after {} assets — {error:?}",
            load.assets.len()
        ));
    }
    let mut catalog = asset_game::WeaponCatalog::default();
    catalog.set_capture_ns(crate::ID);
    let mut seen = 0;
    for asset in load.assets.iter().filter(|a| a.ty == AssetType::Weapon) {
        seen += 1;
        if let Some(view) = ext_t6_fastfile::weapon::WeaponView::new(&load, asset) {
            catalog.capture_t6(view);
        }
    }
    let captured = catalog.len();
    let ((patch, patch_report), ((ipaks, ipak_report), (hands, hands_report))) = rayon::join(
        || {
            let mut r = Vec::new();
            (
                open_zone_reported(&path.with_file_name("patch_mp.ff"), "t6 content", &mut r),
                r,
            )
        },
        || {
            rayon::join(
                || {
                    let mut r = Vec::new();
                    (open_ipaks(path, &mut r), r)
                },
                || {
                    let mut r = Vec::new();
                    (
                        open_zone_reported(&path.with_file_name(HANDS_ZONE), "t6 hands", &mut r),
                        r,
                    )
                },
            )
        },
    );
    report.extend(patch_report);
    report.extend(ipak_report);
    report.extend(hands_report);
    let others = patch.into_iter().chain(hands).collect();
    Ok(CommonBase {
        load,
        others,
        ipaks,
        catalog,
        seen,
        captured,
    })
}

struct CommonCapture {
    content: T6Content,
    icons: Vec<(String, asset_material::ZoneUiImage)>,
    player_anim_sources: asset_anim::PlayerAnimSources,
    catalog: asset_game::WeaponCatalog,
    captured: usize,
}

fn load_common_bundle(
    path: &Path,
    image: &ZoneImage,
    progress: &LoadProgress,
    shell_only: bool,
    sound_claim: Option<asset_audio::ZoneSoundCapture>,
    report: &mut Vec<String>,
) -> Result<CommonCapture, String> {
    let base = walk_common_base(path, image, progress, report)?;
    let content_stage = progress.begin_scoped(StageId::CommonAssets, "t6_content", None);
    let icon_loads: Vec<_> = base
        .others
        .iter()
        .chain(std::iter::once(&base.load))
        .collect();
    let ((content, player_anim_sources, anim_report), (icons, icon_report)) = rayon::join(
        || {
            if shell_only {
                return (
                    capture_content(path, &base.load, &base.others, &base.ipaks, true),
                    asset_anim::PlayerAnimSources::default(),
                    Vec::new(),
                );
            }
            let (mut content, (animation, pas, r)) = rayon::join(
                || capture_content(path, &base.load, &base.others, &base.ipaks, false),
                || {
                    let ((mut animation, pas, r), finish_sounds) = rayon::join(
                        || {
                            let mut animation = T6Content::default();
                            let mut r = Vec::new();
                            capture_xanims(&base.load, &base.others, &mut animation);
                            let pas = capture_player_animation(
                                &base.load,
                                &base.others,
                                &mut animation.xanims,
                                &mut r,
                            );
                            (animation, pas, r)
                        },
                        || prepare_sound_capture(path, &base.load, sound_claim),
                    );
                    finish_sounds(&mut animation);
                    (animation, pas, r)
                },
            );
            content.xanims = animation.xanims;
            content.note_sounds = animation.note_sounds;
            content.sound_names = animation.sound_names;
            content.report.extend(animation.report);
            (content, pas, r)
        },
        || {
            let mut r = Vec::new();
            (
                capture_weapon_icons(path, &icon_loads, &base.ipaks, &mut r),
                r,
            )
        },
    );
    report.extend(anim_report);
    report.extend(icon_report);
    content_stage.done();
    report.extend(content.report.iter().cloned());
    report.push(format!(
        "common_mp T6: walked {} assets; weapons {} seen, {} with an IW4 stand-in",
        base.load.assets.len(),
        base.seen,
        base.captured
    ));
    Ok(CommonCapture {
        content,
        icons,
        player_anim_sources,
        catalog: base.catalog,
        captured: base.captured,
    })
}

impl ZoneLane for T6Lane {
    fn game(&self) -> FamilyId {
        Self::GAME
    }

    fn capabilities(&self) -> &'static [(PreparedCapability, LaneStatus)] {
        Self::CAPABILITIES
    }

    fn load_world(
        &self,
        path: &Path,
        image: &ZoneImage,
        progress: &LoadProgress,
        _shared_surfaces: asset_model::SharedXModelSurfaces,
        material_seed: asset_material::MaterialCatalog,
        common_film_visions: &assets::FilmVisionCatalog,
    ) -> LoadedWorld {
        let stage = progress.begin_scoped(StageId::MapAssets, "t6_world", None);
        match load_world_inner(path, image, material_seed, common_film_visions) {
            Ok(loaded) => {
                stage.done();
                loaded
            }
            Err(error) => {
                stage.fail();
                LoadedWorld::with_gap(
                    crate::world::policy::POLICY.draw,
                    PreparedCapability::PreparedWorld,
                    error,
                    None,
                )
            }
        }
    }

    fn load_shell_zone(
        &self,
        path: &Path,
        image: &ZoneImage,
        progress: &LoadProgress,
        startup: bool,
        material_seed: asset_material::MaterialCatalog,
    ) -> assets::ShellZoneCapture {
        if startup {
            return assets::ShellZoneCapture {
                material_population: material_seed,
                ..Default::default()
            };
        }
        let mut report = vec![format!("shell CAC (T6): {}", path.display())];
        match load_common_bundle(path, image, progress, true, None, &mut report) {
            Ok(bundle) => assets::ShellZoneCapture {
                ui_images: bundle.icons,
                weapons: bundle.catalog.into_build(),
                material_population: material_seed,
                report,
                preparation: Some(Box::new(common_compile::T6ShellCompiler {
                    content: bundle.content,
                })),
                ..Default::default()
            },
            Err(error) => {
                report.push(error);
                assets::ShellZoneCapture {
                    material_population: material_seed,
                    report,
                    ..Default::default()
                }
            }
        }
    }

    fn load_common(
        &self,
        path: &Path,
        image: &ZoneImage,
        _profile: asset_core::RuntimeProfile,
        progress: &LoadProgress,
        _decode_color_maps: bool,
        material_seed: asset_material::MaterialCatalog,
    ) -> CommonCensus {
        let mut report = vec![format!("common_mp (T6): {}", path.display())];
        let sound_claim = asset_audio::ZoneSoundCapture::claim_common(path, crate::ID, "t6 common");
        match load_common_bundle(path, image, progress, false, sound_claim, &mut report) {
            Ok(bundle) => CommonCensus {
                ui_images: bundle.icons,
                player_anim_sources: bundle.player_anim_sources,
                weapons: bundle.catalog.into_build(),
                material_population: material_seed,
                report,
                preparation: Some(Box::new(common_compile::T6CommonCompiler {
                    content: bundle.content,
                    captured_weapons: bundle.captured,
                })),
                ..Default::default()
            },
            Err(error) => {
                report.push(error);
                CommonCensus {
                    material_population: material_seed,
                    report,
                    ..Default::default()
                }
            }
        }
    }

    fn load_material_population(
        &self,
        path: &Path,
        _image: &ZoneImage,
        _progress: &LoadProgress,
        material_seed: asset_material::MaterialCatalog,
    ) -> MaterialPopulation {
        MaterialPopulation {
            materials: material_seed,
            report: vec![format!(
                "startup materials: T6 materials are not read ({})",
                path.display()
            )],
            ..Default::default()
        }
    }
}

fn load_world_inner(
    path: &Path,
    image: &ZoneImage,
    mut materials: asset_material::MaterialCatalog,
    common_film_visions: &assets::FilmVisionCatalog,
) -> Result<LoadedWorld, String> {
    use crate::model::model_skel_t6::{T6Model, capture_model_skel_t6_with_packer};
    use crate::model::packed_vertex::T6VertexPacker;
    use crate::world::world_t6::{Reader, build_clip_collision, build_world_draw, entity_string};

    let schema_ref = schema()?;
    let pool = assets::session_load::load_pool();
    let ((load, walked), (shared_a, shared_b)) = pool.install(|| {
        rayon::join(
            || ext_t6_fastfile::load_zone(schema_ref, &image.bytes, |_, _| true),
            || {
                rayon::join(
                    || {
                        open_zone_strict(
                            &path.with_file_name("code_post_gfx_mp.ff"),
                            "T6 shared image zone code_post_gfx_mp.ff",
                        )
                    },
                    || {
                        open_zone_strict(
                            &path.with_file_name("common_mp.ff"),
                            "T6 shared image zone common_mp.ff",
                        )
                    },
                )
            },
        )
    });
    walked.map_err(|e| format!("T6 map walk: {e:?}"))?;
    let mut report = vec![format!("T6 map: {} assets", load.assets.len())];
    let world_asset = load
        .assets
        .iter()
        .find(|a| a.ty == AssetType::GfxWorld)
        .ok_or("T6 GfxWorld missing")?;
    let view = ext_t6_fastfile::world::WorldView::new(&load, world_asset)
        .map_err(|e| format!("T6 GfxWorld: {e:?}"))?;
    let ipaks = open_ipaks(path, &mut report);
    let shared_loads = vec![shared_a?, shared_b?];
    let image_loads: Vec<_> = std::iter::once(&load).chain(&shared_loads).collect();
    let mut decoded = DecodedTextures::default();
    let mut techsets = BTreeMap::new();
    let mut linked = BTreeSet::new();
    let mut material_rows = BTreeMap::new();
    let mut layer_formats = BTreeMap::new();

    let sky_model = header_str(&load, &world_asset.header, 36)
        .and_then(|name| {
            load.assets.iter().find(|a| {
                a.ty == AssetType::XModel && header_str(&load, &a.header, 0) == Some(name)
            })
        })
        .and_then(|a| T6Model::new(&load, a));
    let world_materials = view
        .surfaces()
        .map(|s| s.material().ok_or("T6 surface material missing"))
        .collect::<Result<Vec<_>, _>>()?;
    let load_ref = &load;
    let sky_materials: Vec<_> = sky_model
        .into_iter()
        .flat_map(|m| {
            (0..m.surface_count()).map(move |s| {
                m.material_slot(s)
                    .and_then(|slot| load_ref.asset_at(slot))
                    .ok_or("T6 sky material missing")
            })
        })
        .collect::<Result<_, _>>()?;

    let smodel_slots = match Reader::word(&world_asset.header, 784)? {
        0 => Vec::new(),
        count => {
            let rows = Reader::ptr(&world_asset.header, 876)?;
            (0..count).map(|i| rows.at(i * 152 + 56)).collect()
        }
    };
    let mut smodels: Vec<(&LoadedAsset, T6Model)> = Vec::new();
    for &slot in &smodel_slots {
        if let Some(asset) = load.asset_in(world_asset, slot)
            && !smodels.iter().any(|(seen, _)| std::ptr::eq(*seen, asset))
            && let Some(model) = T6Model::new(&load, asset)
        {
            smodels.push((asset, model));
        }
    }
    let script_placements = asset_world::parse_script_model_placements(entity_string(&load)?);
    let destructibles = destructible::capture(&load)?;
    let destructible_models = destructible::model_names(&destructibles);
    let mut script_xmodels: Vec<T6Model> = Vec::new();
    for asset in &load.assets {
        if let Some(model) = T6Model::new(&load, asset)
            && let Some(name) = model.name()
            && (script_placements.iter().any(|p| p.model == name)
                || destructible_models.contains(name))
            && !script_xmodels.iter().any(|seen| seen.name() == Some(name))
        {
            script_xmodels.push(model);
        }
    }
    let smodel_materials: Vec<_> = smodels
        .iter()
        .map(|(_, m)| m)
        .chain(&script_xmodels)
        .flat_map(|m| (0..m.surface_count()).filter_map(|s| load.asset_at(m.material_slot(s)?)))
        .collect();

    let mut surface_materials = Vec::with_capacity(world_materials.len());
    let mut surface_layer_formats = Vec::with_capacity(world_materials.len());
    for &material in world_materials
        .iter()
        .chain(&sky_materials)
        .chain(&smodel_materials)
    {
        let raw_name = header_str(&load, &material.header, 0).ok_or("T6 material name missing")?;
        let name = asset_core::AssetRef::bare_name(raw_name).to_owned();
        let row = if let Some(&row) = material_rows.get(&name) {
            row
        } else {
            let is_sky = sky_materials.iter().any(|sky| std::ptr::eq(*sky, material));
            let (material_load, material) = resolve_material(&load, &image_loads, material)?;
            let native = capture_native_material(
                material_load,
                &image_loads,
                None,
                material,
                ColourMapAlpha::Gloss,
                &ipaks,
                &mut techsets,
                &mut decoded,
                &mut report,
            )
            .ok_or_else(|| format!("T6 material {name}: native capture failed"))?;
            let (row, world_vert_format) = link_native_material(
                path,
                &name,
                material,
                native,
                is_sky,
                &mut linked,
                &techsets,
                &mut materials,
                &mut report,
            )?;
            layer_formats.insert(row, world_vert_format);
            material_rows.insert(name, row);
            row
        };
        surface_materials.push(Some(row));
        surface_layer_formats.push(layer_formats.get(&row).copied().unwrap_or(0));
    }
    surface_materials.truncate(world_materials.len());
    surface_layer_formats.truncate(world_materials.len());

    let mut vertex_packer = T6VertexPacker::default();
    let mut draw = build_world_draw(
        &load,
        world_asset,
        &materials,
        surface_materials,
        &surface_layer_formats,
        &mut vertex_packer,
    )?;
    let model_material = |model: T6Model, surface| {
        let material = load.asset_at(model.material_slot(surface)?)?;
        let name = header_str(&load, &material.header, 0)?;
        material_rows
            .get(asset_core::AssetRef::bare_name(name))
            .copied()
            .map(WalkLocalMaterialIndex::from_walk)
    };
    if let Some(model) = sky_model {
        let sky_material = |s| {
            let m = load.asset_at(model.material_slot(s)?)?;
            material_rows
                .get(header_str(&load, &m.header, 0)?)
                .copied()
                .map(WalkLocalMaterialIndex::from_walk)
        };
        let skel = capture_model_skel_t6_with_packer(model, sky_material, &mut vertex_packer)
            .ok_or("T6 sky model geometry missing")?;
        draw.sky_model = Some(crate::world::world_t6::model_mesh(&load, model, skel)?);
    }
    drop(vertex_packer);
    use rayon::prelude::*;
    // Indexed collection keeps authored mesh and script order independent of scheduling.
    let capture = |packer: &mut T6VertexPacker, model: T6Model| {
        capture_model_skel_t6_with_packer(model, |s| model_material(model, s), packer)
    };
    let meshes = pool.install(|| {
        smodels
            .par_iter()
            .map_init(T6VertexPacker::default, |packer, &(asset, model)| {
                let skel = capture(packer, model)?;
                let mesh = crate::world::world_t6::model_mesh(&load, model, skel).ok()?;
                Some((asset, mesh))
            })
            .collect::<Vec<_>>()
    });
    let mut static_model_meshes = Vec::new();
    let mut smodel_mesh = Vec::with_capacity(smodels.len());
    for (asset, mesh) in meshes.into_iter().flatten() {
        smodel_mesh.push((asset, static_model_meshes.len()));
        static_model_meshes.push(mesh);
    }
    let static_model_instances =
        crate::world::world_t6::static_model_placements(&load, world_asset, |slot| {
            let asset = load.asset_in(world_asset, slot)?;
            smodel_mesh
                .iter()
                .find(|(seen, _)| std::ptr::eq(*seen, asset))
                .map(|&(_, mesh)| mesh)
        })?;

    let mut map_xmodel_scene_assets = asset_world::MapXModelSceneCatalog::default();
    let scripts = pool.install(|| {
        script_xmodels
            .par_iter()
            .map_init(T6VertexPacker::default, |packer, &model| {
                Some((model.name()?, capture(packer, model)?))
            })
            .collect::<Vec<_>>()
    });
    for (name, skel) in scripts.into_iter().flatten() {
        map_xmodel_scene_assets.insert(
            asset_world::MapXModelAssetKey(name.to_owned()),
            asset_world::MapXModelSceneAsset::Captured {
                family: crate::ID,
                skel: Arc::new(skel),
            },
        );
    }
    let script_model_instances = script_placements
        .iter()
        .map(|p| t6_script_model_instance(p, &mut map_xmodel_scene_assets, &destructibles))
        .collect();

    for zone in shared_loads.iter().chain(std::iter::once(&load)) {
        for def in zone.assets.iter().filter(|a| a.ty == AssetType::LightDef) {
            let (Some(name), Some(image)) = (
                header_str(zone, &def.header, 0),
                def.field(4).and_then(|i| zone.assets.get(i)),
            ) else {
                continue;
            };
            let image_name = header_str(zone, &image.header, IMAGE_NAME)
                .ok_or("T6 attenuation image name missing")?;
            let decoded = Arc::new(decode_map_image(zone, image, &ipaks)?);
            let width = decoded.width() as u16;
            materials.link_image(authored_image(
                image_name.to_owned(),
                image.header[4],
                &image.header,
                width,
                decoded.height() as u16,
                1,
                decoded.texture_descriptor.mip_level_count as u8,
                0,
                Vec::new(),
                Some(decoded),
            ));
            draw.light_defs
                .push(asset_world::world_draw::CapturedLightDef {
                    namespace: crate::ID,
                    name: asset_core::AssetRef::decode(name),
                    attenuation_image_name: Some(image_name.to_owned()),
                    attenuation_width: Some(width),
                    attenuation_sampler: t6_sampler_state(def.header[8]),
                    lmap_lookup_start: Reader::word(&def.header, 12)? as i32,
                });
        }
    }

    let reader = Reader(&load);
    let probe_count = Reader::word(&world_asset.header, 396)?;
    if probe_count != 0 {
        let probes = Reader::ptr(&world_asset.header, 400)?;
        for i in 0..probe_count {
            let row = probes.at(i * 76);
            let image = load
                .asset_in(world_asset, row.at(60))
                .ok_or("T6 reflection image missing")?;
            let decoded = Arc::new(decode_map_image(&load, image, &ipaks)?);
            let name =
                header_str(&load, &image.header, IMAGE_NAME).ok_or("T6 probe name missing")?;
            let index = materials.link_image(authored_image(
                name.to_owned(),
                5,
                &image.header,
                decoded.width() as u16,
                decoded.height() as u16,
                1,
                decoded.texture_descriptor.mip_level_count as u8,
                u32::from_le_bytes(*b"DXT5"),
                Vec::new(),
                Some(decoded),
            ));
            draw.reflection_probes
                .push(asset_world::WorldReflectionProbe {
                    image: Some(index),
                    origin: reader.xyz(row)?,
                    lighting_sh: Some([
                        reader.xyzw(row.at(12))?,
                        reader.xyzw(row.at(28))?,
                        reader.xyzw(row.at(44))?,
                    ]),
                });
        }
    }

    let page_count = Reader::word(&world_asset.header, 408)?;
    if page_count != 0 {
        let pages = Reader::ptr(&world_asset.header, 412)?;
        let mut decoded_pages = Vec::with_capacity(page_count as usize);
        for i in 0..page_count {
            let row = pages.at(i * 8);
            let primary = load.asset_in(world_asset, row);
            let secondary = load
                .asset_in(world_asset, row.at(4))
                .ok_or("T6 secondary lightmap missing")?;
            let primary_image = primary
                .map(|a| decode_map_image(&load, a, &ipaks))
                .transpose()?;
            let secondary_image = decode_map_image(&load, secondary, &ipaks)?;
            let secondary_size =
                glam::UVec2::new(secondary_image.width(), secondary_image.height());
            let primary_size = primary_image
                .as_ref()
                .map(|img| glam::UVec2::new(img.width(), img.height()))
                .unwrap_or(secondary_size);
            decoded_pages.push(Some(asset_world::WorldLightmap {
                primary_image,
                secondary_image: Some(secondary_image),
                secondary_b_image: None,
                ambient_source_name: header_str(&load, &secondary.header, IMAGE_NAME)
                    .unwrap_or("")
                    .to_owned(),
                sun_mask_source_name: primary
                    .and_then(|a| header_str(&load, &a.header, IMAGE_NAME))
                    .unwrap_or("")
                    .to_owned(),
                ambient_size: secondary_size,
                sun_mask_size: primary_size,
            }));
        }
        draw.lightmap = Ok(decoded_pages);
    }

    let (team_settings, faction_loads, kits) = map_teams(path, &mut report)?;
    let (bodies, fpv_meshes) = capture_soldiers(
        path,
        &faction_loads,
        &shared_loads,
        &ipaks,
        kits,
        &mut materials,
        &mut report,
    )?;

    let mut sound_loads: Vec<_> = std::iter::once(&load).chain(&faction_loads).collect();
    let mut sound_names = crate::sound::t6_sound_names(&sound_loads);
    sound_names.extend(
        [&team_settings.allies_music, &team_settings.axis_music]
            .into_iter()
            .flat_map(|m| [&m.spawn, &m.victory, &m.defeat, &m.winning, &m.losing])
            .filter_map(|a| a.clone()),
    );
    sound_names.sort();
    sound_names.dedup();
    sound_loads.extend(&shared_loads);
    let code = open_zone_reported(
        &path.with_file_name("code_post_gfx_mp.ff"),
        "t6 sound source",
        &mut report,
    );
    sound_loads.extend(&code);
    let (banks, _) = crate::sound::t6_sound_banks(path);
    let (sound_catalog, _, _) = crate::sound::capture_t6_sounds(
        path,
        &sound_loads,
        &banks,
        sound_names.iter().map(String::as_str),
    );
    let mut sound_capture =
        asset_audio::ZoneSoundCapture::for_map(path, crate::ID, "T6 map/factions");
    sound_capture
        .native_mut::<crate::sound::policy::T6SoundCapture>()
        .expect("T6 sound capture")
        .catalog = Some(sound_catalog);
    let sound = Some(sound_capture.finish(Ok(())));

    let collision = build_clip_collision(&load)?;
    let entities = (crate::world::policy::POLICY.normalize_entities)(entity_string(&load)?);
    let spawns = crate::world::policy::spawn_points(&entities);
    let mut scripts = assets::ScriptSources::default();
    scripts.set_entities_for_policy(entities.clone());

    let light_grid = crate::world::world_t6::light_grid(&load, world_asset).ok();
    let mut smodel_lighting_samples = match &light_grid {
        Some(grid) => {
            let palette =
                crate::world::world_t6::static_model_lighting_palette(&load, world_asset)?;
            let origins =
                crate::world::world_t6::static_model_lighting_origins(&load, world_asset)?;
            let (mut authored, mut unresolved) = (Vec::new(), Vec::new());
            for (slot, origin) in origins {
                if static_model_instances.get(slot).is_none_or(Option::is_none) {
                    continue;
                }
                match asset_model::model_lighting::grid_palette_lighting(
                    &grid.view(),
                    palette[slot],
                    slot,
                    origin,
                ) {
                    Some(sample) => authored.push(sample),
                    None => unresolved.push((slot, origin)),
                }
            }
            authored.extend(assets::smodel_lighting_samples(
                grid,
                unresolved,
                &static_model_instances,
                Some(&collision),
            ));
            authored.sort_unstable_by_key(|s| s.authored_slot);
            authored
        }
        None => Vec::new(),
    };
    let mut vertex_lighting =
        crate::world::world_t6::static_model_vertex_lighting(&load, world_asset)?;
    for sample in &mut smodel_lighting_samples {
        sample.vertex_lighting = vertex_lighting
            .get_mut(sample.authored_slot)
            .and_then(Option::take)
            .map(Arc::new);
    }

    let reflection_probe_images = assets::decode_reflection_probes(&draw, &materials);
    let exp_fog = load
        .assets
        .iter()
        .filter(|a| {
            a.ty == AssetType::Script
                && header_str(&load, &a.header, 0)
                    .is_some_and(|n| n.starts_with("maps/mp/createart/") && n.ends_with("_art.gsc"))
        })
        .find_map(|a| ext_t6_content::createart::t6_createart_fog(asset_bytes(&load, &a.header)?));

    let vision_name = path
        .file_stem()
        .map(|s| format!("vision/{}.vision", s.to_string_lossy().to_ascii_lowercase()));
    let native_visions: BTreeMap<_, _> = shared_loads
        .iter()
        .chain(std::iter::once(&load))
        .flat_map(|zone| zone.assets.iter().map(move |asset| (zone, asset)))
        .filter(|(_, a)| a.ty == AssetType::RawFile)
        .filter_map(|(zone, a)| {
            let name = header_str(zone, &a.header, 0)?
                .replace('\\', "/")
                .to_ascii_lowercase();
            (name.starts_with("vision/") && name.ends_with(".vision")).then(|| {
                let grade = (|| {
                    let data = asset_bytes(zone, &a.header)
                        .ok_or(asset_world::NativeVisionParseError::InvalidSpan)?;
                    let text = std::str::from_utf8(data)
                        .map_err(|_| asset_world::NativeVisionParseError::InvalidText)?;
                    ext_t6_content::vision::parse_t6_vision(text)
                })();
                (name, grade)
            })
        })
        .collect();
    let native_vision = vision_name
        .as_ref()
        .and_then(|name| native_visions.get(name))
        .and_then(|res| res.as_ref().ok().copied());

    let mut effect_content = T6Content {
        path: path.to_owned(),
        ..Default::default()
    };
    effect_content.impact_fx = capture_impact_table(&image_loads);
    capture_effects(&image_loads, &ipaks, &mut effect_content);
    let (mut fx, mut effect_refusals) = (asset_game::FxCatalog::default(), Vec::new());
    common_compile::bind_t6_fx(
        &mut effect_content,
        &mut materials,
        &mut fx,
        &mut effect_refusals,
    );

    let world = assets::PreparedWorld {
        min: draw.stats.min,
        max: draw.stats.max,
        world_bounds: draw.stats.bounds,
        draw: Some(draw),
        light_grid,
        reflection_probe_images,
        static_model_meshes,
        static_model_instances,
        map_xmodel_scene_assets,
        script_model_instances,
        fx,
        smodel_lighting_samples,
        policy: crate::world::policy::POLICY.draw,
        intermission_view: asset_world::parse_intermission_view(&entities),
        exp_fog,
        native_vision,
        native_visions,
        film_visions: common_film_visions.clone(),
        ..assets::PreparedWorld::empty(crate::world::policy::POLICY.draw)
    };
    Ok(LoadedWorld {
        weapon_assets: Default::default(),
        scripts,
        world,
        materials,
        sound,
        collision: Some(collision),
        bodies,
        fpv_meshes,
        spawns,
        facts: assets::MapFacts {
            script_sound: asset_audio::MapScriptSoundFacts {
                attackers: team_settings.attackers.clone(),
                defenders: team_settings.defenders.clone(),
                ..Default::default()
            },
            team_settings,
            ..Default::default()
        },
        ..LoadedWorld::empty(crate::world::policy::POLICY.draw)
    })
}
