use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use asset_core::{FamilyId, FpvMeshIndex, ZoneOwner};
use asset_material::{MaterialCatalog, MaterialDefinitions};
use fastfile_iw4::{ScriptStrings, ZoneStream};

use crate::model_skel::{FpvSkel, capture_fpv_skel};
use crate::skel_catalog::{SkelCatalog, SkelEntry, SkelKey, require_ns};
use crate::{ModelKind, model_kind};

pub const VIEWHANDS_NAME: &str = "viewmodel_base_viewhands";

pub use crate::skel_catalog::TagViewBind;

pub type FpvMeshKey = SkelKey;
pub type FpvMeshEntry = SkelEntry<Arc<FpvSkel>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FpvHands {
    FromScript { namespace: FamilyId, name: String },
    FromKit { namespace: FamilyId, name: String },
    FromWeaponDef { namespace: FamilyId, name: String },
    GameDefault { namespace: FamilyId, name: String },
    Unresolved,
}

impl FpvHands {
    pub fn key(&self) -> Option<(FamilyId, &str)> {
        match self {
            Self::FromScript { namespace, name }
            | Self::FromKit { namespace, name }
            | Self::FromWeaponDef { namespace, name }
            | Self::GameDefault { namespace, name } => Some((*namespace, name.as_str())),
            Self::Unresolved => None,
        }
    }

    pub fn game_default(ns: FamilyId) -> Self {
        crate::model_family(ns).map_or(Self::Unresolved, |family| Self::GameDefault {
            namespace: ns,
            name: family.default_hands.to_owned(),
        })
    }

    pub fn resolve(
        catalog: &FpvMeshCatalog,
        map_ns: FamilyId,
        kit: Option<&crate::SoldierKit>,
        weapon_hand: Option<&str>,
        weapon_ns: FamilyId,
    ) -> Self {
        if let Some(kit) = kit {
            if let Some(name) = kit.arms.as_deref()
                && catalog.contains(map_ns, name)
            {
                return Self::FromKit {
                    namespace: map_ns,
                    name: name.to_owned(),
                };
            }
            let arm_names: Vec<&str> = catalog
                .names_in(map_ns)
                .filter(|n| crate::is_arms_model(n))
                .collect();
            let fallback = kit
                .body
                .starts_with("body_")
                .then(|| {
                    if let [only] = arm_names.as_slice() {
                        return Some((*only).to_owned());
                    }
                    let default = crate::model_family(map_ns)?.default_hands;
                    arm_names.contains(&default).then(|| default.to_owned())
                })
                .flatten();
            if let Some(name) = crate::arms_for_body(&kit.body, &arm_names).or(fallback)
                && catalog.contains(map_ns, &name)
            {
                return Self::FromKit {
                    namespace: map_ns,
                    name,
                };
            }
        }
        if let Some(name) = weapon_hand
            && weapon_ns == map_ns
            && catalog.contains(weapon_ns, name)
        {
            return Self::FromWeaponDef {
                namespace: weapon_ns,
                name: name.to_owned(),
            };
        }
        Self::Unresolved
    }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct FpvMeshCatalog {
    inner: SkelCatalog<SkelKey>,
    pub map_namespace: Option<FamilyId>,
}

impl Deref for FpvMeshCatalog {
    type Target = SkelCatalog<SkelKey>;
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct FpvMeshBuild {
    catalog: FpvMeshCatalog,
    capture_zone: ZoneOwner,
    #[serde(skip)]
    strings: ScriptStrings,
    capture_ns: Option<FamilyId>,
}

impl Deref for FpvMeshBuild {
    type Target = FpvMeshCatalog;
    fn deref(&self) -> &Self::Target {
        &self.catalog
    }
}

impl FpvMeshBuild {
    pub fn publish(mut self) -> FpvMeshCatalog {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        self.catalog
            .inner
            .bump_identity(&NEXT_ID, "fpv product revision exhausted");
        self.catalog
    }
    pub fn set_strings(&mut self, strings: ScriptStrings) {
        self.strings = strings;
    }
    pub fn set_capture_ns(&mut self, ns: FamilyId) {
        self.capture_ns = Some(ns);
    }
    pub fn set_capture_zone(&mut self, zone: ZoneOwner) {
        self.capture_zone = zone;
    }
    pub fn set_map_namespace(&mut self, ns: Option<FamilyId>) {
        self.catalog.map_namespace = ns;
    }
    pub fn resolve_materials(&mut self, materials: &MaterialDefinitions) {
        self.catalog.inner.resolve_materials(materials);
    }

    pub fn capture(&mut self, stream: &ZoneStream<'_>, materials: &MaterialCatalog) {
        let Some(geometry) = stream.xmodel() else {
            return;
        };
        let Some(name_ptr) = geometry.name else {
            return;
        };
        let Ok(name) = stream.cstr(name_ptr) else {
            return;
        };
        if model_kind(name) != Some(ModelKind::Fpv) {
            return;
        }
        if let Some(skel) = capture_fpv_skel(stream, &self.strings, geometry, Some(materials)) {
            self.insert_captured(skel, Some(materials));
        }
    }

    pub fn capture_shared(
        &mut self,
        ns: Option<FamilyId>,
        skel: &Arc<FpvSkel>,
        materials: &MaterialCatalog,
    ) {
        let ns = require_ns(ns.or(self.capture_ns));
        if crate::classify_model(ns, &skel.name) == Some(ModelKind::Fpv) {
            self.insert_in(ns, skel.clone(), Some(materials));
        }
    }

    pub fn insert_captured(&mut self, skel: FpvSkel, materials: Option<&MaterialCatalog>) {
        self.insert_in(require_ns(self.capture_ns), skel, materials);
    }

    pub fn insert_in(
        &mut self,
        ns: FamilyId,
        skel: impl Into<Arc<FpvSkel>>,
        materials: Option<&MaterialCatalog>,
    ) {
        let entry = FpvMeshEntry::from_skel(ns, skel.into(), materials);
        self.catalog
            .inner
            .insert_entry(entry.key(), entry, self.capture_zone, true);
    }

    pub fn absorb(&mut self, mut other: Self) -> usize {
        self.catalog
            .inner
            .merge_from(&mut other.catalog.inner, other.capture_zone, true)
    }
}

impl FpvMeshCatalog {
    pub fn hands(&self) -> Option<&FpvMeshEntry> {
        self.hands_in(FamilyId::IW4)
    }
    pub fn hands_in(&self, ns: FamilyId) -> Option<&FpvMeshEntry> {
        self.get_hands(&FpvHands::game_default(ns))
    }
    pub fn get_hands(&self, hands: &FpvHands) -> Option<&FpvMeshEntry> {
        let (ns, name) = hands.key()?;
        self.get(ns, name)
    }
    pub fn tag_view_count(&self) -> usize {
        self.inner
            .iter()
            .filter(|(_, e)| e.skel.tag_view.is_some())
            .count()
    }
    pub fn family_mesh(&self, index: FpvMeshIndex, family: FamilyId) -> Option<FpvMeshHandle> {
        crate::model_family(family)?;
        (self.identity() != 0 && self.get_at(index.order())?.namespace == family).then_some(
            FpvMeshHandle {
                index,
                owner: self.identity(),
                family,
            },
        )
    }
}

const SCOPE_ATTACH_TAGS: &[&str] = &[
    "tag_scope",
    "tag_acog",
    "tag_red_dot",
    "tag_reflex",
    "tag_hybrid",
    "tag_thermal",
    "tag_thermal_scope",
    "tag_eotech",
];

#[derive(Clone, Debug)]
pub struct FpvMount {
    pub model: FpvMeshIndex,
    pub parent_model: usize,
    pub tag: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AmmunitionVisualMode {
    Absent,
    Embedded { bone: u16 },
    Mounted,
}

#[derive(Clone, Debug)]
pub struct FpvMountPlan {
    pub gun: FpvMeshIndex,
    pub secondary_gun: Option<FpvMeshIndex>,
    pub attachments: Vec<FpvMount>,
    pub rocket: Option<FpvMount>,
    pub ammunition: AmmunitionVisualMode,
    pub ads_swaps: Vec<(usize, FpvMeshIndex)>,
}

impl FpvMountPlan {
    pub fn prepare_embedded_ammunition(
        &mut self,
        catalog: &FpvMeshCatalog,
    ) -> Result<(), FpvMountError> {
        let entry = catalog
            .get_at(self.gun.order())
            .ok_or_else(|| FpvMountError {
                model: format!("#{}", self.gun.order()),
                detail: "gun missing from FPV catalog",
            })?;
        let valid = entry.skel.pose.as_ref().is_some_and(|pose| {
            let count = entry.skel.bone_names.len();
            pose.num_bones == count
                && entry.skel.bones.len() == count
                && pose.num_root_bones > 0
                && pose.num_root_bones <= count
                && pose.parent_list.len() == count - pose.num_root_bones
                && (pose.num_root_bones..count).all(|bone| entry.skel.parent_of(bone).is_some())
                && entry.skel.vert_skin.iter().all(|skin| {
                    (0..4)
                        .filter(|&i| {
                            if i == 0 {
                                !skin.primary_is_zero()
                            } else {
                                skin.has_extra_weight(i)
                            }
                        })
                        .all(|i| usize::from(skin.bones[i]) < count)
                })
        });
        if !valid {
            return Err(FpvMountError {
                model: entry.skel.name.clone(),
                detail: "invalid embedded ammunition hierarchy or binding",
            });
        }
        let bone = entry
            .skel
            .bone_names
            .iter()
            .position(|name| name.eq_ignore_ascii_case("tag_clip"))
            .filter(|bone| *bone <= u8::MAX as usize)
            .filter(|bone| {
                entry.skel.vert_skin.iter().any(|skin| {
                    skin.bones
                        .iter()
                        .enumerate()
                        .filter(|&(i, _)| {
                            if i == 0 {
                                !skin.primary_is_zero()
                            } else {
                                skin.has_extra_weight(i)
                            }
                        })
                        .any(|(_, bound)| {
                            let mut current = Some(usize::from(*bound));
                            while let Some(index) = current {
                                if index == *bone {
                                    return true;
                                }
                                current = entry.skel.parent_of(index);
                            }
                            false
                        })
                })
            })
            .ok_or_else(|| FpvMountError {
                model: entry.skel.name.clone(),
                detail: "embedded ammunition has no bound geometry",
            })?;
        if entry.skel.pose.is_none() || self.rocket.is_some() {
            return Err(FpvMountError {
                model: entry.skel.name.clone(),
                detail: "invalid embedded ammunition structure",
            });
        }
        self.ammunition = AmmunitionVisualMode::Embedded { bone: bone as u16 };
        Ok(())
    }

    pub fn attachment_models(&self, ads: bool) -> impl Iterator<Item = FpvMeshIndex> + '_ {
        self.attachments.iter().enumerate().map(move |(at, mount)| {
            ads.then(|| self.ads_swaps.iter().find(|(swap, _)| *swap == at))
                .flatten()
                .map_or(mount.model, |&(_, model)| model)
        })
    }
}

#[derive(Clone, Debug)]
pub struct FpvMountError {
    pub model: String,
    pub detail: &'static str,
}

impl FpvMountError {
    fn new(model: impl Into<String>, detail: &'static str) -> Self {
        Self {
            model: model.into(),
            detail,
        }
    }
}

impl core::fmt::Display for FpvMountError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "FPV model `{}`: {}", self.model, self.detail)
    }
}

fn scope_attach_tag_name<'a>(gun_bones: &'a [String], scope_bones: &[String]) -> Option<&'a str> {
    if let Some(root) = scope_bones.first()
        && let Some(hit) = gun_bones
            .iter()
            .find(|name| name.eq_ignore_ascii_case(root))
    {
        return Some(hit.as_str());
    }
    for tag in SCOPE_ATTACH_TAGS {
        if scope_bones
            .iter()
            .any(|name| name.eq_ignore_ascii_case(tag))
            && let Some(hit) = gun_bones.iter().find(|name| name.eq_ignore_ascii_case(tag))
        {
            return Some(hit.as_str());
        }
    }
    gun_bones.iter().find_map(|name| {
        SCOPE_ATTACH_TAGS
            .iter()
            .copied()
            .find(|tag| name.eq_ignore_ascii_case(tag))
            .map(|_| name.as_str())
    })
}

fn require_posed<'a>(
    catalog: &'a FpvMeshCatalog,
    model: FpvMeshIndex,
    kind: &'static str,
) -> Result<&'a FpvSkel, FpvMountError> {
    let entry = catalog
        .get_at(model.order())
        .ok_or_else(|| FpvMountError::new(format!("#{}", model.order()), kind))?;
    if entry.skel.pose.is_none() {
        return Err(FpvMountError::new(&entry.skel.name, "has no pose source"));
    }
    Ok(&entry.skel)
}

pub fn plan_fpv_mounts(
    catalog: &FpvMeshCatalog,
    gun: FpvMeshIndex,
    attachments: &[FpvMeshIndex],
    rocket: Option<FpvMeshIndex>,
    on_gun_root: bool,
) -> Result<FpvMountPlan, FpvMountError> {
    let gun_skel = require_posed(catalog, gun, "gun missing from FPV catalog")?;
    let mut selected: Vec<FpvMount> = Vec::with_capacity(attachments.len());
    for &model in attachments {
        let skel = require_posed(catalog, model, "attachment missing from FPV catalog")?;
        let on_attachment = skel.bone_names.first().and_then(|root| {
            selected.iter().enumerate().rev().find_map(|(slot, mount)| {
                let bones = &catalog.get_at(mount.model.order())?.skel.bone_names;
                let hit = bones.iter().find(|name| name.eq_ignore_ascii_case(root))?;
                Some((slot + 2, hit.as_str()))
            })
        });
        let on_gun =
            || scope_attach_tag_name(&gun_skel.bone_names, &skel.bone_names).map(|tag| (1, tag));
        let root_on_gun = skel.bone_names.first().is_some_and(|root| {
            gun_skel
                .bone_names
                .iter()
                .any(|n| n.eq_ignore_ascii_case(root))
        });
        let gun_root = || {
            let tag = skel.mount_tag.as_deref().and_then(|tag| {
                gun_skel
                    .bone_names
                    .iter()
                    .find(|name| name.eq_ignore_ascii_case(tag))
            });
            on_gun_root
                .then(|| {
                    tag.or(gun_skel.bone_names.first())
                        .map(|bone| (1, bone.as_str()))
                })
                .flatten()
        };
        let joint = if on_gun_root {
            gun_root()
        } else if root_on_gun {
            on_gun()
        } else {
            on_attachment.or_else(on_gun)
        };
        let (parent_model, tag) = joint.ok_or_else(|| {
            FpvMountError::new(
                &skel.name,
                "no compatible mount on gun or earlier attachment",
            )
        })?;
        selected.push(FpvMount {
            model,
            parent_model,
            tag: tag.to_owned(),
        });
    }
    let rocket = rocket
        .map(|model| {
            let skel = require_posed(catalog, model, "rocket missing from FPV catalog")?;
            let tag = gun_skel
                .bone_names
                .iter()
                .find(|name| name.eq_ignore_ascii_case("tag_clip"))
                .ok_or_else(|| {
                    FpvMountError::new(&skel.name, "gun has no tag_clip rocket mount")
                })?;
            Ok(FpvMount {
                model,
                parent_model: 1,
                tag: tag.clone(),
            })
        })
        .transpose()?;
    Ok(FpvMountPlan {
        gun,
        secondary_gun: None,
        attachments: selected,
        ammunition: if rocket.is_some() {
            AmmunitionVisualMode::Mounted
        } else {
            AmmunitionVisualMode::Absent
        },
        rocket,
        ads_swaps: Vec::new(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FpvMeshHandle {
    index: FpvMeshIndex,
    owner: u64,
    family: FamilyId,
}
impl FpvMeshHandle {
    pub fn index(self) -> FpvMeshIndex {
        self.index
    }
    pub fn owner(self) -> u64 {
        self.owner
    }
    pub fn family(self) -> FamilyId {
        self.family
    }
}
