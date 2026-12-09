use std::collections::HashSet;
use std::ops::Deref;
use std::sync::Arc;

use asset_core::{FamilyId, ZoneOwner};
use asset_material::{MaterialCatalog, MaterialDefinitions};
use fastfile_iw4::{ScriptStrings, ZoneStream};

use crate::model_kind;
use crate::model_skel::{ModelSkel, capture_untyped_skel};
use crate::skel_catalog::{SkelCatalog, SkelEntry, SkelKey, require_ns};

pub type ProjectileMeshKey = SkelKey;
pub type ProjectileMeshEntry = SkelEntry<Arc<ModelSkel>>;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ProjectileMeshCatalog(pub(crate) SkelCatalog<SkelKey>);

impl Deref for ProjectileMeshCatalog {
    type Target = SkelCatalog<SkelKey>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ProjectileMeshBuild {
    catalog: ProjectileMeshCatalog,
    capture_ns: Option<FamilyId>,
    #[serde(skip)]
    strings: ScriptStrings,
}

impl Deref for ProjectileMeshBuild {
    type Target = ProjectileMeshCatalog;
    fn deref(&self) -> &Self::Target {
        &self.catalog
    }
}

impl ProjectileMeshBuild {
    pub fn publish(self) -> ProjectileMeshCatalog {
        self.catalog
    }
    pub fn set_strings(&mut self, strings: ScriptStrings) {
        self.strings = strings;
    }
    pub fn set_capture_ns(&mut self, ns: FamilyId) {
        self.capture_ns = Some(ns);
    }
    pub fn resolve_materials(&mut self, materials: &MaterialDefinitions) {
        self.catalog.0.resolve_materials(materials);
    }

    pub fn capture_unclassified(&mut self, stream: &ZoneStream<'_>, materials: &MaterialCatalog) {
        let Some(geometry) = stream.xmodel() else {
            return;
        };
        let Some(name_ptr) = geometry.name else {
            return;
        };
        let Ok(name) = stream.cstr(name_ptr) else {
            return;
        };
        if model_kind(name).is_some() {
            return;
        }
        if let Some(skel) = capture_untyped_skel(stream, &self.strings, geometry, Some(materials)) {
            self.insert_in(require_ns(self.capture_ns), skel, Some(materials));
        }
    }

    pub fn absorb(&mut self, mut other: Self) {
        self.catalog
            .0
            .merge_from(&mut other.catalog.0, ZoneOwner::UNKNOWN, false);
    }

    pub fn insert_captured(&mut self, skel: ModelSkel, materials: Option<&MaterialCatalog>) {
        self.insert_in(require_ns(self.capture_ns), skel, materials);
    }

    pub fn capture_shared_unclassified(
        &mut self,
        skel: &Arc<ModelSkel>,
        materials: &MaterialCatalog,
    ) {
        let ns = require_ns(self.capture_ns);
        if crate::classify_model(ns, &skel.name).is_none() {
            self.insert_in(ns, skel.clone(), Some(materials));
        }
    }

    pub fn capture_shared(
        &mut self,
        ns: FamilyId,
        skel: &Arc<ModelSkel>,
        materials: &MaterialCatalog,
    ) {
        self.insert_in(ns, skel.clone(), Some(materials));
    }

    pub fn insert_in(
        &mut self,
        ns: FamilyId,
        skel: impl Into<Arc<ModelSkel>>,
        materials: Option<&MaterialCatalog>,
    ) {
        let entry = ProjectileMeshEntry::from_skel(ns, skel.into(), materials);
        self.catalog
            .0
            .insert_entry(entry.key(), entry, ZoneOwner::UNKNOWN, false);
    }

    pub fn keep_referenced(&mut self, hints: &HashSet<ProjectileMeshKey>) {
        self.catalog.0.retain_keys(|key| hints.contains(key));
    }

    pub fn absorb_world_weapon(&mut self, entry: &crate::WorldWeaponEntry) {
        self.catalog
            .0
            .insert_entry(entry.key(), entry.clone(), ZoneOwner::UNKNOWN, false);
    }
}

impl ProjectileMeshCatalog {
    pub fn report_line(&self) -> String {
        let mut names: Vec<String> = self.0.iter().map(|(k, _)| k.display()).collect();
        names.sort_unstable();
        format!(
            "common_mp projectile meshes: {} retained ({})",
            self.0.len(),
            if names.is_empty() {
                "none".to_owned()
            } else {
                names.join(",")
            }
        )
    }
}
