use crate::asset_graph::DestructibleDeathRow;
use asset_anim::XAnimCatalog;
use asset_game::WeaponRegistry;
use asset_model::{BodyMeshCatalog, FpvMeshCatalog, WorldWeaponCatalog};

/// The one material population a prepared match owns, and the map-zone-local
/// index space that resolves into it.
///
/// Geometry keeps references — local material indices and, after the merge,
/// nothing else. The pool itself is never nested inside an optional product.
#[derive(Clone, Default)]
pub struct MatchMaterials {
    pub population: std::sync::Arc<asset_material::MaterialDefinitions>,

    pub common_profile_id: u64,

    pub products_id: u64,

    /// map-zone-local material index -> row in `population`
    pub map_ids: Vec<Option<usize>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PreparedGaps {
    pub lines: Vec<String>,
}

/// What the map itself declares about the match, captured once by the lane and
/// moved from there to its single owner in [`PreparedMap`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MapFacts {
    pub minimap_corners: Option<asset_world::MinimapCorners>,

    pub north_yaw: Option<f32>,

    pub airstrike_height: Option<f32>,

    pub compass: asset_world::MapCompassDeclaration,

    pub script_sound: asset_audio::MapScriptSoundFacts,

    pub team_settings: asset_game::MapTeamSettings,

    pub t5_teamset: Option<String>,

    pub objective_visuals: asset_game::ObjectiveVisuals,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreparedMap {
    pub content: std::sync::Arc<asset_core::MapContentDefinition>,
    pub zone: String,

    pub namespace: Option<asset_core::FamilyId>,
    pub spawns: Vec<asset_world::SpawnPoint>,

    pub facts: MapFacts,
    pub gaps: PreparedGaps,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Debug, Default)]
pub struct PreparedKillstreaks(pub Vec<String>);

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Debug, Default)]
pub struct PreparedWeapons(std::sync::Arc<WeaponRegistry>);

#[derive(Clone, Copy)]
pub struct BoundWeapons<'a>(&'a PreparedWeapons);

impl<'a> BoundWeapons<'a> {
    pub fn row(&self, row: u32) -> Option<asset_game::BoundWeapon<'a>> {
        self.0.registry().bind_published_row(row).ok()
    }

    pub fn registry(&self) -> &'a std::sync::Arc<WeaponRegistry> {
        self.0.registry()
    }
}

impl PreparedWeapons {
    pub fn registry(&self) -> &std::sync::Arc<WeaponRegistry> {
        &self.0
    }

    pub fn for_match(registry: std::sync::Arc<WeaponRegistry>) -> Self {
        Self(registry)
    }

    pub fn snapshot_weapon(&self, row: u32) -> Result<asset_game::BoundWeapon<'_>, &'static str> {
        self.bound().row(row).ok_or("unknown weapon handle")
    }

    pub fn bound(&self) -> BoundWeapons<'_> {
        BoundWeapons(self)
    }
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Debug, Default)]
pub struct MatchType10SoundHints(pub Vec<String>);

#[derive(Clone, Debug, Default)]
pub struct PreparedFpvMeshes(pub std::sync::Arc<FpvMeshCatalog>);

#[derive(Clone, Debug, Default)]
pub struct PreparedBodies(pub std::sync::Arc<BodyMeshCatalog>);

#[derive(Clone, Debug, Default)]
pub struct PreparedWorldWeapons(pub std::sync::Arc<WorldWeaponCatalog>);

#[derive(Clone, Debug, Default)]
pub struct PreparedProjectileMeshes(pub asset_model::ProjectileMeshCatalog);

#[derive(Clone, Debug, Default)]
pub struct PreparedXModelWalkCensus {
    pub walked_n: usize,

    pub unclassified_n: usize,

    pub projectile_names: Vec<String>,
}

impl PreparedXModelWalkCensus {
    pub fn projectile_walked_n(&self) -> usize {
        self.projectile_names.len()
    }

    pub fn projectile_names_csv(&self) -> String {
        self.projectile_names.join(",")
    }

    pub fn report_line(&self, source: &str) -> String {
        format!(
            "{source} XModels: {} unique names, {} unclassified (model_kind None); projectile_* walked: {} ({})",
            self.walked_n,
            self.unclassified_n,
            self.projectile_walked_n(),
            if self.projectile_names.is_empty() {
                "none".to_owned()
            } else {
                self.projectile_names_csv()
            }
        )
    }
}

#[derive(Clone, Debug)]
pub struct PreparedXAnims(
    pub std::sync::Arc<XAnimCatalog>,
    pub std::sync::Arc<asset_anim::PlayerAnimSources>,
    pub std::sync::Arc<asset_game::SoldierPresentations>,
);

impl PreparedXAnims {
    pub fn soldiers(&self) -> &asset_game::SoldierPresentations {
        &self.2
    }

    pub fn sources(&self) -> &asset_anim::PlayerAnimSources {
        &self.1
    }
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
pub struct PreparedSceneModels(pub asset_world::MapXModelSceneCatalog);

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
pub struct ActiveUiImages(pub asset_material::UiImagePublication);

#[derive(Clone, Debug, Default)]
pub struct PreparedDestructibleDeath(pub Vec<DestructibleDeathRow>);

#[derive(Clone, Debug, Default)]
pub struct PreparedLocalizedStrings(pub asset_game::LocalizeCatalog);

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Debug, Default)]
pub struct SessionCompass {
    pub namespace: Option<asset_core::FamilyId>,
    pub worlds: std::collections::BTreeMap<asset_core::atlas::WorldId, SessionCompass>,
    pub corners: Option<asset_world::MinimapCorners>,

    pub north_yaw: Option<f32>,

    pub declaration: asset_world::MapCompassDeclaration,
}

impl SessionCompass {
    pub fn at(&self, origin: [f32; 3]) -> Option<&Self> {
        let world = asset_core::atlas::WorldLayout.world_at(origin);
        if world == asset_core::atlas::WorldId::ROOT {
            Some(self)
        } else {
            self.worlds.get(&world)
        }
    }
}

impl crate::PreparedCapabilities {
    pub fn prepare(prepared: &crate::PreparedMatch) -> Self {
        let has_weapon = |namespace, predicate: fn(&str) -> bool| {
            (1..=prepared.weapons.len() as u32)
                .filter_map(|id| prepared.weapons.key_of(id))
                .any(|key| key.namespace == namespace && predicate(&key.name))
        };
        let effect_available = |owner: &str, name: &str| {
            crate::prepared_dependencies::effect_available(&prepared.fx, owner, name)
        };
        let sound_available = |key: &str| {
            crate::prepared_dependencies::sound_available(
                prepared.script_sound_aliases.as_ref(),
                key,
            )
        };
        Self::from_content(
            runtime_contracts::WorldProducts::from_walk(prepared.materials.products_id),
            &prepared.fx,
            prepared.scripts.fx_references(),
            asset_game::WeaponPresentationInputs {
                has_weapon: &has_weapon,
                effect_available: &effect_available,
                sound_available: &sound_available,
            },
        )
    }
}

/// Runtime publication of the prepared HUD catalog.
#[derive(Clone)]
pub struct CampaignHudCatalog(pub std::sync::Arc<asset_game::MenuCatalog>);

/// Runtime publication of the active session settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionTeamSettings(pub asset_game::MapTeamSettings);

/// Frontend catalog ownership, independent of loader data types.
#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Default)]
pub struct FrontendContent {
    pub menus: asset_game::MenuCatalog,
    pub strings: asset_game::LocalizeCatalog,
}

/// Immutable presentation catalogs of one installed session.
#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
pub struct SessionPresentation {
    pub strings: PreparedLocalizedStrings,
    pub campaign: Option<CampaignHudCatalog>,
    pub teams: SessionTeamSettings,
}

/// The immutable geometry and animation catalogs installed together.
#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
pub struct PreparedModelContent {
    pub bodies: PreparedBodies,
    pub fpv_meshes: PreparedFpvMeshes,
    pub world_weapons: PreparedWorldWeapons,
    pub projectiles: PreparedProjectileMeshes,
    pub animations: PreparedXAnims,
}
