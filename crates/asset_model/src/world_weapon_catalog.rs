use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use asset_core::{FamilyId, ZoneOwner};
use asset_material::{MaterialCatalog, MaterialDefinitions};
use fastfile_iw4::{ScriptStrings, ZoneStream};

use crate::model_skel::{ModelSkel, capture_world_weapon_skel};
use crate::skel_catalog::{SkelCatalog, SkelEntry, SkelKey, require_ns};

pub type WorldWeaponKey = SkelKey;
pub type WorldWeaponEntry = SkelEntry<Arc<ModelSkel>>;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct WorldWeaponCatalog(pub(crate) SkelCatalog<SkelKey>);

impl Deref for WorldWeaponCatalog {
    type Target = SkelCatalog<SkelKey>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct WorldWeaponBuild {
    catalog: WorldWeaponCatalog,
    capture_zone: ZoneOwner,
    capture_ns: Option<FamilyId>,
    #[serde(skip)]
    strings: ScriptStrings,
}

impl Deref for WorldWeaponBuild {
    type Target = WorldWeaponCatalog;
    fn deref(&self) -> &Self::Target {
        &self.catalog
    }
}

impl WorldWeaponBuild {
    pub fn seal_identity(&mut self) -> u64 {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        self.catalog
            .0
            .seal_identity(&NEXT_ID, "world weapon product revision exhausted")
    }
    pub fn publish(mut self) -> WorldWeaponCatalog {
        self.seal_identity();
        self.catalog
    }
    pub fn set_strings(&mut self, strings: ScriptStrings) {
        self.strings = strings;
    }
    pub fn set_capture_zone(&mut self, zone: ZoneOwner) {
        self.capture_zone = zone;
    }
    pub fn set_capture_ns(&mut self, ns: FamilyId) {
        self.capture_ns = Some(ns);
    }
    pub fn resolve_materials(&mut self, materials: &MaterialDefinitions) {
        self.catalog.0.resolve_materials(materials);
    }

    pub fn capture(&mut self, stream: &ZoneStream<'_>, materials: &MaterialCatalog) {
        let Some(geometry) = stream.xmodel() else {
            return;
        };
        if let Some(skel) =
            capture_world_weapon_skel(stream, &self.strings, geometry, Some(materials))
        {
            self.insert_in(require_ns(self.capture_ns), skel, Some(materials));
        }
    }

    pub fn insert_captured(&mut self, skel: ModelSkel, materials: Option<&MaterialCatalog>) {
        self.insert_in(require_ns(self.capture_ns), skel, materials);
    }

    pub fn capture_shared(
        &mut self,
        ns: Option<FamilyId>,
        skel: &Arc<ModelSkel>,
        materials: &MaterialCatalog,
    ) {
        let ns = require_ns(ns.or(self.capture_ns));
        if crate::classify_model(ns, &skel.name) == Some(crate::ModelKind::WorldWeapon) {
            self.insert_in(ns, skel.clone(), Some(materials));
        }
    }

    pub fn insert_in(
        &mut self,
        ns: FamilyId,
        skel: impl Into<Arc<ModelSkel>>,
        materials: Option<&MaterialCatalog>,
    ) {
        self.catalog.0.clear_identity();
        let entry = WorldWeaponEntry::from_skel(ns, skel.into(), materials);
        self.catalog
            .0
            .insert_entry(entry.key(), entry, self.capture_zone, true);
    }

    pub fn absorb(&mut self, mut other: Self) -> usize {
        self.catalog.0.clear_identity();
        self.catalog
            .0
            .merge_from(&mut other.catalog.0, other.capture_zone, true)
    }
}
