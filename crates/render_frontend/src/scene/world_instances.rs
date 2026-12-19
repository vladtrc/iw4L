use crate::scene::camera_state::SceneVisibility;
use frame::pose::LocalPose;
use glam::Vec3;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Ord, PartialOrd)]
pub struct WorldScriptModelHandle(pub u32);

#[derive(Clone, Debug)]
pub struct WorldScriptModelInstance {
    pub world: asset_core::atlas::WorldId,
    pub id: asset_world::ScriptModelId,

    pub authority_owner: Option<sim::AuthorityModelOwner>,
    pub current_model: asset_world::MapXModelAssetKey,
    pub transform: LocalPose,
    pub lighting_origin: [f32; 3],
    pub dobj_state: xmodel_runtime::DObjSemanticState,
    pub metadata: asset_world::ScriptModelMetadata,

    pub gentity_number: Option<u16>,
}

impl WorldScriptModelInstance {
    pub fn apply_simulation_pose(
        &mut self,
        content: &sim::SimContent,
        origin: [f32; 3],
        angles: [f32; 3],
        scale: Vec3,
    ) -> Option<LocalPose> {
        let matrix = content.simulation_model_transform(origin, angles)?;
        self.world = if content.atlas().is_some() {
            asset_core::world_frame::SimPoint::from_slab(origin).world()
        } else {
            asset_core::atlas::WorldId(0)
        };
        let mut pose = LocalPose::from_matrix(matrix);
        pose.scale = scale;
        Some(pose)
    }

    pub fn lighting_origin_at(&self, pose: &LocalPose) -> [f32; 3] {
        let local = self
            .transform
            .to_matrix()
            .inverse()
            .transform_point3(Vec3::from_array(self.lighting_origin));
        pose.transform_point(local).to_array()
    }
}

#[derive(Clone, Debug)]
pub struct WorldScriptModelEntry {
    pub id: WorldScriptModelHandle,
    pub instance: WorldScriptModelInstance,
    pub pose: LocalPose,
    pub visibility: SceneVisibility,
    pub spawned_source: Option<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct WorldScriptModelStore {
    pub entries: Vec<WorldScriptModelEntry>,
    next_id: u32,
}

impl WorldScriptModelStore {
    pub fn push(
        &mut self,
        instance: WorldScriptModelInstance,
        pose: LocalPose,
        visibility: SceneVisibility,
        spawned_source: Option<u32>,
    ) -> WorldScriptModelHandle {
        let id = WorldScriptModelHandle(self.next_id);
        self.next_id = self.next_id.wrapping_add(1);
        self.entries.push(WorldScriptModelEntry {
            id,
            instance,
            pose,
            visibility,
            spawned_source,
        });
        id
    }

    pub fn iter(&self) -> std::slice::Iter<'_, WorldScriptModelEntry> {
        self.entries.iter()
    }

    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, WorldScriptModelEntry> {
        self.entries.iter_mut()
    }

    pub fn retain(&mut self, f: impl FnMut(&mut WorldScriptModelEntry) -> bool) {
        self.entries.retain_mut(f);
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Ord, PartialOrd)]
pub struct WorldDynEntId(pub u32);

#[derive(Clone, Debug)]
pub struct WorldDynEntInstance {
    pub world: asset_core::atlas::WorldId,
    pub index: u16,
    pub ty: asset_world::DynEntType,
    pub current_model: asset_world::MapXModelAssetKey,
    pub transform: LocalPose,
    pub lighting_origin: [f32; 3],

    pub phys_preset: Option<asset_world::OwnedPhysPreset>,

    pub health: i32,

    pub destroy_fx: Option<String>,

    pub dead: bool,
}

#[derive(Clone, Debug)]
pub struct WorldDynEntEntry {
    pub id: WorldDynEntId,
    pub instance: WorldDynEntInstance,
    pub pose: LocalPose,
    pub visibility: SceneVisibility,
    pub dirty: bool,
}

#[derive(Clone, Debug, Default)]
pub struct WorldDynEntStore {
    pub entries: Vec<WorldDynEntEntry>,
}

impl WorldDynEntStore {
    pub fn push(
        &mut self,
        instance: WorldDynEntInstance,
        pose: LocalPose,
        visibility: SceneVisibility,
    ) -> WorldDynEntId {
        let id = WorldDynEntId(self.entries.len() as u32);
        self.entries.push(WorldDynEntEntry {
            id,
            instance,
            pose,
            visibility,
            dirty: true,
        });
        id
    }

    pub fn get(&self, id: WorldDynEntId) -> Option<&WorldDynEntEntry> {
        self.entries.get(id.0 as usize)
    }

    pub fn get_mut(&mut self, id: WorldDynEntId) -> Option<&mut WorldDynEntEntry> {
        self.entries.get_mut(id.0 as usize)
    }

    pub fn iter(&self) -> std::slice::Iter<'_, WorldDynEntEntry> {
        self.entries.iter()
    }

    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, WorldDynEntEntry> {
        self.entries.iter_mut()
    }
}
