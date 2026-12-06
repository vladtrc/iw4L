//! The prepared first-person rig.
//!

use std::collections::HashMap;
use std::sync::Arc;

use glam::{Mat4, Quat, Vec3};
use crate::scene::SmodelPassMaterial;

use crate::presentation_anim::anim::fpv_pose::{
    FpvBoltFrame, FpvBoltTags, PosedClip, tag_camera_lens_local, tag_view_to_bevy_camera,
};
use crate::presentation_anim::anim::xmodel_pose::{FpvSurfOwner, SkinLayout};
use crate::presentation_anim::draw::FpvSurfaceDraw;
use anim_iw4::surface_hidden;
use anim_iw4::{Local, PartBits};
use asset_game::{FpvAssembly, FpvClipTracks, FpvPartRole, WeaponAnimSlot};
use asset_model::FpvMeshCatalog;
use xmodel_runtime::AnimInstance;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FpvSurfaceVerdict {
    Admitted(u32),
    Inapplicable(&'static str),
    Refused {
        material: String,
        cause: &'static str,
    },
}

pub(super) struct FpvMaterialAdmission {
    meshes: Arc<FpvMeshCatalog>,
    material_catalog: Arc<render_material::RuntimeMaterialCatalog>,
    pub(super) materials: Vec<SmodelPassMaterial>,
    pub(super) by_authored: HashMap<usize, u32>,
    verdicts: HashMap<usize, Vec<(usize, FpvSurfaceVerdict)>>,
}

impl FpvMaterialAdmission {
    pub(super) fn new(
        meshes: Arc<FpvMeshCatalog>,
        material_catalog: Arc<render_material::RuntimeMaterialCatalog>,
    ) -> Self {
        Self {
            meshes,
            material_catalog,
            materials: Vec::new(),
            by_authored: HashMap::new(),
            verdicts: HashMap::new(),
        }
    }

    pub(super) fn owns_materials(
        &self,
        materials: &render_material::RuntimeMaterialCatalog,
    ) -> bool {
        std::ptr::eq(self.material_catalog.as_ref(), materials)
    }

    pub fn record(&mut self, catalog_entry: usize, verdicts: Vec<(usize, FpvSurfaceVerdict)>) {
        self.verdicts.insert(catalog_entry, verdicts);
    }

    pub fn verdict(&self, catalog_entry: usize, surface: usize) -> Option<&FpvSurfaceVerdict> {
        self.verdicts
            .get(&catalog_entry)?
            .iter()
            .find(|(index, _)| *index == surface)
            .map(|(_, verdict)| verdict)
    }
}

#[derive(Clone, Copy, Debug)]
struct PreparedFpvSurface {
    index_start: u32,
    index_count: u32,
    material: u32,
    authored: usize,
    lens_named: bool,
}

pub struct PreparedFpvModel {
    hide: Option<[u32; 6]>,
    mesh_identity: u64,
    catalog_entry: usize,
    posed_surface_n: usize,
    packed_ok: bool,
    layout: SkinLayout,
    skin_shape: std::sync::OnceLock<Arc<render_frame::skinning::PackedSkinShape>>,
    surfaces: Vec<PreparedFpvSurface>,
    refusal: Option<FpvMandatoryRefusal>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FpvMandatoryRefusal {
    pub model: String,
    pub surface: usize,
    pub material: String,
    pub cause: &'static str,
}

impl core::fmt::Display for FpvMandatoryRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "{} surface {} `{}`: {}",
            self.model, self.surface, self.material, self.cause
        )
    }
}

#[derive(Debug)]
pub enum FpvRigError {
    Catalog(&'static str),
    Layout(&'static str),
}

impl core::fmt::Display for FpvRigError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Catalog(what) => write!(f, "{what} missing from the first-person catalog"),
            Self::Layout(what) => write!(f, "{what}"),
        }
    }
}

pub fn leftover_scope_surf_is_lens(name: &str) -> bool {
    name.contains("lens")
}

impl PreparedFpvModel {
    pub(super) fn build(
        catalog: &FpvMeshCatalog,
        catalog_entry: usize,
        hide: Option<&[u32; 6]>,
        admission: &FpvMaterialAdmission,
        base_layout: &SkinLayout,
    ) -> Result<Self, FpvRigError> {
        if catalog.identity() != admission.meshes.identity() {
            return Err(FpvRigError::Layout(
                "material admission belongs to another mesh publication",
            ));
        }
        if catalog.identity() == 0 {
            return Err(FpvRigError::Catalog("published mesh owner"));
        }
        let entry = catalog
            .get_at(catalog_entry)
            .ok_or(FpvRigError::Catalog("model"))?;
        let skel = &entry.skel;
        let lod_range = skel.surfaces_for_lod(0);
        let hidden = |surface: usize| {
            hide.is_some_and(|words| {
                skel.surface_part_bits
                    .get(surface)
                    .is_some_and(|bits| surface_hidden(bits, words, 0))
            })
        };
        let admitted = |surface: usize| match admission.verdict(catalog_entry, surface) {
            Some(FpvSurfaceVerdict::Admitted(row)) => Some(*row),
            _ => None,
        };
        let mut layout = base_layout.clone();
        for surface in &mut layout.surfaces {
            surface.visible &=
                !hidden(surface.surface_index) && admitted(surface.surface_index).is_some();
        }

        let mut refusal = None;
        for surface in lod_range.clone() {
            if hidden(surface) {
                continue;
            }
            if let Some(FpvSurfaceVerdict::Refused { material, cause }) =
                admission.verdict(catalog_entry, surface)
            {
                refusal = Some(FpvMandatoryRefusal {
                    model: skel.name.clone(),
                    surface,
                    material: material.clone(),
                    cause,
                });
                break;
            }
        }

        let mut surfaces = Vec::new();
        for surface in &layout.surfaces {
            if !surface.visible || surface.index_count == 0 {
                continue;
            }
            let Some(authored) = entry
                .material_edges
                .get(surface.surface_index)
                .and_then(|edge| edge.bound_index())
            else {
                continue;
            };
            let Some(material) = admitted(surface.surface_index) else {
                continue;
            };
            surfaces.push(PreparedFpvSurface {
                index_start: surface.index_start,
                index_count: surface.index_count,
                material,
                authored,
                lens_named: entry
                    .material_keys
                    .get(surface.surface_index)
                    .and_then(|key| Some(key.as_ref()?.name.as_str()))
                    .is_some_and(leftover_scope_surf_is_lens),
            });
        }
        Ok(Self {
            hide: hide.copied(),
            mesh_identity: catalog.identity(),
            catalog_entry,
            posed_surface_n: lod_range.len(),
            packed_ok: skel.packed_vertices.len() == skel.positions.len(),
            layout,
            skin_shape: Default::default(),
            surfaces,
            refusal,
        })
    }

    pub fn refusal(&self) -> Option<&FpvMandatoryRefusal> {
        self.refusal.as_ref()
    }
}

struct ComposedPart {
    model: Arc<PreparedFpvModel>,
    role: FpvPartRole,
    owner: FpvSurfOwner,
    bone_base: usize,
    model_swap: Option<Vec<(usize, Mat4)>>,
}

pub struct PreparedFpvComposition {
    assembly: Arc<FpvAssembly>,
    parts: Vec<ComposedPart>,
    refusal: Option<FpvMandatoryRefusal>,
}

fn surf_owner(role: FpvPartRole) -> FpvSurfOwner {
    match role {
        FpvPartRole::Hands => FpvSurfOwner::Hands,
        FpvPartRole::Gun | FpvPartRole::Knife => FpvSurfOwner::Gun,
        FpvPartRole::Attachment => FpvSurfOwner::Scope,
        FpvPartRole::Rocket => FpvSurfOwner::Rocket,
    }
}

impl PreparedFpvComposition {
    pub fn compose(
        assembly: Arc<FpvAssembly>,
        mut model_of: impl FnMut(usize, Option<[u32; 6]>) -> Result<Arc<PreparedFpvModel>, String>,
    ) -> Result<Self, String> {
        let mut parts = Vec::with_capacity(assembly.parts().len());
        let mut refusal = None;
        for part in assembly.parts() {
            let model = model_of(part.model.order(), part.hide)?;
            if model.mesh_identity != assembly.mesh_identity()
                || model.catalog_entry != part.model.order()
                || model.hide != part.hide
            {
                return Err("FPV model or hide layout differs from the prepared assembly".into());
            }
            if refusal.is_none() {
                refusal = model.refusal().cloned();
            }
            parts.push(ComposedPart {
                model,
                role: part.role,
                owner: surf_owner(part.role),
                bone_base: part.bone_base,
                model_swap: None,
            });
        }
        Ok(Self {
            assembly,
            parts,
            refusal,
        })
    }

    pub fn assembly(&self) -> &Arc<FpvAssembly> {
        &self.assembly
    }

    pub fn refusal(&self) -> Option<&FpvMandatoryRefusal> {
        self.refusal.as_ref()
    }

    pub(super) fn with_weapon_model(&self, donor: &Self) -> Result<Self, String> {
        use FpvPartRole::{Attachment, Gun};

        let visual = |part: &ComposedPart| matches!(part.role, Gun | Attachment);
        let native = self.assembly.dobj();
        let replacement = donor.assembly.dobj();
        let native_gun = self
            .parts
            .iter()
            .find(|part| part.role == Gun)
            .ok_or("native rig has no gun")?;
        let donor_gun = donor
            .parts
            .iter()
            .find(|part| part.role == Gun)
            .ok_or("donor rig has no gun")?;
        let native_rest = native.compose(&native.bind_locals(), Mat4::IDENTITY);
        let donor_rest = replacement.compose(&replacement.bind_locals(), Mat4::IDENTITY);
        let align = native_rest[native_gun.bone_base] * donor_rest[donor_gun.bone_base].inverse();

        let mut donor_parts = Vec::new();
        let mut source_bones = HashMap::new();
        let mut native_scopes = self.parts.iter().filter(|part| part.role == Attachment);
        for part in donor.parts.iter().filter(|part| visual(part)) {
            if let Some(refusal) = part.model.refusal() {
                return Err(refusal.to_string());
            }
            let slot = &replacement.models[replacement.bones[part.bone_base].model];
            let native_part = if part.role == Gun {
                Some(native_gun)
            } else {
                native_scopes.next()
            };
            let native_range = native_part.map(|part| {
                let slot = &native.models[native.bones[part.bone_base].model];
                slot.base..slot.base + slot.bone_count
            });
            let mut transforms = Vec::with_capacity(slot.bone_count);
            for index in slot.base..slot.base + slot.bone_count {
                let bone = &replacement.bones[index];
                let source = native_range
                    .clone()
                    .and_then(|mut range| range.find(|&i| native.bones[i].name == bone.name))
                    .or_else(|| {
                        bone.parent
                            .and_then(|parent| source_bones.get(&parent).copied())
                    })
                    .unwrap_or(native_gun.bone_base);
                source_bones.insert(index, source);
                let correction = native.bones[source].bind_world
                    * native_rest[source].inverse()
                    * align
                    * donor_rest[index]
                    * bone.bind_world.inverse();
                transforms.push((source, correction));
            }
            donor_parts.push(ComposedPart {
                model: Arc::clone(&part.model),
                role: part.role,
                owner: part.owner,
                bone_base: part.bone_base,
                model_swap: Some(transforms),
            });
        }
        let mut parts = Vec::with_capacity(self.parts.len());
        for part in &self.parts {
            if part.bone_base == native_gun.bone_base {
                parts.append(&mut donor_parts);
            }
            if !visual(part) {
                parts.push(ComposedPart {
                    model: Arc::clone(&part.model),
                    role: part.role,
                    owner: part.owner,
                    bone_base: part.bone_base,
                    model_swap: None,
                });
            }
        }
        let refusal = parts.iter().find_map(|part| part.model.refusal()).cloned();
        Ok(Self {
            assembly: Arc::clone(&self.assembly),
            parts,
            refusal,
        })
    }
}

pub fn compose_clip_tracks(
    assembly: &FpvAssembly,
    clip_index: usize,
    clip: &asset_anim::AnimClip,
    tracks: &FpvClipTracks,
) -> Option<Arc<[u16]>> {
    let composed = assembly.compose_tracks(clip_index, clip, tracks)?;
    Some(
        composed
            .into_iter()
            .map(|bone| {
                bone.and_then(|bone| u16::try_from(bone).ok())
                    .unwrap_or(FpvClipTracks::NONE)
            })
            .collect(),
    )
}

/// One model drawn for one hand. The same prepared model appears twice in a
/// dual-wield rig — once per hand — with a destination range of its own.
struct PlanSlot {
    hand: usize,
    part: usize,
    dest_base: usize,
}

pub(super) type FpvPlanKey = (bool, Vec<(usize, FpvSurfOwner)>);

pub(super) struct PreparedFpvPlan {
    slots: Vec<PlanSlot>,
    geometry: Arc<PreparedFpvGeometry>,
}

pub struct PreparedFpvGeometry {
    segments: Vec<(Arc<PreparedFpvModel>, u32)>,
    pub index_n: usize,
    pub surface_ranges: Vec<(u32, u32)>,
    pub materials: Vec<SmodelPassMaterial>,
    pub material_authored: Vec<usize>,
    pub draws: Vec<FpvSurfaceDraw>,
    pub dest_n: usize,
    pub packed_ok: bool,

    pub hands_plan_n: u32,
    pub gun_plan_n: u32,
    pub scope_plan_n: u32,
    pub scope_house_plan_n: u32,
    pub scope_lens_plan_n: u32,
    pub plan_draw_n: u32,
    pub plan_skip_n: u32,
}

impl PreparedFpvGeometry {
    pub fn write_indices(&self, out: &mut Vec<u32>) {
        out.clear();
        out.reserve(self.index_n);
        for (model, rebase) in &self.segments {
            out.extend(model.layout.indices.iter().map(|index| index + rebase));
        }
    }
}

pub struct FpvHandPose {
    generation: u64,
    skin: Vec<Mat4>,
    eye_from_world: Mat4,
    offset: Vec3,
    pub lens: Mat4,
    pub bolt: FpvBoltFrame,
}

pub struct PreparedFpvRig {
    meshes: Arc<FpvMeshCatalog>,
    clips: [Vec<Option<Arc<asset_anim::AnimClip>>>; 2],
    composition: Arc<PreparedFpvComposition>,
    generation: u64,
    parts: PartBits,
    tags: FpvBoltTags,
    secondary_tags: Option<FpvBoltTags>,
    plan: Arc<PreparedFpvPlan>,
    tracks: [Vec<Option<Arc<[u16]>>>; 2],
    hand_parts: Option<[PartBits; 2]>,
    pub geometry: Arc<PreparedFpvGeometry>,
}

const PLAYBACK_HALF_LIFE_SECS: f32 = 0.04;
const PLAYBACK_RETURN_SECS: f32 = 0.16;
// Allow a small forward gesture before pulling a foreign clip back toward the camera.
const FOREIGN_GUN_FORWARD_TRAVEL: f32 = 2.0;

/// A donor clip bound by bone name to the current viewmodel.
pub(crate) struct BorrowedAnimation {
    clip: Arc<asset_anim::AnimClip>,
    slot: usize,
    elapsed: f32,
    generation: u64,
    tracks: Vec<Option<usize>>,
    displayed: Option<Vec<Local>>,
    foreign_gun_root: Option<usize>,
    depth_offset: Vec3,
}

impl BorrowedAnimation {
    pub(crate) fn start(
        playback: &mut Option<Self>,
        rig: &PreparedFpvRig,
        slot: usize,
        clip: Arc<asset_anim::AnimClip>,
    ) -> Result<(), &'static str> {
        if !clip.duration().is_finite() || clip.duration() <= 0.0 {
            return Err("clip has no playable duration");
        }
        let tracks = rig
            .playback_tracks(slot, &clip)
            .ok_or("clip shares no bones with the held viewmodel")?;
        let (displayed, depth_offset) = playback
            .take()
            .filter(|old| old.generation == rig.generation())
            .map_or((None, Vec3::ZERO), |old| (old.displayed, old.depth_offset));
        let foreign_gun_root = rig.foreign_gun_root(&clip);
        *playback = Some(Self {
            clip,
            slot,
            elapsed: 0.0,
            generation: rig.generation(),
            tracks,
            displayed,
            foreign_gun_root,
            depth_offset,
        });
        Ok(())
    }

    pub(crate) fn advance(
        playback: &mut Option<Self>,
        rig: &PreparedFpvRig,
        dt: f32,
        right: &[PosedClip<'_>],
        left: &[PosedClip<'_>],
    ) -> Option<Result<FpvHandPose, String>> {
        let current = playback.as_mut()?;
        if current.elapsed >= current.clip.duration() + PLAYBACK_RETURN_SECS {
            *playback = None;
            return None;
        }
        if current.generation != rig.generation() {
            let Some(tracks) = rig.playback_tracks(current.slot, &current.clip) else {
                *playback = None;
                return None;
            };
            current.tracks = tracks;
            current.generation = rig.generation();
            current.displayed = None;
            current.foreign_gun_root = rig.foreign_gun_root(&current.clip);
            current.depth_offset = Vec3::ZERO;
        }
        let pose = current.pose(rig, dt, right, left);
        if pose.is_err() {
            *playback = None;
        }
        Some(pose)
    }

    fn pose(
        &mut self,
        rig: &PreparedFpvRig,
        dt: f32,
        right: &[PosedClip<'_>],
        left: &[PosedClip<'_>],
    ) -> Result<FpvHandPose, String> {
        let duration = self.clip.duration();
        let end = duration + PLAYBACK_RETURN_SECS;
        let next = (self.elapsed + dt).min(end);
        let native = || {
            if right.is_empty() {
                Ok(rig.composition.assembly.dobj().bind_locals())
            } else {
                rig.clip_locals(0, right, left, None)
            }
        };
        let displayed = match &mut self.displayed {
            Some(pose) => pose,
            slot @ None => slot.insert(native()?),
        };
        let (target, weight) = if next <= duration {
            let sample = PosedClip {
                node: self.slot,
                clip: &self.clip,
                time: next,
                weight: 1.0,
            };
            let target = rig.clip_locals(0, right, left, Some((&sample, &self.tracks)))?;
            (target, 1.0 - (-dt / PLAYBACK_HALF_LIFE_SECS).exp2())
        } else {
            // Reach the current controller pose exactly on the last transition frame.
            let start = self.elapsed.max(duration);
            (native()?, (next - start) / (end - start))
        };
        for (bone, target) in displayed.iter_mut().zip(target) {
            if weight >= 1.0 {
                *bone = target;
            } else {
                bone.translation = Vec3::from_array(bone.translation)
                    .lerp(Vec3::from_array(target.translation), weight)
                    .to_array();
                bone.rotation = Quat::from_array(bone.rotation)
                    .slerp(Quat::from_array(target.rotation), weight)
                    .to_array();
            }
        }
        self.elapsed = next;
        let mut pose = rig.pose_from_locals(0, Vec3::ZERO, displayed);
        if next <= duration
            && let Some(gun) = self.foreign_gun_root
            && !right.is_empty()
            && let Ok(reference) = native()
        {
            self.depth_offset = rig.foreign_depth_offset(gun, &reference, &pose);
        } else {
            // Carry the visible placement through a restart and the return to live animation.
            self.depth_offset *= 1.0 - weight;
        }
        if self.depth_offset != Vec3::ZERO {
            pose.offset += self.depth_offset;
            for bone in &mut pose.bolt.bones {
                bone.w_axis += self.depth_offset.extend(0.0);
            }
        }
        Ok(pose)
    }
}

fn unpack_tracks(tracks: &[u16]) -> Vec<Option<usize>> {
    tracks
        .iter()
        .map(|&bone| (bone != FpvClipTracks::NONE).then_some(usize::from(bone)))
        .collect()
}

fn is_ads_overlay(slot: usize) -> bool {
    slot == WeaponAnimSlot::AdsUp.index() || slot == WeaponAnimSlot::AdsDown.index()
}

impl PreparedFpvRig {
    fn foreign_gun_root(&self, clip: &asset_anim::AnimClip) -> Option<usize> {
        if self
            .clips
            .iter()
            .flatten()
            .flatten()
            .any(|own| std::ptr::eq(own.as_ref(), clip))
        {
            return None;
        }
        self.composition
            .assembly
            .parts()
            .iter()
            .find(|part| part.role == FpvPartRole::Gun)
            .map(|part| part.bone_base)
    }

    fn foreign_depth_offset(&self, gun: usize, native: &[Local], played: &FpvHandPose) -> Vec3 {
        let assembly = &self.composition.assembly;
        let world = assembly.dobj().compose(native, Mat4::IDENTITY);
        let camera = assembly.camera_bone().unwrap_or(assembly.view_bone());
        let native_from_world = tag_view_to_bevy_camera() * world[camera].inverse();
        let native_z = native_from_world
            .transform_point3(world[gun].w_axis.truncate())
            .z;
        let played_z = played
            .lens
            .inverse()
            .transform_point3(played.bolt.bones[gun].w_axis.truncate())
            .z;

        // Bevy looks down -Z. Apply the excess along the lens axis to the whole assembly.
        let excess = native_z - played_z - FOREIGN_GUN_FORWARD_TRAVEL;
        if excess.is_finite() && excess > 0.0 {
            played.lens.z_axis.truncate() * excess
        } else {
            Vec3::ZERO
        }
    }

    fn playback_tracks(
        &self,
        slot: usize,
        clip: &asset_anim::AnimClip,
    ) -> Option<Vec<Option<usize>>> {
        let tracks = if self.owns_clip(0, slot, clip) {
            unpack_tracks(self.tracks[0].get(slot)?.as_deref()?)
        } else {
            self.composition.assembly.dobj().tracks_for(clip)
        };
        tracks.iter().any(Option::is_some).then_some(tracks)
    }

    /// A plan holding this generation is a plan whose indices, ranges,
    /// materials and draws are this rig's.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Geometry does not depend on the clip set, bone mapping or attachment
    /// transforms, only on the ordered models, surface roles and hand count.
    pub(super) fn plan_key(composition: &PreparedFpvComposition, dual: bool) -> FpvPlanKey {
        (
            dual && !composition.assembly.combined_hands(),
            composition
                .parts
                .iter()
                .map(|part| (Arc::as_ptr(&part.model) as usize, part.owner))
                .collect(),
        )
    }

    pub(super) fn build_plan(
        composition: &PreparedFpvComposition,
        dual: bool,
        admission: &FpvMaterialAdmission,
    ) -> PreparedFpvPlan {
        assert_eq!(
            composition.assembly.mesh_identity(),
            admission.meshes.identity()
        );
        let parts_n = composition.parts.len();

        // Every hand's view hands first, then every hand's gun and whatever
        // hangs off it.
        let hand_n = if dual && !composition.assembly.combined_hands() {
            2
        } else {
            1
        };
        let mut order: Vec<(usize, usize)> = Vec::new();
        for hand in 0..hand_n {
            order.push((hand, 0));
        }
        for hand in 0..hand_n {
            for part in 1..parts_n {
                // The scope and the rocket hang off the right gun only.
                if hand == 1 && part != 1 {
                    continue;
                }
                order.push((hand, part));
            }
        }

        let mut geometry = PreparedFpvGeometry {
            segments: Vec::with_capacity(order.len()),
            index_n: 0,
            surface_ranges: Vec::new(),
            materials: Vec::new(),
            material_authored: Vec::new(),
            draws: Vec::new(),
            dest_n: 0,
            packed_ok: true,
            hands_plan_n: 0,
            gun_plan_n: 0,
            scope_plan_n: 0,
            scope_house_plan_n: 0,
            scope_lens_plan_n: 0,
            plan_draw_n: 0,
            plan_skip_n: 0,
        };
        let mut slots: Vec<PlanSlot> = Vec::with_capacity(order.len());
        let mut material_key: HashMap<usize, u32> = HashMap::new();
        let mut dest_base = 0usize;
        let mut posed_surface_n = 0usize;
        for (hand, part_index) in order {
            let part = &composition.parts[part_index];
            let model = &part.model;
            posed_surface_n += model.posed_surface_n;
            geometry.packed_ok &= model.packed_ok;
            let index_base = geometry.index_n as u32;
            for surface in &model.surfaces {
                let Some(material) = admission.materials.get(surface.material as usize) else {
                    continue;
                };
                let is_scope = part.owner == FpvSurfOwner::Scope;
                let is_lens = is_scope && surface.lens_named;
                let range_index = geometry.surface_ranges.len() as u32;
                geometry
                    .surface_ranges
                    .push((index_base + surface.index_start, surface.index_count));
                let material_index = *material_key.entry(surface.authored).or_insert_with(|| {
                    let index = geometry.materials.len() as u32;
                    geometry.materials.push(material.clone());
                    geometry.material_authored.push(surface.authored);
                    index
                });
                geometry.draws.push(FpvSurfaceDraw {
                    surface: range_index,
                    material: material_index,
                    is_scope: is_scope && !is_lens,
                });
                if hand == 0 {
                    match part.owner {
                        FpvSurfOwner::Hands => geometry.hands_plan_n += 1,
                        _ => geometry.gun_plan_n += 1,
                    }
                }
                if is_scope {
                    geometry.scope_plan_n += 1;
                    if is_lens {
                        geometry.scope_lens_plan_n += 1;
                    } else {
                        geometry.scope_house_plan_n += 1;
                    }
                }
            }
            geometry
                .segments
                .push((Arc::clone(model), dest_base as u32));
            geometry.index_n += model.layout.indices.len();
            slots.push(PlanSlot {
                hand,
                part: part_index,
                dest_base,
            });
            dest_base += model.layout.dest_vertex_n;
        }
        geometry.dest_n = dest_base;
        geometry.plan_draw_n = geometry.draws.len() as u32;
        geometry.plan_skip_n = posed_surface_n.saturating_sub(geometry.draws.len()) as u32;

        geometry.surface_ranges.shrink_to_fit();
        geometry.materials.shrink_to_fit();
        geometry.material_authored.shrink_to_fit();
        geometry.draws.shrink_to_fit();
        PreparedFpvPlan {
            slots,
            geometry: Arc::new(geometry),
        }
    }

    pub(super) fn build(
        composition: Arc<PreparedFpvComposition>,
        plan: Arc<PreparedFpvPlan>,
        tracks: [Vec<Option<Arc<[u16]>>>; 2],
        meshes: Arc<FpvMeshCatalog>,
        clips: [Vec<Option<Arc<asset_anim::AnimClip>>>; 2],
    ) -> Self {
        assert_eq!(composition.assembly.mesh_identity(), meshes.identity());
        let assembly = &composition.assembly;
        let tags = FpvBoltTags {
            flash: assembly.tags().flash,
            flash_silenced: assembly.tags().flash_silenced,
            brass: assembly.tags().brass,
            knife: assembly.tags().knife,
            laser: assembly.tags().laser,
            tracker_screen: assembly.tags().tracker_screen,
            tracker_light: assembly.tags().tracker_light,
        };
        let secondary_tags = assembly.combined_hands().then(|| {
            let tag = |name: &str| {
                assembly
                    .dobj()
                    .find(name)
                    .and_then(|index| u16::try_from(index).ok())
            };
            FpvBoltTags {
                flash: tag("tag_flash1"),
                flash_silenced: tag("tag_flash_silenced1"),
                brass: tag("tag_brass1"),
                ..FpvBoltTags::default()
            }
        });
        let parts = assembly.dobj().all_parts();

        static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let hand_parts = composition.assembly.combined_hands().then(|| {
            let mut masks = [PartBits::default(); 2];
            let bones = &composition.assembly.dobj().bones;
            for (index, bone) in bones.iter().enumerate() {
                let mut ancestor = Some(index);
                let mut left = bone.model == 2;
                while let Some(parent) = ancestor {
                    let name = &bones[parent].name;
                    if name == "j_shoulder_le" || name == "tag_weapon1" {
                        left = true;
                        break;
                    }
                    ancestor = bones[parent].parent;
                }
                masks[usize::from(left)].set(index);
            }
            masks
        });
        Self {
            hand_parts,
            meshes,
            clips,
            composition,
            generation: GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            parts,
            tags,
            secondary_tags,
            geometry: Arc::clone(&plan.geometry),
            plan,
            tracks,
        }
    }

    /// One hand's bones for this frame. No skeleton is built here.
    pub fn pose_hand(
        &self,
        hand: usize,
        anims: &[PosedClip<'_>],
        offset: Vec3,
    ) -> Result<FpvHandPose, String> {
        let locals = self.clip_locals(hand, anims, &[], None)?;
        Ok(self.pose_from_locals(hand, offset, &locals))
    }

    pub fn combines_hands(&self) -> bool {
        self.composition.assembly.combined_hands()
    }

    pub fn secondary_bolt(&self, pose: &FpvHandPose) -> Option<FpvBoltFrame> {
        if pose.generation != self.generation {
            return None;
        }
        Some(FpvBoltFrame {
            bones: pose.bolt.bones.clone(),
            tags: self.secondary_tags?,
        })
    }

    pub fn pose_combined(
        &self,
        right: &[PosedClip<'_>],
        left: &[PosedClip<'_>],
    ) -> Result<FpvHandPose, String> {
        let locals = self.clip_locals(0, right, left, None)?;
        Ok(self.pose_from_locals(0, Vec3::ZERO, &locals))
    }

    fn clip_locals(
        &self,
        hand: usize,
        anims: &[PosedClip<'_>],
        left: &[PosedClip<'_>],
        borrowed: Option<(&PosedClip<'_>, &[Option<usize>])>,
    ) -> Result<Vec<Local>, String> {
        if hand >= 2 || (anims.is_empty() && borrowed.is_none()) {
            return Err("no active clips for requested hand".into());
        }
        // An action (including reload) needs the held weapon's ADS pose even at the hip.
        // Conversely, playing an ADS clip needs the controller's underlying action.
        let primary = anims.iter().filter(|native| {
            borrowed.is_none_or(|(played, _)| {
                !matches!(
                    WeaponAnimSlot::from_index(played.node),
                    Some(WeaponAnimSlot::Melee | WeaponAnimSlot::MeleeCharge)
                ) && is_ads_overlay(native.node) != is_ads_overlay(played.node)
            })
        });
        let mut bound =
            Vec::with_capacity(anims.len() + left.len() + usize::from(borrowed.is_some()));
        for (source, anim, borrowed) in primary
            .map(|anim| (hand, anim, None))
            .chain(borrowed.map(|(anim, tracks)| (hand, anim, Some(tracks))))
            .chain(left.iter().map(|anim| (1, anim, None)))
        {
            let bones = if let Some(tracks) = borrowed {
                std::borrow::Cow::Borrowed(tracks)
            } else {
                if !self.owns_clip(source, anim.node, anim.clip) {
                    return Err(format!(
                        "hand {source} slot {} clip `{}` differs from prepared rig",
                        anim.node, anim.clip.name
                    ));
                }
                let Some(tracks) = self.tracks[source].get(anim.node).and_then(Option::as_ref)
                else {
                    continue;
                };
                std::borrow::Cow::Owned(unpack_tracks(tracks))
            };
            bound.push((anim, bones, source));
        }
        if !bound
            .iter()
            .any(|(_, bones, _)| bones.iter().any(Option::is_some))
        {
            return Err("active clips have no bound skeleton tracks".into());
        }
        let full_body = |anim: &PosedClip<'_>| {
            !is_ads_overlay(anim.node)
                && anim
                    .clip
                    .tracks
                    .iter()
                    .any(|track| track.name == "j_shoulder_le")
        };
        let full_weight = if self.combines_hands() {
            bound
                .iter()
                .filter(|(anim, _, source)| *source == 0 && full_body(anim))
                .map(|(anim, _, _)| anim.weight)
                .sum::<f32>()
                .clamp(0.0, 1.0)
        } else {
            0.0
        };
        let instances: Vec<AnimInstance<'_>> = bound
            .iter()
            .map(|(anim, bones, source)| AnimInstance {
                clip: anim.clip,
                tracks: bones,
                time: anim.time,
                weight: anim.weight * if *source == 1 { 1.0 - full_weight } else { 1.0 },
                parts: self.hand_parts.as_ref().and_then(|masks| {
                    if *source == 0 && full_body(anim) {
                        None
                    } else {
                        Some(&masks[*source])
                    }
                }),
            })
            .collect();
        Ok(self
            .composition
            .assembly
            .dobj()
            .calc_anim(&instances, &self.parts))
    }

    fn pose_from_locals(&self, hand: usize, offset: Vec3, locals: &[Local]) -> FpvHandPose {
        let assembly = &self.composition.assembly;
        let world = assembly.dobj().compose(locals, Mat4::IDENTITY);
        let mut skin = assembly.dobj().skin_matrices(&world);
        for &bone in assembly.collapsed_bones() {
            if let (Some(skin), Some(world)) = (skin.get_mut(bone), world.get(bone)) {
                *skin = Mat4::from_cols(
                    glam::Vec4::ZERO,
                    glam::Vec4::ZERO,
                    glam::Vec4::ZERO,
                    world.w_axis,
                );
            }
        }
        let eye_from_world = tag_view_to_bevy_camera() * world[assembly.view_bone()].inverse();
        let lens = assembly
            .camera_bone()
            .map(|camera| tag_camera_lens_local(world[assembly.view_bone()], world[camera]))
            .unwrap_or(Mat4::IDENTITY);
        let published = if hand == 0 {
            world.len()
        } else {
            assembly.paired_bones().min(world.len())
        };
        let shift = (offset != Vec3::ZERO).then(|| Mat4::from_translation(offset));
        let bones = world[..published]
            .iter()
            .map(|bone| {
                let bone = eye_from_world * *bone;
                match shift {
                    Some(shift) => shift * bone,
                    None => bone,
                }
            })
            .collect();
        FpvHandPose {
            generation: self.generation,
            skin,
            eye_from_world,
            offset,
            lens,
            bolt: FpvBoltFrame {
                bones,
                tags: self.tags,
            },
        }
    }

    pub fn gpu_skin_jobs(
        &self,
        poses: &[Option<FpvHandPose>; 2],
    ) -> Option<Vec<render_frame::skinning::PackedSkinJob>> {
        use render_frame::skinning::PackedSkinJob;
        let mut jobs = Vec::with_capacity(self.plan.slots.len());
        for slot in &self.plan.slots {
            let pose = poses[slot.hand].as_ref()?;
            if pose.generation != self.generation {
                return None;
            }
            let part = &self.composition.parts[slot.part];
            let model = &part.model;
            if model.layout.dest_vertex_n == 0 {
                continue;
            }
            let skel = &self.meshes.get_at(model.catalog_entry)?.skel;
            let bone_count = skel.bone_names.len();
            if bone_count == 0 {
                return None;
            }
            let bones = if let Some(transforms) = &part.model_swap {
                transforms
                    .iter()
                    .map(|(index, correction)| {
                        Some(
                            (pose.eye_from_world * *pose.skin.get(*index)? * *correction)
                                .to_cols_array_2d(),
                        )
                    })
                    .collect::<Option<Vec<_>>>()?
            } else {
                let bone_end = part.bone_base.checked_add(bone_count)?;
                pose.skin
                    .get(part.bone_base..bone_end)?
                    .iter()
                    .map(|matrix| (pose.eye_from_world * *matrix).to_cols_array_2d())
                    .collect()
            };
            let shape = model.skin_shape.get_or_init(|| {
                crate::presentation_anim::anim::xmodel_pose::packed_skin_shape(skel, 0, &model.layout, |_| false)
            });
            if shape.required_bones() > bone_count {
                return None;
            }
            jobs.push(PackedSkinJob {
                ranges: if model.layout.surfaces.is_empty() {
                    vec![render_frame::skinning::SkinVertexRange {
                        start: 0,
                        count: model.layout.dest_vertex_n as u32,
                        rigid: false,
                    }]
                    .into()
                } else {
                    model
                        .layout
                        .surfaces
                        .iter()
                        .filter(|surface| surface.visible && surface.index_count != 0)
                        .map(|surface| render_frame::skinning::SkinVertexRange {
                            start: surface.dest_first_vertex as u32,
                            count: surface.vertex_count as u32,
                            rigid: false,
                        })
                        .collect()
                },
                shape: Arc::clone(shape),
                bones: bones.into(),
                destination: u32::try_from(slot.dest_base).ok()?,
                offset: pose.offset.to_array(),
            });
        }
        Some(jobs)
    }

    fn owns_clip(&self, hand: usize, slot: usize, sample: &asset_anim::AnimClip) -> bool {
        self.clips
            .get(hand)
            .and_then(|clips| clips.get(slot))
            .and_then(Option::as_ref)
            .is_some_and(|clip| std::ptr::eq(clip.as_ref(), sample))
    }
}
