pub use runtime_contracts::retire::{Retiring as RetirementState, RetiringInFlight};
pub type Retiring = crate::FrameValue<runtime_contracts::retire::RetireRequests>;

pub fn retire_resources(
    world: &mut bevy_ecs::prelude::World,
    take: impl FnOnce(&mut RetireBatch<'_>),
) {
    world.init_resource::<Retiring>();
    world.resource_scope::<Retiring, ()>(|world, mut retiring| {
        let mut batch = RetireBatch {
            world,
            retiring: &mut retiring,
        };
        take(&mut batch);
    });
}

pub struct RetireBatch<'w> {
    world: &'w mut bevy_ecs::prelude::World,
    retiring: &'w mut Retiring,
}

impl RetireBatch<'_> {
    pub fn resource<T: bevy_ecs::prelude::Resource>(&mut self) -> &mut Self {
        if let Some(value) = self.world.remove_resource::<T>() {
            self.retiring.hand_over(value);
        }
        self
    }

    pub fn reset<
        T: bevy_ecs::prelude::Resource<Mutability = bevy_ecs::component::Mutable> + Default,
    >(
        &mut self,
    ) -> &mut Self {
        if let Some(mut value) = self.world.get_resource_mut::<T>() {
            self.retiring.hand_over(std::mem::take(&mut *value));
        }
        self
    }
}
