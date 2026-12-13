use super::{BuildCache, CamoMaterialSwaps, CamoMaterials};
use crate::presentation_anim::anim::fpv_rig::{
    FpvMaterialAdmission, FpvPlanKey, FpvSurfaceVerdict, PreparedFpvComposition, PreparedFpvPlan,
    PreparedFpvRig, compose_clip_tracks,
};
use crate::scene::TextureHandle;
use asset_anim::XAnimCatalog;
use asset_core::FamilyId;
use asset_game::{FpvSideAssemblies, WeaponAnimations, WeaponFpvFacts, WeaponRegistry};
use asset_material::runtime::RuntimeMaterialCatalog;
use asset_model::{FpvHands, FpvMeshCatalog};
use assets::FpvMeshIndex;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

type LazyRigKey = (usize, bool, Vec<Option<usize>>, Vec<Option<usize>>);

pub(super) struct FpvLazyRigBuilder {
    pub(super) owner: FpvPreparationOwner,
    pub(super) admission: FpvMaterialAdmission,
    tracks: BuildCache<(usize, usize), Option<Arc<[u16]>>>,
    plans: BuildCache<FpvPlanKey, Arc<PreparedFpvPlan>>,
    rigs: BuildCache<LazyRigKey, Arc<PreparedFpvRig>>,
    camouflages: BuildCache<(u32, usize), CamoMaterialSwaps>,
}

impl FpvLazyRigBuilder {
    pub(super) fn new(owner: FpvPreparationOwner, admission: FpvMaterialAdmission) -> Self {
        Self {
            owner,
            admission,
            tracks: BuildCache::new(),
            plans: BuildCache::new(),
            rigs: BuildCache::new(),
            camouflages: BuildCache::new(),
        }
    }

    pub(super) fn camo_swaps(&self, id: u32, gun: FpvMeshIndex) -> CamoMaterialSwaps {
        self.camouflages.get_or_build((id, gun.order()), || {
            let fpv = &self.owner.meshes;
            let admission = &self.admission;
            let Some(base) = fpv.get_at(gun.order()) else {
                return Arc::default();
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
                                let source =
                                    self.owner.materials.material_for_key(from).ok_or_else(
                                        || format!("source material missing: {from:?}"),
                                    )?;
                                let target =
                                    self.owner.materials.material_for_key(to).ok_or_else(|| {
                                        format!("target material missing: {to:?}")
                                    })?;
                                let row = admission
                                    .by_authored
                                    .get(&usize::from(target.asset_id.0))
                                    .ok_or_else(|| format!("target material refused: {to:?}"))?;
                                let material =
                                    admission.materials.get(*row as usize).ok_or_else(|| {
                                        format!("target material unavailable: {to:?}")
                                    })?;
                                swaps.insert(usize::from(source.asset_id.0), material.clone());
                            }
                        } else {
                            let (order, camo) = appearance
                                .view_model(fpv)
                                .ok_or_else(|| "appearance owner mismatch".to_owned())?;
                            if order == gun.order() {
                                return Ok(swaps);
                            }
                            if camo.skel.surfaces_for_lod(0) != base.skel.surfaces_for_lod(0)
                                || camo.skel.bone_names != base.skel.bone_names
                                || camo.skel.surface_vertex_ranges
                                    != base.skel.surface_vertex_ranges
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
                                    admission.verdict(order, surface)
                                else {
                                    return Err(format!("appearance surface refused: {surface}"));
                                };
                                let material =
                                    admission.materials.get(*row as usize).ok_or_else(|| {
                                        format!("appearance material unavailable: {surface}")
                                    })?;
                                swaps.entry(from).or_insert_with(|| material.clone());
                            }
                        }
                        Ok(swaps)
                    })();
                    (appearance.slot(), result)
                })
                .collect()
        })
    }

    fn clip_tracks(
        &self,
        composition: &PreparedFpvComposition,
        orders: &[Option<usize>],
        viewmodel: Option<&str>,
    ) -> Vec<Option<Arc<[u16]>>> {
        let registry = Arc::clone(&self.owner.weapons);
        let assembly = composition.assembly();
        let key = Arc::as_ptr(assembly) as usize;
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

    fn build_rig(
        &self,
        composition: &Arc<PreparedFpvComposition>,
        dual: bool,
        right: &[Option<usize>],
        left: &[Option<usize>],
        viewmodel: Option<&str>,
    ) -> Arc<PreparedFpvRig> {
        let key: LazyRigKey = (
            Arc::as_ptr(composition) as usize,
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
}

#[derive(Default)]
pub struct FpvRigSet {
    pub(super) builder: Option<Arc<FpvLazyRigBuilder>>,
    pub(super) right_orders: Arc<[Option<usize>]>,
    pub(super) left_orders: Arc<[Option<usize>]>,
    pub(super) has_left: bool,
    pub(super) viewmodel: Option<Arc<str>>,
    pub(super) bare_comp: Option<Arc<PreparedFpvComposition>>,
    pub(super) rocket_comp: Option<Arc<PreparedFpvComposition>>,
    pub(super) melee_comp: Option<Arc<PreparedFpvComposition>>,
    pub(super) ads_comp: Option<Arc<PreparedFpvComposition>>,
    pub(super) jammed_comp: Option<Arc<PreparedFpvComposition>>,
    pub(super) bare: [OnceLock<Arc<PreparedFpvRig>>; 2],
    pub(super) rocket: [OnceLock<Arc<PreparedFpvRig>>; 2],
    pub(super) melee: [OnceLock<Arc<PreparedFpvRig>>; 2],
    pub(super) ads: [OnceLock<Arc<PreparedFpvRig>>; 2],
    pub(super) jammed: [OnceLock<Arc<PreparedFpvRig>>; 2],
}

impl FpvRigSet {
    fn resolve<'a>(
        &self,
        comp: Option<&Arc<PreparedFpvComposition>>,
        cells: &'a [OnceLock<Arc<PreparedFpvRig>>; 2],
        dual: bool,
    ) -> Option<&'a Arc<PreparedFpvRig>> {
        if dual && !self.has_left {
            return None;
        }
        let comp = comp?;
        let builder = self.builder.as_ref()?;
        let hand = usize::from(dual);
        Some(cells[hand].get_or_init(|| {
            let left: &[Option<usize>] = if dual { &self.left_orders } else { &[] };
            builder.build_rig(
                comp,
                dual,
                &self.right_orders,
                left,
                self.viewmodel.as_deref(),
            )
        }))
    }

    pub fn pick(
        &self,
        rocket: bool,
        dual: bool,
        melee: bool,
        ads: bool,
        jammed: bool,
    ) -> Option<&Arc<PreparedFpvRig>> {
        if melee && let Some(rig) = self.resolve(self.melee_comp.as_ref(), &self.melee, dual) {
            return Some(rig);
        }
        if ads && let Some(rig) = self.resolve(self.ads_comp.as_ref(), &self.ads, dual) {
            return Some(rig);
        }
        if rocket && let Some(rig) = self.resolve(self.rocket_comp.as_ref(), &self.rocket, dual) {
            return Some(rig);
        }
        if jammed && let Some(rig) = self.resolve(self.jammed_comp.as_ref(), &self.jammed, dual) {
            return Some(rig);
        }
        self.resolve(self.bare_comp.as_ref(), &self.bare, dual)
    }
}

pub struct FpvWeaponView {
    pub weapon_id: u32,
    pub gun_name: String,
    pub gun_index: FpvMeshIndex,
    pub hands: FpvHands,
    pub hands_index: FpvMeshIndex,
    pub namespace: FamilyId,
    pub assemblies: FpvSideAssemblies,
    pub right: WeaponAnimations,
    pub left: Option<WeaponAnimations>,
    pub idle_name: Option<String>,
    pub rigs: FpvRigSet,
    pub(super) camos: OnceLock<CamoMaterialSwaps>,
}

impl FpvWeaponView {
    pub fn camo(&self, slot: u8) -> Result<Option<&CamoMaterials>, &str> {
        if slot == 0 {
            return Ok(None);
        }
        let camos = self.camos.get_or_init(|| {
            self.rigs
                .builder
                .as_ref()
                .map_or_else(Arc::default, |builder| {
                    builder.camo_swaps(self.weapon_id, self.gun_index)
                })
        });
        camos
            .iter()
            .find(|(own, _)| *own == slot)
            .ok_or("appearance slot unavailable")?
            .1
            .as_ref()
            .map(Some)
            .map_err(String::as_str)
    }
}

pub enum FpvWeaponSlot {
    Absent,
    Ready(Arc<FpvWeaponView>),
    Refused(Cow<'static, str>),
}

static ABSENT_SLOT: FpvWeaponSlot = FpvWeaponSlot::Absent;

pub struct FpvWeaponTable {
    pub(super) owner: FpvPreparationOwner,
    pub(super) facts: Vec<Option<WeaponFpvFacts>>,
    pub(super) hud_iris: Vec<bool>,
    pub(super) melee: Vec<u32>,
    pub(super) guns: Vec<Option<FpvMeshIndex>>,
    pub(super) slots: Vec<[FpvWeaponSlot; 2]>,
    pub(super) alternate_slots: HashMap<(u32, u32), [FpvWeaponSlot; 2]>,
    pub(super) script_slots: HashMap<(u32, u32, String), [FpvWeaponSlot; 2]>,
}

impl FpvWeaponTable {
    pub fn material_catalog(&self) -> &Arc<RuntimeMaterialCatalog> {
        &self.owner.materials
    }

    pub fn catalog_id(&self) -> u64 {
        self.owner.meshes.identity()
    }

    pub fn scope_donor(&self, held: u32) -> u32 {
        self.owner
            .weapon_visuals
            .iter()
            .find_map(|&(source, donor)| (source == held).then_some(donor))
            .unwrap_or_else(|| assets::viewmodel_scope_donor(held))
    }

    pub fn facts_of(&self, weapon: u32) -> Option<WeaponFpvFacts> {
        self.facts.get(weapon as usize).copied().flatten()
    }

    pub fn overlay_is_hud_iris(&self, weapon: u32) -> bool {
        self.hud_iris.get(weapon as usize).copied().unwrap_or(false)
    }

    pub fn melee_weapon_of(&self, weapon: u32) -> u32 {
        self.melee.get(weapon as usize).copied().unwrap_or(weapon)
    }

    pub fn gun_index(&self, weapon: u32) -> Option<FpvMeshIndex> {
        self.guns.get(weapon as usize).copied().flatten()
    }

    pub fn motion_tracker(&self, weapon: u32, parent: u32) -> bool {
        self.facts_of(weapon).is_some_and(|facts| {
            facts.motion_tracker
                || (facts.is_alternate()
                    && self
                        .facts_of(parent)
                        .is_some_and(|parent| parent.motion_tracker))
        })
    }

    pub fn bind<'a>(
        &'a self,
        weapons: &WeaponRegistry,
        meshes: &Arc<FpvMeshCatalog>,
        clips: &Arc<XAnimCatalog>,
        materials: &Arc<RuntimeMaterialCatalog>,
        images: &Arc<Vec<Option<TextureHandle>>>,
        atlas: Option<TextureHandle>,
    ) -> Result<BoundFpvTable<'a>, &'static str> {
        if self.owner.weapons.revision() != weapons.revision()
            || !Arc::ptr_eq(&self.owner.meshes, meshes)
            || !Arc::ptr_eq(&self.owner.clips, clips)
            || !Arc::ptr_eq(&self.owner.materials, materials)
            || !Arc::ptr_eq(&self.owner.images, images)
            || self.owner.atlas != atlas
        {
            return Err("FPV owner differs from prepared content");
        }
        Ok(BoundFpvTable(self))
    }

    fn slot_unchecked(
        &self,
        weapon: u32,
        parent: u32,
        axis: bool,
        viewmodel: Option<&str>,
    ) -> &FpvWeaponSlot {
        if self.owner.weapons.uses_script_viewmodels() {
            let parent = if self
                .facts_of(weapon)
                .is_some_and(|facts| facts.is_alternate())
            {
                parent
            } else {
                0
            };
            return viewmodel
                .and_then(|name| self.script_slots.get(&(weapon, parent, name.to_owned())))
                .map_or(&ABSENT_SLOT, |sides| &sides[usize::from(axis)]);
        }
        if parent != 0 && self.facts_of(weapon).is_some_and(|f| f.is_alternate()) {
            return self
                .alternate_slots
                .get(&(weapon, parent))
                .map_or(&ABSENT_SLOT, |s| &s[usize::from(axis)]);
        }
        self.slots
            .get(weapon as usize)
            .map_or(&ABSENT_SLOT, |sides| &sides[usize::from(axis)])
    }
}

#[derive(Clone)]
pub(super) struct FpvPreparationOwner {
    pub(super) weapon_visuals: Vec<(u32, u32)>,
    pub(super) materials: Arc<RuntimeMaterialCatalog>,
    pub(super) images: Arc<Vec<Option<TextureHandle>>>,
    pub(super) weapons: Arc<WeaponRegistry>,
    pub(super) meshes: Arc<FpvMeshCatalog>,
    pub(super) clips: Arc<XAnimCatalog>,
    pub(super) atlas: Option<TextureHandle>,
}

impl FpvPreparationOwner {
    pub(super) fn same(&self, other: &Self) -> bool {
        self.weapon_visuals == other.weapon_visuals && self.same_content(other)
    }

    pub(super) fn same_content(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.materials, &other.materials)
            && Arc::ptr_eq(&self.images, &other.images)
            && Arc::ptr_eq(&self.weapons, &other.weapons)
            && Arc::ptr_eq(&self.meshes, &other.meshes)
            && Arc::ptr_eq(&self.clips, &other.clips)
            && self.atlas == other.atlas
    }
}

pub struct BoundFpvTable<'a>(&'a FpvWeaponTable);

impl<'a> BoundFpvTable<'a> {
    pub fn slot(
        &self,
        weapon: asset_game::WeaponHandle,
        parent: Option<asset_game::WeaponHandle>,
        axis: bool,
        viewmodel: Option<&str>,
    ) -> Result<&'a FpvWeaponSlot, &'static str> {
        let registry = &self.0.owner.weapons;
        let weapon = registry
            .bind(weapon)
            .map_err(|_| "FPV owner differs from prepared content")?;
        let parent = parent
            .map(|p| registry.bind(p))
            .transpose()
            .map_err(|_| "FPV owner differs from prepared content")?;
        let id = weapon.wire_id();
        let parent_id = parent.map_or(0, |p| p.wire_id());
        if !registry.uses_script_viewmodels()
            && weapon.fpv_facts().is_some_and(|f| f.is_alternate())
            && parent_id != 0
            && !registry
                .alternate_fpv_pairs()
                .any(|pair| pair == (id, parent_id))
        {
            return Err("invalid alternate FPV parent");
        }
        Ok(self.0.slot_unchecked(id, parent_id, axis, viewmodel))
    }
}

pub struct FpvOwnerInputs<'w> {
    pub(crate) weapons: Option<&'w assets::PreparedWeapons>,
    pub(crate) models: Option<&'w assets::PreparedModelContent>,
    pub(crate) tess: Option<&'w crate::scene::TessMaterials>,
    pub(crate) lighting: Option<&'w crate::scene::WorldModelLightingAtlas>,
}

impl<'w> FpvOwnerInputs<'w> {
    pub(crate) fn from_state(
        scene: &'w crate::scene::RenderSceneState,
        assets: crate::presentation_anim::RenderAnimAssets<'w>,
    ) -> Self {
        Self {
            weapons: assets.weapons.map(|t| &**t),
            models: assets.models.map(|t| &**t),
            tess: Some(&*scene.tess_materials),
            lighting: scene.model_lighting_atlas.as_ref(),
        }
    }

    pub(crate) fn meshes(&self) -> Option<&assets::PreparedFpvMeshes> {
        self.models.map(|state| &state.fpv_meshes)
    }

    pub(crate) fn bind<'a>(&self, table: &'a FpvWeaponTable) -> Option<BoundFpvTable<'a>> {
        let tess = self.tess?;
        table
            .bind(
                self.weapons?.registry(),
                &self.meshes()?.0,
                &self.models?.animations.0,
                tess.catalog(),
                &tess.material_images,
                self.lighting.map(|atlas| atlas.image.clone()),
            )
            .ok()
    }
    pub(crate) fn handles(
        &self,
        weapon: u32,
        parent: u32,
    ) -> Option<(asset_game::WeaponHandle, Option<asset_game::WeaponHandle>)> {
        let bound = self.weapons?.bound();
        let weapon = bound.row(weapon)?.handle();
        let parent = if parent == 0 {
            None
        } else {
            Some(bound.row(parent)?.handle())
        };
        Some((weapon, parent))
    }
}
