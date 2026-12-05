use bevy_app::First;
use bevy_ecs::{
    change_detection::Tick,
    message::{MessageRegistry, MessageUpdateSystems, ShouldUpdateMessages},
    prelude::*,
    schedule::ScheduleCleanupPolicy,
};

#[derive(Default)]
pub(crate) struct NativeMessageRuntime {
    last_change_tick: Tick,
}

impl NativeMessageRuntime {
    pub fn take(world: &mut World) -> Self {
        world.schedule_scope(First, |world, schedule| {
            schedule
                .remove_systems_in_set(
                    MessageUpdateSystems,
                    world,
                    ScheduleCleanupPolicy::RemoveSetAndSystems,
                )
                .expect("native message boundary");
        });
        Self::default()
    }

    pub fn advance(&mut self, world: &mut World) {
        let ready = world
            .get_resource::<MessageRegistry>()
            .is_none_or(|registry| registry.should_update != ShouldUpdateMessages::Waiting);
        if !ready {
            return;
        }
        world.try_resource_scope(|world, mut registry: Mut<MessageRegistry>| {
            registry.run_updates(world, self.last_change_tick);
            if registry.should_update != ShouldUpdateMessages::Always {
                registry.should_update = ShouldUpdateMessages::Waiting;
            }
        });
        self.last_change_tick = world.increment_change_tick();
    }
}
