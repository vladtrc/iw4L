use std::borrow::Borrow;
use std::collections::{BTreeSet, HashMap};
use std::hash::Hash;
use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use asset_core::{FamilyId, ZoneOwner};
use asset_material::{MaterialCatalog, MaterialDefinitions};
use fastfile_iw4::ScriptStrings;

use crate::asset_graph::{AssetEdge, capture_xmodel_material_slots, stamp_xmodel_material_edges};
use crate::model_skel::ModelSkel;

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SkelKey {
    pub namespace: FamilyId,
    pub name: String,
}

impl SkelKey {
    pub fn new(namespace: FamilyId, name: &str) -> Self {
        Self { namespace, name: name.to_ascii_lowercase() }
    }
    pub fn display(&self) -> String {
        format!("{}:xmodel/{}", self.namespace.as_str(), self.name)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TagViewBind {
    pub quat: [f32; 4],
    pub trans: [f32; 3],
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SkelEntry<S = Arc<ModelSkel>> {
    pub namespace: FamilyId,
    pub skel: S,
    pub material_keys: Vec<Option<asset_core::MaterialKey>>,
    pub material_edges: Vec<AssetEdge<crate::MaterialSpace>>,
}

impl<S: Borrow<ModelSkel>> SkelEntry<S> {
    pub(crate) fn from_skel(
        namespace: FamilyId,
        skel: S,
        materials: Option<&MaterialCatalog>,
    ) -> Self {
        let (material_keys, material_edges) = capture_xmodel_material_slots(
            &skel.borrow().surface_materials,
            materials.map(|c| &**c),
        );
        Self { namespace, skel, material_keys, material_edges }
    }

    pub fn key(&self) -> SkelKey {
        SkelKey::new(self.namespace, &self.skel.borrow().name)
    }

    pub(crate) fn resolve_materials(&mut self, materials: &MaterialDefinitions) {
        stamp_xmodel_material_edges(
            &mut self.material_keys,
            &mut self.material_edges,
            &self.skel.borrow().surface_materials,
            materials,
        );
    }

    pub fn material_present_name(&self, surface: usize) -> Option<&str> {
        self.material_edges
            .get(surface)?
            .is_bound()
            .then(|| Some(self.material_keys.get(surface)?.as_ref()?.name.as_str()))
            .flatten()
    }

    pub fn material_index(&self, surface: usize) -> Option<crate::MaterialIndex> {
        self.material_edges.get(surface)?.bound()
    }

    pub fn bone_count(&self) -> usize {
        self.skel.borrow().bones.len()
    }

    pub fn bone_names(&self) -> &[String] {
        &self.skel.borrow().bone_names
    }

    fn tag_bind(&self, slot: Option<usize>) -> Option<TagViewBind> {
        let b = self.skel.borrow().bones.get(slot?)?;
        Some(TagViewBind { quat: b.quat, trans: b.trans })
    }

    pub fn tag_view(&self) -> Option<TagViewBind> {
        self.tag_bind(self.skel.borrow().tag_view)
    }

    pub fn tag_weapon(&self) -> Option<TagViewBind> {
        self.tag_bind(self.skel.borrow().tag_weapon)
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SkelCatalog<K: Eq + Hash, S = Arc<ModelSkel>> {
    identity: u64,
    entries: Vec<SkelEntry<S>>,
    indices: HashMap<K, usize>,
    order: Vec<K>,
    zones: Vec<ZoneOwner>,
}

impl<K: Eq + Hash, S> Default for SkelCatalog<K, S> {
    fn default() -> Self {
        Self {
            identity: 0,
            entries: Vec::new(),
            indices: HashMap::new(),
            order: Vec::new(),
            zones: Vec::new(),
        }
    }
}

impl<K: Eq + Hash, S: Borrow<ModelSkel>> SkelCatalog<K, S> {
    pub fn identity(&self) -> u64 { self.identity }
    pub fn len(&self) -> usize { self.entries.len() }
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }
    pub fn get_at(&self, index: usize) -> Option<&SkelEntry<S>> { self.entries.get(index) }
    pub fn key_at(&self, index: usize) -> Option<&K> { self.order.get(index) }
    pub fn zone_of(&self, index: usize) -> ZoneOwner {
        self.zones.get(index).copied().unwrap_or(ZoneOwner::UNKNOWN)
    }
    pub fn iter(&self) -> impl Iterator<Item = (&K, &SkelEntry<S>)> {
        self.order.iter().zip(self.entries.iter())
    }

    pub(crate) fn get_by<Q: ?Sized + Hash + Eq>(&self, key: &Q) -> Option<&SkelEntry<S>>
    where
        K: Borrow<Q>,
    {
        self.indices.get(key).and_then(|&i| self.entries.get(i))
    }

    pub(crate) fn get_by_mut<Q: ?Sized + Hash + Eq>(&mut self, key: &Q) -> Option<&mut SkelEntry<S>>
    where
        K: Borrow<Q>,
    {
        let &i = self.indices.get(key)?;
        self.entries.get_mut(i)
    }

    pub(crate) fn insert_entry(
        &mut self,
        key: K,
        entry: SkelEntry<S>,
        zone: ZoneOwner,
        overwrite: bool,
    ) -> bool
    where
        K: Clone,
    {
        if let Some(&pos) = self.indices.get(&key) {
            if overwrite {
                self.zones[pos] = zone;
                self.entries[pos] = entry;
            }
            false
        } else {
            self.indices.insert(key.clone(), self.entries.len());
            self.order.push(key);
            self.zones.push(zone);
            self.entries.push(entry);
            true
        }
    }

    pub(crate) fn merge_from(
        &mut self,
        other: &mut Self,
        default_zone: ZoneOwner,
        overwrite: bool,
    ) -> usize
    where
        K: Clone,
    {
        let mut added = 0;
        let (order, entries, zones) = (
            std::mem::take(&mut other.order),
            std::mem::take(&mut other.entries),
            std::mem::take(&mut other.zones),
        );
        other.indices.clear();
        for (i, (key, entry)) in order.into_iter().zip(entries).enumerate() {
            let zone = zones.get(i).copied().unwrap_or(default_zone);
            if self.insert_entry(key, entry, zone, overwrite) {
                added += 1;
            }
        }
        added
    }

    pub(crate) fn retain_keys(&mut self, keep: impl Fn(&K) -> bool)
    where
        K: Clone,
    {
        let (order, entries, zones) = (
            std::mem::take(&mut self.order),
            std::mem::take(&mut self.entries),
            std::mem::take(&mut self.zones),
        );
        self.indices.clear();
        for (i, (key, entry)) in order.into_iter().zip(entries).enumerate() {
            if keep(&key) {
                self.insert_entry(key, entry, zones.get(i).copied().unwrap_or(ZoneOwner::UNKNOWN), true);
            }
        }
    }

    pub(crate) fn resolve_materials(&mut self, materials: &MaterialDefinitions) {
        for entry in &mut self.entries {
            entry.resolve_materials(materials);
        }
    }

    pub(crate) fn clear_identity(&mut self) { self.identity = 0; }

    pub(crate) fn seal_identity(&mut self, counter: &AtomicU64, msg: &'static str) -> u64 {
        if self.identity == 0 { self.bump_identity(counter, msg); }
        self.identity
    }

    pub(crate) fn bump_identity(&mut self, counter: &AtomicU64, msg: &'static str) -> u64 {
        self.identity = counter
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .expect(msg);
        self.identity
    }

    pub fn material_unresolved_hints(&self) -> Vec<&str> {
        let mut names = Vec::new();
        for entry in &self.entries {
            for (edge, key) in entry.material_edges.iter().zip(entry.material_keys.iter()) {
                if edge.is_unresolved()
                    && let Some(name) = key.as_ref().map(|k| k.name.as_str())
                    && !name.is_empty()
                    && !names.contains(&name)
                {
                    names.push(name);
                }
            }
        }
        names.sort_unstable();
        names
    }

    pub fn material_bound_zones(&self) -> String {
        crate::bound_zone_names(self.entries.iter().flat_map(|e| e.material_edges.iter()))
    }
}

impl<S: Borrow<ModelSkel>> SkelCatalog<SkelKey, S> {
    pub fn get(&self, ns: FamilyId, name: &str) -> Option<&SkelEntry<S>> {
        self.index_by_name(ns, name).and_then(|i| self.get_at(i))
    }
    pub fn index_by_name(&self, ns: FamilyId, name: &str) -> Option<usize> {
        self.indices.get(&SkelKey::new(ns, name)).copied()
    }
    pub fn name_at(&self, index: usize) -> Option<&str> {
        self.order.get(index).map(|k| k.name.as_str())
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.order.iter().map(|k| k.name.as_str())
    }
    pub fn names_in(&self, ns: FamilyId) -> impl Iterator<Item = &str> {
        self.order.iter().filter(move |k| k.namespace == ns).map(|k| k.name.as_str())
    }
    pub fn contains(&self, ns: FamilyId, name: &str) -> bool {
        self.indices.contains_key(&SkelKey::new(ns, name))
    }
    pub fn namespace_count(&self, ns: FamilyId) -> usize {
        self.order.iter().filter(|k| k.namespace == ns).count()
    }
    pub fn collide_name_count(&self) -> usize {
        let mut seen: HashMap<&str, BTreeSet<FamilyId>> = HashMap::new();
        for key in &self.order {
            seen.entry(key.name.as_str()).or_default().insert(key.namespace);
        }
        seen.values().filter(|families| families.len() >= 2).count()
    }
}

impl<S: Borrow<ModelSkel>> SkelCatalog<String, S> {
    pub fn get(&self, name: &str) -> Option<&SkelEntry<S>> { self.get_by(name) }
    pub fn names(&self) -> impl Iterator<Item = &str> { self.order.iter().map(String::as_str) }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SkelBuild<K: Eq + Hash, S = Arc<ModelSkel>> {
    pub(crate) catalog: SkelCatalog<K, S>,
    pub(crate) capture_zone: ZoneOwner,
    pub(crate) capture_ns: Option<FamilyId>,
    #[serde(skip)]
    pub(crate) strings: ScriptStrings,
}

impl<K: Eq + Hash, S> Default for SkelBuild<K, S> {
    fn default() -> Self {
        Self {
            catalog: SkelCatalog::default(),
            capture_zone: ZoneOwner::default(),
            capture_ns: None,
            strings: ScriptStrings::default(),
        }
    }
}

impl<K: Eq + Hash, S> Deref for SkelBuild<K, S> {
    type Target = SkelCatalog<K, S>;
    fn deref(&self) -> &Self::Target { &self.catalog }
}

impl<K: Eq + Hash + Clone, S: Borrow<ModelSkel>> SkelBuild<K, S> {
    pub fn publish(self) -> SkelCatalog<K, S> { self.catalog }
    pub fn set_strings(&mut self, strings: ScriptStrings) { self.strings = strings; }
    pub fn set_capture_zone(&mut self, zone: ZoneOwner) { self.capture_zone = zone; }
    pub fn set_capture_ns(&mut self, ns: FamilyId) { self.capture_ns = Some(ns); }
    pub fn resolve_materials(&mut self, materials: &MaterialDefinitions) {
        self.catalog.resolve_materials(materials);
    }
    pub fn merge(&mut self, mut other: Self, overwrite: bool) -> usize {
        self.catalog.merge_from(&mut other.catalog, other.capture_zone, overwrite)
    }
}

pub(crate) fn require_ns(ns: Option<FamilyId>) -> FamilyId {
    ns.expect("asset capture requires an explicit family")
}
