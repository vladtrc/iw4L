//! Temporary component publication boundary for the host-owned pose hierarchy.
use crate::pose::{LocalPose, PoseHierarchy, WorldPose};
use bevy_ecs::prelude::*;

pub type PoseRuntime = PoseHierarchy<Entity>;

pub fn publish_world_poses(world: &mut World, tree: &mut PoseRuntime) {
    let mut local = world.query::<(Entity, &LocalPose, Option<&ChildOf>)>();
    tree.rebuild(
        local
            .iter(world)
            .map(|(id, pose, parent)| (id, pose.0, parent.map(ChildOf::parent))),
    );
    for (id, pose) in tree.poses() {
        if let Some(mut previous) = world.get_mut::<WorldPose>(id) {
            if previous.0 != pose {
                previous.0 = pose;
            }
        }
    }
}
