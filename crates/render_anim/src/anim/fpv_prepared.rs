use render_scene::TextureHandle;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, OnceLock, RwLock};

use asset_anim::XAnimCatalog;
use asset_game::{WEAPON_ANIM_SLOTS, WeaponAnimations, WeaponFpvFacts};
use asset_material::TS_COLOR_MAP;
use asset_model::FpvMeshCatalog;
use assets::{AssetEdge, FpvMeshIndex, PreparedWeapons};
use render_material::{RuntimeMaterialCatalog, RuntimeSortedMaterialTable};
use render_scene::{SmodelPassMaterial, TessMaterials, WorldModelLightingAtlas};

use crate::anim::fpv_rig::{
    FpvMandatoryRefusal, FpvMaterialAdmission, FpvPlanKey, FpvSurfaceVerdict,
    PreparedFpvComposition, PreparedFpvModel, PreparedFpvPlan, PreparedFpvRig, compose_clip_tracks,
};

type FpvLayoutCache = HashMap<(usize, Option<[u32; 6]>), Result<Arc<PreparedFpvModel>, String>>;

type CamoMaterialSwaps = Vec<(u8, Result<Arc<HashMap<usize, SmodelPassMaterial>>, String>)>;

const NO_COLOUR_MAP: &str = "technique samples no colour map";

#[path = "fpv_table.rs"]
mod table;
pub use table::FpvOwnerInputs;
use table::FpvPreparationOwner;
pub use table::{BoundFpvTable, FpvRigSet, FpvWeaponSlot, FpvWeaponTable, FpvWeaponView};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FpvPreparationStage {
    Admit,
    Layout,
    Weapons,
    Done,
}

// Only cache lookup/insertion holds the map lock. Independent keys build concurrently.
struct BuildCache<K, V>(RwLock<HashMap<K, Arc<OnceLock<V>>>>);

impl<K: Eq + std::hash::Hash, V: Clone> BuildCache<K, V> {
    fn new() -> Self {
        Self(RwLock::new(HashMap::new()))
    }

    fn len(&self) -> usize {
        self.0.read().unwrap().len()
    }

    fn get_or_build(&self, key: K, build: impl FnOnce() -> V) -> V {
        let existing = self.0.read().unwrap().get(&key).cloned();
        let cell =
            existing.unwrap_or_else(|| self.0.write().unwrap().entry(key).or_default().clone());
        cell.get_or_init(build).clone()
    }
}

struct WeaponBuild {
    sides: [FpvWeaponSlot; 2],
    counted: bool,
    report_refusals: bool,
}

type RigKey = (usize, bool, Vec<Option<usize>>, Vec<Option<usize>>);

struct FpvPreparationJob {
    owner: FpvPreparationOwner,
    stage: FpvPreparationStage,
    progress: Option<asset_transport::StageHandle>,
    work_total: u64,
    work_done: u64,

    models: Vec<usize>,
    next_model: usize,
    camouflage_materials: Vec<usize>,
    next_camouflage: usize,
    admission: FpvMaterialAdmission,
    image_cache: HashMap<u32, TextureHandle>,

    layouts_queue: Vec<(usize, Option<[u32; 6]>)>,
    layouts: FpvLayoutCache,

    alternate_queue: Vec<(u32, u32, Option<String>)>,
    compositions: BuildCache<usize, Result<Arc<PreparedFpvComposition>, String>>,
    tracks: BuildCache<(usize, usize), Option<Arc<[u16]>>>,
    rigs: BuildCache<RigKey, Arc<PreparedFpvRig>>,
    plans: BuildCache<FpvPlanKey, Arc<PreparedFpvPlan>>,
    camouflages: BuildCache<u32, CamoMaterialSwaps>,
    facts: Vec<Option<WeaponFpvFacts>>,
    model_swaps: HashMap<u32, u32>,
    hud_iris: Vec<bool>,
    melee: Vec<u32>,
    guns: Vec<Option<FpvMeshIndex>>,
    slots: Vec<[FpvWeaponSlot; 2]>,
    alternate_slots: HashMap<(u32, u32), [FpvWeaponSlot; 2]>,
    script_slots: HashMap<(u32, u32, String), [FpvWeaponSlot; 2]>,
    refused: Vec<String>,
}

struct PendingFpvTask {
    owner: FpvPreparationOwner,
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<(FpvPreparationOwner, Arc<FpvWeaponTable>)>,
}

#[derive(Default)]
pub struct PreparedFpv {
    pending: Option<PendingFpvTask>,
    table: Option<(FpvPreparationOwner, Arc<FpvWeaponTable>)>,
}

impl PreparedFpv {
    pub fn table(&self) -> Option<&Arc<FpvWeaponTable>> {
        self.table.as_ref().map(|(_, table)| table)
    }

    pub fn settled_for(&self, materials: &Arc<RuntimeMaterialCatalog>) -> bool {
        self.pending.is_none()
            && self
                .table()
                .is_some_and(|table| Arc::ptr_eq(table.material_catalog(), materials))
    }

    pub fn clear(&mut self) {
        if let Some(pending) = self.pending.take() {
            pending.cancel.store(true, Ordering::Relaxed);
        }
        self.table = None;
    }
}

impl Drop for PreparedFpv {
    fn drop(&mut self) {
        if let Some(pending) = self.pending.take() {
            pending.cancel.store(true, Ordering::Relaxed);
        }
    }
}

fn assembly_key(assembly: &Arc<asset_game::FpvAssembly>) -> usize {
    Arc::as_ptr(assembly) as usize
}

fn composition_key(composition: &Arc<PreparedFpvComposition>) -> usize {
    Arc::as_ptr(composition) as usize
}

#[path = "fpv_material.rs"]
mod material;
use material::{admit_material, admit_surface};

impl FpvPreparationJob {
    fn new(
        owner: FpvPreparationOwner,
        fpv: &FpvMeshCatalog,
        progress: Option<asset_transport::StageHandle>,
    ) -> Self {
        let registry = Arc::clone(&owner.weapons);
        let weapon_n = registry.len() as u32;
        let mut models: Vec<usize> = Vec::new();
        let mut seen_models: HashSet<usize> = HashSet::new();
        let mut layouts_queue: Vec<(usize, Option<[u32; 6]>)> = Vec::new();
        let mut seen_layouts: HashSet<(usize, Option<[u32; 6]>)> = HashSet::new();
        let mut seen_assemblies: HashSet<usize> = HashSet::new();
        for (id, parent, viewmodel) in (1..=weapon_n)
            .map(|id| (id, 0, None))
            .chain(
                registry
                    .alternate_fpv_pairs()
                    .map(|(id, parent)| (id, parent, None)),
            )
            .chain(
                registry
                    .script_fpv_variants()
                    .map(|(id, parent, name)| (id, parent, Some(name))),
            )
        {
            for axis in [false, true] {
                let Some(sides) =
                    registry.fpv_assemblies_for_viewmodel(id, parent, axis, viewmodel)
                else {
                    continue;
                };
                for assembly in std::iter::once(&sides.bare)
                    .chain(&sides.rocket)
                    .chain(&sides.melee)
                    .chain(&sides.ads)
                    .chain(&sides.jammed)
                {
                    if !seen_assemblies.insert(assembly_key(assembly)) {
                        continue;
                    }
                    for part in assembly.parts() {
                        let order = part.model.order();
                        if fpv.get_at(order).is_none() {
                            continue;
                        }
                        if seen_models.insert(order) {
                            models.push(order);
                        }
                        if seen_layouts.insert((order, part.hide)) {
                            layouts_queue.push((order, part.hide));
                        }
                    }
                }
            }
        }
        for id in 1..=weapon_n {
            for appearance in registry.appearances_of(id) {
                if let Some((order, _)) = appearance.view_model(fpv)
                    && seen_models.insert(order)
                {
                    models.push(order);
                }
            }
        }
        let mut camouflage_materials = HashSet::new();
        for id in 1..=weapon_n {
            for appearance in registry.appearances_of(id) {
                let Some(camo) = appearance.material_camouflage() else {
                    continue;
                };
                for (_, key) in &camo.materials {
                    if let Some(material) = owner.materials.material_for_key(key) {
                        camouflage_materials.insert(usize::from(material.asset_id.0));
                    }
                }
            }
        }
        let mut camouflage_materials: Vec<_> = camouflage_materials.into_iter().collect();
        camouflage_materials.sort_unstable();
        let work_total = (models.len()
            + camouflage_materials.len()
            + layouts_queue.len()
            + registry.alternate_fpv_pairs().count()
            + registry.script_fpv_variants().count()) as u64
            + u64::from(weapon_n);
        if let Some(stage) = &progress {
            stage.set_total(work_total);
        }
        let admission =
            FpvMaterialAdmission::new(Arc::clone(&owner.meshes), Arc::clone(&owner.materials));
        let mut model_swaps = fpv_model_swaps();
        model_swaps.extend(owner.weapon_visuals.iter().copied());
        Self {
            owner,
            stage: FpvPreparationStage::Admit,
            model_swaps,
            progress,
            work_total,
            work_done: 0,
            models,
            next_model: 0,
            camouflage_materials,
            next_camouflage: 0,
            admission,
            image_cache: HashMap::new(),
            layouts_queue,
            layouts: HashMap::new(),
            alternate_queue: {
                let mut pairs: Vec<_> = registry
                    .alternate_fpv_pairs()
                    .map(|(id, parent)| (id, parent, None))
                    .chain(
                        registry
                            .script_fpv_variants()
                            .map(|(id, parent, name)| (id, parent, Some(name.to_owned()))),
                    )
                    .collect();
                pairs.sort_unstable();
                pairs.reverse();
                pairs
            },
            compositions: BuildCache::new(),
            tracks: BuildCache::new(),
            rigs: BuildCache::new(),
            plans: BuildCache::new(),
            camouflages: BuildCache::new(),
            facts: Vec::with_capacity(weapon_n as usize + 1),
            hud_iris: Vec::with_capacity(weapon_n as usize + 1),
            melee: Vec::with_capacity(weapon_n as usize + 1),
            guns: Vec::with_capacity(weapon_n as usize + 1),
            slots: Vec::with_capacity(weapon_n as usize + 1),
            alternate_slots: HashMap::new(),
            script_slots: HashMap::new(),
            refused: Vec::new(),
        }
    }

    fn tick(&mut self) {
        self.work_done = self.work_done.saturating_add(1);
        if let Some(stage) = &self.progress {
            stage.set_completed(self.work_done.min(self.work_total));
        }
    }

    fn run_to_completion(
        &mut self,
        cancel: &AtomicBool,
        lighting: &WorldModelLightingAtlas,
    ) -> bool {
        let fpv = Arc::clone(&self.owner.meshes);
        let xanims = Arc::clone(&self.owner.clips);
        let materials = Arc::clone(&self.owner.materials);
        let images = Arc::clone(&self.owner.images);
        let mut steps: u32 = 0;
        let mut admit_start = std::time::Instant::now();
        let mut admit_ms = 0.0f32;
        let mut layout_ms = 0.0f32;
        let mut weapons_start: Option<std::time::Instant> = None;
        while self.stage != FpvPreparationStage::Done {
            if steps.is_multiple_of(64) && cancel.load(Ordering::Relaxed) {
                return false;
            }
            steps = steps.wrapping_add(1);
            match self.stage {
                FpvPreparationStage::Admit => {
                    self.admit_next(&fpv, &materials, &images, lighting);
                    if self.stage == FpvPreparationStage::Layout {
                        admit_ms = admit_start.elapsed().as_secs_f32() * 1000.0;
                        admit_start = std::time::Instant::now();
                    }
                }
                FpvPreparationStage::Layout => {
                    self.lay_out_all_parallel(&fpv, cancel);
                    if cancel.load(Ordering::Relaxed) {
                        return false;
                    }
                    layout_ms = admit_start.elapsed().as_secs_f32() * 1000.0;
                    weapons_start = Some(std::time::Instant::now());
                }
                FpvPreparationStage::Weapons => {
                    self.prepare_weapons_parallel(&fpv, &xanims, cancel);
                    if cancel.load(Ordering::Relaxed) {
                        return false;
                    }
                }
                FpvPreparationStage::Done => {}
            }
        }
        let weapons_ms = weapons_start.map_or(0.0, |t| t.elapsed().as_secs_f32() * 1000.0);
        diag::info!(
            Fpv,
            "fpv prepare breakdown: admit={admit_ms:.1}ms layout={layout_ms:.1}ms weapons={weapons_ms:.1}ms"
        );
        true
    }

    fn admit_next(
        &mut self,
        fpv: &FpvMeshCatalog,
        materials: &RuntimeMaterialCatalog,
        images: &[Option<TextureHandle>],
        lighting: &WorldModelLightingAtlas,
    ) {
        let Some(&order) = self.models.get(self.next_model) else {
            if let Some(&bound) = self.camouflage_materials.get(self.next_camouflage) {
                self.next_camouflage += 1;
                let name = materials.parts().materials[bound].name.as_str();
                admit_material(
                    materials,
                    images,
                    bound,
                    name,
                    lighting,
                    &mut self.admission,
                    &mut self.image_cache,
                );
                self.tick();
            } else {
                self.stage = FpvPreparationStage::Layout;
            }
            return;
        };
        self.next_model += 1;
        if let Some(entry) = fpv.get_at(order) {
            let verdicts = entry
                .skel
                .surfaces_for_lod(0)
                .map(|surface| {
                    let verdict = admit_surface(
                        materials,
                        images,
                        entry,
                        surface,
                        lighting,
                        &mut self.admission,
                        &mut self.image_cache,
                    );
                    (surface, verdict)
                })
                .collect();
            self.admission.record(order, verdicts);
        }
        self.tick();
    }

    fn lay_out_all_parallel(&mut self, fpv: &FpvMeshCatalog, cancel: &AtomicBool) {
        use rayon::prelude::*;
        let admission = &self.admission;
        // Hide masks only affect visibility, never the index or vertex ranges.
        // Build those arrays once per model and share them across all variants.
        let base_layouts = BuildCache::new();
        let built: Vec<_> = self
            .layouts_queue
            .par_iter()
            .map(|&(order, hide)| {
                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                let _alloc = diag::alloc_scope(diag::AllocTag::FirstPerson);
                let prepared = base_layouts
                    .get_or_build(order, || {
                        fpv.get_at(order)
                            .and_then(|entry| {
                                crate::anim::xmodel_pose::build_skin_layout(&entry.skel, 0, |_| {
                                    true
                                })
                            })
                            .map(Arc::new)
                            .ok_or_else(|| "skin layout refused the model".to_owned())
                    })
                    .and_then(|layout| {
                        PreparedFpvModel::build(fpv, order, hide.as_ref(), admission, &layout)
                            .map(Arc::new)
                            .map_err(|error| error.to_string())
                    });
                Some(((order, hide), prepared))
            })
            .collect();
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let count = built.len() as u64;
        self.layouts.reserve(built.len());
        for (key, value) in built.into_iter().flatten() {
            self.layouts.insert(key, value);
        }
        diag::info!(
            Fpv,
            "fpv layouts: {} hide variants share {} base layouts",
            self.layouts.len(),
            base_layouts.len()
        );
        self.work_done += count;
        if let Some(progress) = &self.progress {
            progress.set_completed(self.work_done.min(self.work_total));
        }
        self.stage = FpvPreparationStage::Weapons;
    }

    fn composition(
        &self,
        assembly: &Arc<asset_game::FpvAssembly>,
    ) -> Result<Arc<PreparedFpvComposition>, String> {
        let key = assembly_key(assembly);
        self.compositions.get_or_build(key, || {
            PreparedFpvComposition::compose(Arc::clone(assembly), |order, hide| {
                self.layouts
                    .get(&(order, hide))
                    .cloned()
                    .unwrap_or_else(
                        || Err("model missing from the first-person catalog".to_owned()),
                    )
            })
            .map(Arc::new)
        })
    }

    fn swap_composition(
        &self,
        target: &Arc<PreparedFpvComposition>,
        donor: &Arc<asset_game::FpvAssembly>,
    ) -> Result<Arc<PreparedFpvComposition>, String> {
        let donor = self.composition(donor)?;
        target.with_weapon_model(&donor).map(Arc::new)
    }

    fn clip_tracks(
        &self,
        composition: &PreparedFpvComposition,
        orders: &[Option<usize>],
        viewmodel: Option<&str>,
    ) -> Vec<Option<Arc<[u16]>>> {
        let registry = Arc::clone(&self.owner.weapons);
        let assembly = composition.assembly();
        let key = assembly_key(assembly);
        orders
            .iter()
            .map(|order| {
                let order = (*order)?;
                self.tracks.get_or_build((key, order), || {
                    let clip = self.owner.clips.clip_at(order)?;
                    compose_clip_tracks(
                        assembly,
                        order,
                        &clip,
                        registry.fpv_tracks_for_viewmodel(viewmodel)?,
                    )
                })
            })
            .collect()
    }

    fn rig(
        &self,
        composition: &Arc<PreparedFpvComposition>,
        dual: bool,
        right: &[Option<usize>],
        left: &[Option<usize>],
        viewmodel: Option<&str>,
    ) -> Arc<PreparedFpvRig> {
        let key: RigKey = (
            composition_key(composition),
            dual,
            right.to_vec(),
            left.to_vec(),
        );
        self.rigs.get_or_build(key, || {
            let tracks = [
                self.clip_tracks(composition, right, viewmodel),
                self.clip_tracks(composition, left, viewmodel),
            ];
            let plan = self
                .plans
                .get_or_build(PreparedFpvRig::plan_key(composition, dual), || {
                    Arc::new(PreparedFpvRig::build_plan(
                        composition,
                        dual,
                        &self.admission,
                    ))
                });
            Arc::new(PreparedFpvRig::build(
                Arc::clone(composition),
                plan,
                tracks,
                Arc::clone(&self.owner.meshes),
                [right, left].map(|orders| {
                    orders
                        .iter()
                        .map(|order| order.and_then(|order| self.owner.clips.clip_at(order)))
                        .collect()
                }),
            ))
        })
    }

    fn camo_swaps(&self, fpv: &FpvMeshCatalog, id: u32, gun: FpvMeshIndex) -> CamoMaterialSwaps {
        let Some(base) = fpv.get_at(gun.order()) else {
            return Vec::new();
        };
        let authored = |entry: &asset_model::FpvMeshEntry, surface: usize| {
            entry
                .material_edges
                .get(surface)
                .and_then(|edge| edge.bound_index())
        };
        self.owner
            .weapons
            .appearances_of(id)
            .into_iter()
            .map(|appearance| {
                let result = (|| {
                    if let asset_game::AppearanceModelStatus::DeclaredUnavailable {
                        source,
                        reason,
                    } = appearance.view_status()
                    {
                        return Err(format!("{source}: {reason:?}"));
                    }
                    let mut swaps = HashMap::new();
                    if let Some(camo) = appearance.material_camouflage() {
                        for (from, to) in &camo.materials {
                            let source = self
                                .owner
                                .materials
                                .material_for_key(from)
                                .ok_or_else(|| format!("source material missing: {from:?}"))?;
                            let target = self
                                .owner
                                .materials
                                .material_for_key(to)
                                .ok_or_else(|| format!("target material missing: {to:?}"))?;
                            let row = self
                                .admission
                                .by_authored
                                .get(&usize::from(target.asset_id.0))
                                .ok_or_else(|| format!("target material refused: {to:?}"))?;
                            let material =
                                self.admission.materials.get(*row as usize).ok_or_else(|| {
                                    format!("target material unavailable: {to:?}")
                                })?;
                            swaps.insert(usize::from(source.asset_id.0), material.clone());
                        }
                    } else {
                        let (order, camo) = appearance
                            .view_model(fpv)
                            .ok_or_else(|| "appearance owner mismatch".to_owned())?;
                        if order == gun.order() {
                            return Ok(Arc::new(swaps));
                        }
                        if camo.skel.surfaces_for_lod(0) != base.skel.surfaces_for_lod(0)
                            || camo.skel.bone_names != base.skel.bone_names
                            || camo.skel.surface_vertex_ranges != base.skel.surface_vertex_ranges
                            || camo.skel.surface_index_ranges != base.skel.surface_index_ranges
                            || camo.skel.positions != base.skel.positions
                            || !camo.skel.has_same_vertex_attributes(&base.skel)
                            || camo.skel.indices != base.skel.indices
                        {
                            return Err("appearance topology mismatch".to_owned());
                        }
                        for surface in base.skel.surfaces_for_lod(0) {
                            let from = authored(base, surface).ok_or_else(|| {
                                format!("base material unresolved: surface {surface}")
                            })?;
                            let to = authored(camo, surface).ok_or_else(|| {
                                format!("appearance material unresolved: surface {surface}")
                            })?;
                            if from == to {
                                continue;
                            }
                            let Some(FpvSurfaceVerdict::Admitted(row)) =
                                self.admission.verdict(order, surface)
                            else {
                                return Err(format!("appearance surface refused: {surface}"));
                            };
                            let material =
                                self.admission.materials.get(*row as usize).ok_or_else(|| {
                                    format!("appearance material unavailable: {surface}")
                                })?;
                            swaps.entry(from).or_insert_with(|| material.clone());
                        }
                    }
                    Ok(Arc::new(swaps))
                })();
                (appearance.slot(), result)
            })
            .collect()
    }

    fn prepare_weapons_parallel(
        &mut self,
        fpv: &FpvMeshCatalog,
        xanims: &XAnimCatalog,
        cancel: &AtomicBool,
    ) {
        use rayon::prelude::*;
        let registry = Arc::clone(&self.owner.weapons);
        let jobs: Vec<_> = (0..=registry.len() as u32)
            .map(|id| (id, 0, None))
            .chain(self.alternate_queue.drain(..).rev())
            .collect();
        for id in 0..=registry.len() as u32 {
            self.facts.push(
                registry
                    .bind_published_row(id)
                    .ok()
                    .and_then(|weapon| weapon.fpv_facts()),
            );
            self.hud_iris.push(registry.overlay_is_hud_iris(id));
            self.melee.push(registry.melee_weapon_of(id));
            self.guns.push(Self::gun_index(&registry, fpv, id));
        }
        let built: Vec<_> = assets::load_pool().install(|| {
            jobs.par_iter()
                .map(|(id, parent, viewmodel)| {
                    if cancel.load(Ordering::Relaxed) {
                        return None;
                    }
                    let _alloc = diag::alloc_scope(diag::AllocTag::FirstPerson);
                    let result =
                        self.prepare_weapon(fpv, xanims, *id, *parent, viewmodel.as_deref());
                    if result.as_ref().is_some_and(|result| result.counted) {
                        if let Some(progress) = &self.progress {
                            progress.advance(1);
                        }
                    }
                    result
                })
                .collect()
        });
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        // Indexed parallel collection retains the original base/alternate/script order.
        for ((id, parent, viewmodel), result) in jobs.into_iter().zip(built) {
            let Some(WeaponBuild {
                sides,
                counted,
                report_refusals,
            }) = result
            else {
                continue;
            };
            if counted {
                self.work_done += 1;
            }
            if report_refusals {
                for (axis, side) in sides.iter().enumerate() {
                    if let FpvWeaponSlot::Refused(cause) = side
                        && self.refused.len() < 16
                    {
                        self.refused.push(format!(
                            "{} ({}): {cause}",
                            registry.name_of(id),
                            if axis == 0 { "allies" } else { "axis" }
                        ));
                    }
                }
            }
            if !counted {
                self.slots.push(sides);
            } else if let Some(name) = viewmodel {
                self.script_slots.insert((id, parent, name), sides);
            } else if parent == 0 {
                self.slots.push(sides);
            } else {
                self.alternate_slots.insert((id, parent), sides);
            }
        }
        self.stage = FpvPreparationStage::Done;
    }

    fn gun_index(
        registry: &asset_game::WeaponRegistry,
        fpv: &FpvMeshCatalog,
        id: u32,
    ) -> Option<FpvMeshIndex> {
        registry
            .gun_xmodel_edge_of(id)
            .and_then(|edge| edge.bound_index())
            .filter(|&order| fpv.get_at(order).is_some())
            .map(FpvMeshIndex::from_order)
    }

    fn prepare_weapon(
        &self,
        fpv: &FpvMeshCatalog,
        xanims: &XAnimCatalog,
        id: u32,
        parent: u32,
        viewmodel: Option<&str>,
    ) -> Option<WeaponBuild> {
        let registry = Arc::clone(&self.owner.weapons);
        let gun = Self::gun_index(&registry, fpv, id);
        if id == 0 || (registry.uses_script_viewmodels() && viewmodel.is_none()) {
            return Some(WeaponBuild {
                sides: [FpvWeaponSlot::Absent, FpvWeaponSlot::Absent],
                counted: false,
                report_refusals: false,
            });
        }
        let Some(gun_index) = gun else {
            let cause = || {
                Cow::<'static, str>::Owned(format!(
                    "gunXModel[0] unresolved for weapon {weapon_id}",
                    weapon_id = id
                ))
            };
            let sides = [
                FpvWeaponSlot::Refused(cause()),
                FpvWeaponSlot::Refused(cause()),
            ];
            return Some(WeaponBuild {
                sides,
                counted: true,
                report_refusals: false,
            });
        };

        let right_edges = registry.sz_xanim_right_edges_of(id);
        let create_lr = registry
            .bind_published_row(id)
            .ok()
            .and_then(|weapon| weapon.fpv_facts())
            .is_some_and(|facts| facts.dual_animation());
        let right = if create_lr {
            WeaponAnimations::from_registry_edges(&registry, id, right_edges, xanims)
        } else {
            WeaponAnimations::from_registry(&registry, id, xanims)
        };
        let left_edges = registry.sz_xanim_left_edges_of(id);
        let left_idle_bound =
            left_edges.is_some_and(|edges| edges[asset_iw4::size::weap_anim::IDLE].is_bound());
        let left = (create_lr && left_idle_bound)
            .then(|| WeaponAnimations::from_registry_edges(&registry, id, left_edges, xanims));
        let idle_name = registry
            .sz_xanim_edges_of(id)
            .and_then(|row| row[asset_iw4::size::weap_anim::IDLE].bound_index())
            .and_then(|order| xanims.clip_at(order))
            .map(|clip| clip.name.clone());
        let Some(namespace) =
            registry.component_namespace_of(id, asset_game::WeaponComponent::ViewModel)
        else {
            return None;
        };
        let gun_name = fpv
            .get_at(gun_index.order())
            .map(|entry| entry.skel.name.clone())
            .unwrap_or_else(String::new);
        let camos = self
            .camouflages
            .get_or_build(id, || self.camo_swaps(fpv, id, gun_index));
        let right_orders: Vec<Option<usize>> = right.clip_orders().to_vec();
        let left_orders: Vec<Option<usize>> = left
            .as_ref()
            .map(|left| left.clip_orders().to_vec())
            .unwrap_or_else(Vec::new);
        debug_assert_eq!(right_orders.len(), WEAPON_ANIM_SLOTS);

        let source_edges = if create_lr {
            right_edges
        } else {
            registry.sz_xanim_edges_of(id)
        };
        let sources_match = source_edges
            .into_iter()
            .flatten()
            .chain(
                left.is_some()
                    .then_some(left_edges)
                    .flatten()
                    .into_iter()
                    .flatten(),
            )
            .filter_map(|edge| edge.bound_index())
            .all(|order| {
                let clip = xanims.clip_at(order);
                registry
                    .fpv_tracks_for_viewmodel(viewmodel.as_deref())
                    .is_some_and(|tracks| {
                        tracks.matches_clip(fpv.identity(), order, clip.as_deref())
                    })
            });
        let sides: [FpvWeaponSlot; 2] = [false, true].map(|axis| {
            if !sources_match {
                return FpvWeaponSlot::Refused(Cow::<'static, str>::Owned(format!(
                    "FPV dependency unresolved for weapon {weapon_id}: {role} `{name}`",
                    weapon_id = id,
                    role = "FPV track publication",
                    name = String::from("clip or mesh source differs from the prepared mapping")
                )));
            }
            let (Some((hands, hands_index)), Some(assemblies)) = (
                registry.fpv_hands_for(id, axis, viewmodel.as_deref()),
                registry.fpv_assemblies_for_viewmodel(id, parent, axis, viewmodel.as_deref()),
            ) else {
                return FpvWeaponSlot::Refused(Cow::<'static, str>::Owned(format!(
                    "FPV dependency unresolved for weapon {weapon_id}: {role} `{name}`",
                    weapon_id = id,
                    role = "FPV skeleton",
                    name = registry.fpv_assembly_gap_of(id, axis)
                )));
            };
            let bare = self.composition(&assemblies.bare);
            let rocket = assemblies
                .rocket
                .as_ref()
                .map(|rocket| self.composition(rocket));
            let (bare, rocket) = match (bare, rocket.transpose()) {
                (Ok(bare), Ok(rocket)) => (bare, rocket),
                (Err(error), _) | (_, Err(error)) => {
                    return FpvWeaponSlot::Refused(Cow::<'static, str>::Owned(format!(
                        "FPV dependency unresolved for weapon {weapon_id}: {role} `{name}`",
                        weapon_id = id,
                        role = "FPV layout",
                        name = error
                    )));
                }
            };
            let refusal: Option<FpvMandatoryRefusal> = bare
                .refusal()
                .or_else(|| rocket.as_ref().and_then(|rocket| rocket.refusal()))
                .cloned();
            if let Some(refusal) = refusal {
                return FpvWeaponSlot::Refused(Cow::<'static, str>::Owned(format!(
                    "FPV dependency unresolved for weapon {weapon_id}: {role} `{name}`",
                    weapon_id = id,
                    role = "FPV material",
                    name = refusal
                )));
            }
            let melee = match assemblies
                .melee
                .as_ref()
                .map(|assembly| self.composition(assembly))
                .transpose()
            {
                Ok(melee) => melee,
                Err(error) => {
                    return FpvWeaponSlot::Refused(Cow::<'static, str>::Owned(format!(
                        "FPV dependency unresolved for weapon {weapon_id}: {role} `{name}`",
                        weapon_id = id,
                        role = "melee FPV layout",
                        name = error
                    )));
                }
            };
            if let Some(refusal) = melee.as_ref().and_then(|composition| composition.refusal()) {
                return FpvWeaponSlot::Refused(Cow::<'static, str>::Owned(format!(
                    "FPV dependency unresolved for weapon {weapon_id}: {role} `{name}`",
                    weapon_id = id,
                    role = "melee FPV material",
                    name = refusal
                )));
            }
            let ads = match assemblies
                .ads
                .as_ref()
                .map(|assembly| self.composition(assembly))
                .transpose()
            {
                Ok(ads) => ads,
                Err(error) => {
                    return FpvWeaponSlot::Refused(Cow::<'static, str>::Owned(format!(
                        "FPV dependency unresolved for weapon {weapon_id}: {role} `{name}`",
                        weapon_id = id,
                        role = "ADS FPV layout",
                        name = error
                    )));
                }
            };
            if let Some(refusal) = ads.as_ref().and_then(|composition| composition.refusal()) {
                return FpvWeaponSlot::Refused(Cow::<'static, str>::Owned(format!(
                    "FPV dependency unresolved for weapon {weapon_id}: {role} `{name}`",
                    weapon_id = id,
                    role = "ADS FPV material",
                    name = refusal
                )));
            }
            let jammed = match assemblies
                .jammed
                .as_ref()
                .map(|assembly| self.composition(assembly))
                .transpose()
            {
                Ok(jammed) => jammed.filter(|composition| composition.refusal().is_none()),
                Err(_) => None,
            };
            let (bare, ads) = if let Some(&donor_id) = self.model_swaps.get(&id)
                && let Some(donor) =
                    registry.fpv_assemblies_for_viewmodel(donor_id, 0, axis, viewmodel.as_deref())
            {
                let swapped = self.swap_composition(&bare, &donor.bare).and_then(|bare| {
                    let ads = ads
                        .as_ref()
                        .map(|target| {
                            self.swap_composition(target, donor.ads.as_ref().unwrap_or(&donor.bare))
                        })
                        .transpose()?;
                    Ok((bare, ads))
                });
                match swapped {
                    Ok(swapped) => {
                        diag::info!(
                            Fpv,
                            "viewmodel geometry {} uses {}, native animations and sounds retained",
                            registry.name_of(id),
                            registry.name_of(donor_id)
                        );
                        swapped
                    }
                    Err(error) => {
                        diag::info!(
                            Fpv,
                            "viewmodel swap refused for {}: {error}",
                            registry.name_of(id)
                        );
                        (bare, ads)
                    }
                }
            } else {
                (bare, ads)
            };
            let mut rigs = FpvRigSet::default();
            if let Some(jammed) = &jammed {
                rigs.jammed[0] =
                    Some(self.rig(jammed, false, &right_orders, &[], viewmodel.as_deref()));
                if left.is_some() {
                    rigs.jammed[1] = Some(self.rig(
                        jammed,
                        true,
                        &right_orders,
                        &left_orders,
                        viewmodel.as_deref(),
                    ));
                }
            }
            rigs.bare[0] = Some(self.rig(&bare, false, &right_orders, &[], viewmodel.as_deref()));
            if left.is_some() {
                rigs.bare[1] = Some(self.rig(
                    &bare,
                    true,
                    &right_orders,
                    &left_orders,
                    viewmodel.as_deref(),
                ));
            }
            if let Some(rocket) = &rocket {
                rigs.rocket[0] =
                    Some(self.rig(rocket, false, &right_orders, &[], viewmodel.as_deref()));
                if left.is_some() {
                    rigs.rocket[1] = Some(self.rig(
                        rocket,
                        true,
                        &right_orders,
                        &left_orders,
                        viewmodel.as_deref(),
                    ));
                }
            }
            if let Some(melee) = &melee {
                rigs.melee[0] =
                    Some(self.rig(melee, false, &right_orders, &[], viewmodel.as_deref()));
                if left.is_some() {
                    rigs.melee[1] = Some(self.rig(
                        melee,
                        true,
                        &right_orders,
                        &left_orders,
                        viewmodel.as_deref(),
                    ));
                }
            }
            if let Some(ads) = &ads {
                rigs.ads[0] = Some(self.rig(ads, false, &right_orders, &[], viewmodel.as_deref()));
                if left.is_some() {
                    rigs.ads[1] = Some(self.rig(
                        ads,
                        true,
                        &right_orders,
                        &left_orders,
                        viewmodel.as_deref(),
                    ));
                }
            }
            FpvWeaponSlot::Ready(Arc::new(FpvWeaponView {
                gun_name: gun_name.clone(),
                gun_index,
                hands: hands.clone(),
                hands_index,
                namespace,
                assemblies: assemblies.clone(),
                right: right.clone(),
                left: left.clone(),
                idle_name: idle_name.clone(),
                rigs,
                camos: camos.clone(),
            }))
        });
        Some(WeaponBuild {
            sides,
            counted: true,
            report_refusals: true,
        })
    }

    fn finish(self) -> (FpvPreparationOwner, FpvWeaponTable) {
        for line in &self.refused {
            diag::info!(Fpv, "fpv refused before use: {line}");
        }
        diag::info!(
            Fpv,
            "fpv rigs: {} animation rigs share {} geometry plans",
            self.rigs.len(),
            self.plans.len()
        );
        let stage = self.progress;
        let table = FpvWeaponTable {
            owner: self.owner.clone(),
            facts: self.facts,
            hud_iris: self.hud_iris,
            melee: self.melee,
            guns: self.guns,
            slots: self.slots,
            alternate_slots: self.alternate_slots,
            script_slots: self.script_slots,
        };
        // The caches only coordinate construction; all live products are
        // owned by the table now. Release scratch before sampling stage RSS.
        drop((
            self.models,
            self.camouflage_materials,
            self.admission,
            self.image_cache,
            self.layouts_queue,
            self.layouts,
            self.alternate_queue,
            self.compositions,
            self.tracks,
            self.rigs,
            self.plans,
            self.camouflages,
            self.model_swaps,
            self.refused,
        ));
        if let Some(stage) = stage {
            stage.done();
        }
        (self.owner, table)
    }
}

fn fpv_model_swaps() -> HashMap<u32, u32> {
    let Ok(swaps) = std::env::var("IW4L_FPV_MODEL_SWAPS") else {
        return HashMap::new();
    };
    swaps
        .split(',')
        .filter_map(|pair| {
            let (source, donor) = pair.split_once('=')?;
            Some((source.trim().parse().ok()?, donor.trim().parse().ok()?))
        })
        .collect()
}

fn refused_table(
    owner: &FpvPreparationOwner,
    fpv: &FpvMeshCatalog,
    cause: Cow<'static, str>,
) -> FpvWeaponTable {
    let registry = &owner.weapons;
    let weapon_n = registry.len() as u32;
    let mut table = FpvWeaponTable {
        owner: owner.clone(),
        facts: Vec::with_capacity(weapon_n as usize + 1),
        hud_iris: Vec::with_capacity(weapon_n as usize + 1),
        melee: Vec::with_capacity(weapon_n as usize + 1),
        guns: Vec::with_capacity(weapon_n as usize + 1),
        slots: Vec::with_capacity(weapon_n as usize + 1),
        alternate_slots: HashMap::new(),
        script_slots: HashMap::new(),
    };
    for id in 0..=weapon_n {
        table.facts.push(
            registry
                .bind_published_row(id)
                .ok()
                .and_then(|weapon| weapon.fpv_facts()),
        );
        table.hud_iris.push(registry.overlay_is_hud_iris(id));
        table.melee.push(registry.melee_weapon_of(id));
        table.guns.push(
            registry
                .gun_xmodel_edge_of(id)
                .and_then(|edge| edge.bound_index())
                .filter(|&order| fpv.get_at(order).is_some())
                .map(FpvMeshIndex::from_order),
        );
        table.slots.push(if id == 0 {
            [FpvWeaponSlot::Absent, FpvWeaponSlot::Absent]
        } else {
            [
                FpvWeaponSlot::Refused(cause.clone()),
                FpvWeaponSlot::Refused(cause.clone()),
            ]
        });
    }
    table
}

pub struct PrepareFpvInputs<'w> {
    pub viewer: net::LocalPresentation<'w>,
    pub weapons: Option<&'w PreparedWeapons>,
    pub models: Option<&'w assets::PreparedModelContent>,
    pub tess: &'w TessMaterials,
    pub lighting: Option<&'w WorldModelLightingAtlas>,
    pub load: Option<&'w assets::LoadRuntime>,
}

pub fn prepare_fpv_compositions(inputs: PrepareFpvInputs<'_>, prepared: &mut PreparedFpv) {
    let PrepareFpvInputs {
        viewer,
        weapons,
        models,
        tess,
        lighting,
        load,
    } = inputs;
    let (Some(weapons), Some(fpv_meshes), Some(xanims)) = (
        weapons,
        models.map(|state| &state.fpv_meshes),
        models.map(|state| &state.animations),
    ) else {
        if prepared.table.is_some() || prepared.pending.is_some() {
            prepared.clear();
        }
        return;
    };
    if tess.material_images.is_empty() {
        return;
    }
    if let Some(pending) = &prepared.pending {
        match pending.rx.try_recv() {
            Ok((done_owner, table)) => {
                prepared.pending = None;
                prepared.table = Some((done_owner, table));
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                prepared.pending = None;
            }
        }
    }
    let sorted_ready = matches!(
        tess.catalog().parts().sorted_materials,
        RuntimeSortedMaterialTable::Ready { .. }
    );
    let owner = FpvPreparationOwner {
        weapon_visuals: viewer
            .snapshot()
            .into_iter()
            .flat_map(|snap| snap.weapon_visuals(viewer.client_id()))
            .collect(),
        materials: Arc::clone(tess.catalog()),
        images: Arc::clone(&tess.material_images),
        weapons: Arc::clone(weapons.registry()),
        meshes: Arc::clone(&fpv_meshes.0),
        clips: Arc::clone(&xanims.0),
        atlas: lighting.map(|atlas| atlas.image.clone()),
    };
    if prepared.pending.is_none()
        && prepared
            .table
            .as_ref()
            .is_some_and(|(settled, _)| settled.same(&owner))
    {
        return;
    }
    let restart = prepared
        .pending
        .as_ref()
        .is_none_or(|pending| !pending.owner.same(&owner));
    if restart {
        let previous = prepared
            .table
            .take()
            .filter(|(old, _)| old.same_content(&owner));
        prepared.clear();
        prepared.table = previous;
        let shared_refusal = if !sorted_ready {
            Some((
                Cow::Borrowed("FPV catalog missing"),
                "the material generation has no sorted table",
            ))
        } else if lighting.is_none() {
            Some((
                Cow::Borrowed("FPV hidden: ModelLightingCache atlas missing"),
                "no model lighting atlas in this world",
            ))
        } else {
            None
        };
        if let Some((cause, why)) = shared_refusal {
            diag::info!(
                Fpv,
                "fpv: {why} — every first-person weapon refused before Ready"
            );
            let table = Arc::new(refused_table(&owner, &fpv_meshes.0, cause));
            prepared.table = Some((owner, table));
            return;
        }
        let Some(lighting) = lighting else {
            return;
        };
        let progress = load
            .and_then(|state| state.process.as_ref())
            .filter(|process| !process.is_complete())
            .map(|process| {
                process
                    .progress
                    .begin(asset_transport::StageId::FirstPerson, None)
            });
        let lighting_copy = lighting.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let worker_owner = owner.clone();
        let (tx, rx) = mpsc::channel();
        prepared.pending = Some(PendingFpvTask { owner, cancel, rx });
        frame::workers::compute_pool().spawn(move || {
            let _alloc = diag::alloc_scope(diag::AllocTag::FirstPerson);
            let meshes = Arc::clone(&worker_owner.meshes);
            let mut job = FpvPreparationJob::new(worker_owner, &meshes, progress);
            if job.run_to_completion(&worker_cancel, &lighting_copy) {
                let (done_owner, table) = job.finish();
                let _ = tx.send((done_owner, Arc::new(table)));
            } else if let Some(stage) = job.progress {
                stage.cancel();
            }
        });
    }
}
