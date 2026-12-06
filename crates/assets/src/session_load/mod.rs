use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::{LoadedWorld, PreparedGaps, PreparedMap, PreparedWorld, lane};
use asset_anim::{XAnimBuild, XAnimCatalog};
use asset_game::{
    FxCatalog, LocalizeCatalog, WeaponBuild, WeaponRegistry, load_localize_catalog_in_lane,
};
use asset_material::{ImageDemandPlan, MaterialCatalog};
use asset_model::{
    BodyMeshCatalog, FpvMeshBuild, FpvMeshCatalog, ProjectileMeshBuild, WorldWeaponBuild,
    WorldWeaponCatalog,
};
use asset_transport::load_jobs::{self, JobKind};
use asset_transport::{
    LoadProgress, StageHandle, StageId, find_common_mp_for_envelope, find_runtime_common_mp,
    find_runtime_zone, find_zone_file_version, find_zone_for_tree, games_root, open_zone_shared,
    peek_zone_version,
};
use asset_world::{ClipCollision, WorldDraw};

pub use asset_world::WorldDrawPolicy;

mod atlas_worlds;
mod characters;
mod multiplayer;
mod region;
pub use atlas_worlds::AtlasLoad;
pub use atlas_worlds::atlas_load;
mod common_cache;
mod common_tables;
use common_tables::CommonTables;
mod common_walks;
mod map_common_payloads;
mod match_walk;

use common_cache::*;
use common_walks::*;

pub use common_cache::{
    CommonKey, CommonSet, ShellCommon, load_shell_common, prewarm_match_common,
    release_common_uploaded_texels,
};
pub use common_walks::{
    MatchMaterialSeed, apply_match_material_map, load_match_material_catalog,
    load_match_material_seed,
};
pub use match_walk::{load_prepared_match, load_prepared_match_with_atlas};

pub use frame::workers::{
    load_pool, load_workers, publish_process_cpus, spawn_load, use_process_cpus,
};

pub struct PreparedAtlasWorld {
    pub id: asset_core::atlas::WorldId,
    pub zone: String,
    pub collision: Arc<ClipCollision>,
    pub compass: crate::SessionCompass,
}

pub struct PreparedMatch {
    pub campaign_hud: Option<crate::CampaignHudCatalog>,
    pub profile: asset_core::RuntimeProfile,
    pub ui_images: asset_material::UiImagePublication,
    pub scripts: crate::ScriptSources,
    pub world: PreparedWorld,

    pub fx: asset_game::FxDefinitions,
    pub materials: crate::MatchMaterials,
    pub clip: Option<Arc<ClipCollision>>,
    pub atlas_worlds: Vec<PreparedAtlasWorld>,
    pub weapons: Arc<WeaponRegistry>,
    pub fpv_meshes: Arc<FpvMeshCatalog>,
    pub bodies: Arc<BodyMeshCatalog>,
    pub soldiers: asset_game::SoldierPresentations,
    pub world_weapons: WorldWeaponCatalog,

    pub projectile_meshes: asset_model::ProjectileMeshCatalog,
    pub xanims: Arc<XAnimCatalog>,
    pub destructible_death: Vec<crate::DestructibleDeathRow>,
    pub player_anim_sources: asset_anim::PlayerAnimSources,

    pub tracers: asset_game::TracerDefinitions,

    pub strings: LocalizeCatalog,
    pub report: Vec<String>,

    pub prepared_map: PreparedMap,

    pub pen_table: weapon_iw4::PenetrationDepthTable,
    pub pen_table_loaded: bool,
    pub lochit_table: Option<[f32; weapon_iw4::HITLOC_COUNT]>,

    pub xmodel_walk: crate::PreparedXModelWalkCensus,

    pub sound: Option<Result<asset_audio::SoundCatalog, String>>,
    pub sound_gaps: usize,
    pub script_sound_channels: Option<Vec<String>>,
    pub script_sound_aliases: Option<std::collections::BTreeMap<String, Option<bool>>>,
}

pub enum MatchLoadOutcome {
    Ready(Box<PreparedMatch>),
    Canceled,
    Refused(String),
}

mod atlas_dynents;
