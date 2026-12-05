//! Temporary component publication boundary for the host-owned pose hierarchy.
use crate::pose::{LocalPose, PoseHierarchy, WorldPose};
use bevy_app::prelude::*;
use bevy_ecs::{prelude::*, schedule::ScheduleLabel};

#[derive(ScheduleLabel, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BeforeWorldPoses;

pub type PoseRuntime = PoseHierarchy<Entity>;

pub struct NativePosePlugin;
impl Plugin for NativePosePlugin {
    fn build(&self, app: &mut App) {
        app.init_schedule(BeforeWorldPoses);
    }
}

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
