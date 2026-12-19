use std::ops::Deref;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, OnceLock};

use asset_core::{FamilyId, ZoneOwner};
use asset_material::{MaterialCatalog, MaterialDefinitions};
use fastfile_iw4::{ScriptStrings, ZoneStream};

use crate::model_skel::{ModelSkel, capture_body_skel};
use crate::skel_catalog::{SkelCatalog, SkelEntry};
use crate::soldiers::{SoldierKits, body_has_tp_attach_bones, is_body_model, soldier_kits};

pub type BodyMeshEntry = SkelEntry<ModelSkel>;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct BodyMeshCatalog {
    inner: SkelCatalog<String, ModelSkel>,
    #[serde(skip)]
    kits_cache: OnceLock<SoldierKits>,
}

impl Deref for BodyMeshCatalog {
    type Target = SkelCatalog<String, ModelSkel>;
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct BodyMeshBuild {
    catalog: BodyMeshCatalog,
    #[serde(skip)]
    strings: ScriptStrings,
}

impl Deref for BodyMeshBuild {
    type Target = BodyMeshCatalog;
    fn deref(&self) -> &Self::Target {
        &self.catalog
    }
}

impl BodyMeshBuild {
    pub fn publish(mut self) -> BodyMeshCatalog {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        self.catalog
            .inner
            .bump_identity(&NEXT, "body product revision exhausted");
        self.catalog
    }
    pub fn set_strings(&mut self, strings: ScriptStrings) {
        self.strings = strings;
    }
    pub fn set_kits(&mut self, kits: SoldierKits) {
        self.catalog.kits_cache = OnceLock::from(kits);
    }
    pub fn resolve_materials(&mut self, materials: &MaterialDefinitions) {
        self.catalog.inner.resolve_materials(materials);
    }

    pub fn capture(&mut self, stream: &ZoneStream<'_>, materials: &MaterialCatalog) {
        let Some(geometry) = stream.xmodel() else {
            return;
        };
        if let Some(skel) = capture_body_skel(stream, &self.strings, geometry, Some(materials)) {
            self.insert_in(FamilyId::IW4, skel, Some(materials));
        }
    }

    pub fn insert(&mut self, skel: ModelSkel) {
        self.insert_captured(skel, None);
    }
    pub fn insert_captured(&mut self, skel: ModelSkel, materials: Option<&MaterialCatalog>) {
        self.insert_in(FamilyId::IW4, skel, materials);
    }

    pub fn insert_in(
        &mut self,
        namespace: FamilyId,
        skel: ModelSkel,
        materials: Option<&MaterialCatalog>,
    ) {
        self.catalog.kits_cache = OnceLock::new();
        let name = skel.name.clone();
        self.catalog.inner.insert_entry(
            name,
            BodyMeshEntry::from_skel(namespace, skel, materials),
            ZoneOwner::UNKNOWN,
            false,
        );
    }

    pub fn set_animation_reference(
        &mut self,
        name: &str,
        reference: Arc<xmodel_runtime::ModelPoseSrc>,
    ) -> bool {
        let Some(pose) = self
            .catalog
            .inner
            .get_by_mut(name)
            .and_then(|e| e.skel.pose.as_mut())
        else {
            return false;
        };
        pose.animation_reference = Some(reference);
        true
    }
}

impl BodyMeshCatalog {
    pub fn kits(&self) -> &SoldierKits {
        self.kits_cache.get_or_init(|| {
            let names: Vec<String> = self
                .inner
                .iter()
                .filter(|(name, entry)| {
                    !(is_body_model(name) || name.starts_with("body_"))
                        || body_has_tp_attach_bones(&entry.skel.bone_names)
                })
                .map(|(name, _)| name.clone())
                .collect();
            soldier_kits(&names)
        })
    }
}
