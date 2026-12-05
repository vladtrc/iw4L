use crate::anim::fpv_rig::PreparedFpvRig;
use asset_anim::XAnimCatalog;
use asset_core::FamilyId;
use asset_game::{FpvSideAssemblies, WeaponAnimations, WeaponFpvFacts, WeaponRegistry};
use asset_model::{FpvHands, FpvMeshCatalog};
use assets::FpvMeshIndex;
use render_material::RuntimeMaterialCatalog;
use render_scene::SmodelPassMaterial;
use render_scene::TextureHandle;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

type CamoMaterialSwaps = Vec<(u8, Result<Arc<HashMap<usize, SmodelPassMaterial>>, String>)>;

#[derive(Default)]
pub struct FpvRigSet {
    pub(super) bare: [Option<Arc<PreparedFpvRig>>; 2],
    pub(super) rocket: [Option<Arc<PreparedFpvRig>>; 2],
    pub(super) melee: [Option<Arc<PreparedFpvRig>>; 2],
    pub(super) ads: [Option<Arc<PreparedFpvRig>>; 2],
    pub(super) jammed: [Option<Arc<PreparedFpvRig>>; 2],
}

impl FpvRigSet {
    pub fn pick(
        &self,
        rocket: bool,
        dual: bool,
        melee: bool,
        ads: bool,
        jammed: bool,
    ) -> Option<&Arc<PreparedFpvRig>> {
        let hand = usize::from(dual);
        if melee && let Some(rig) = &self.melee[hand] {
            return Some(rig);
        }
        if ads && let Some(rig) = &self.ads[hand] {
            return Some(rig);
        }
        match (rocket, &self.rocket[hand]) {
            (true, Some(rig)) => Some(rig),
            _ if jammed && let Some(rig) = &self.jammed[hand] => Some(rig),
            _ => self.bare[hand].as_ref(),
        }
    }
}

pub struct FpvWeaponView {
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
    pub camos: CamoMaterialSwaps,
}

impl FpvWeaponView {
    pub fn camo(&self, slot: u8) -> Result<Option<&Arc<HashMap<usize, SmodelPassMaterial>>>, &str> {
        if slot == 0 {
            return Ok(None);
        }
        self.camos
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
    pub(crate) tess: Option<&'w render_scene::TessMaterials>,
    pub(crate) lighting: Option<&'w render_scene::WorldModelLightingAtlas>,
}

impl<'w> FpvOwnerInputs<'w> {
    pub(crate) fn from_state(
        scene: &'w render_scene::RenderSceneState,
        assets: crate::RenderAnimAssets<'w>,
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
