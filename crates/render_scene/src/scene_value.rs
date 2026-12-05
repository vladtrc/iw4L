use bevy_ecs::prelude::Resource;

#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct SceneValue<T: Send + Sync + 'static>(pub T);

impl<T: Send + Sync + 'static> SceneValue<T> {
    pub fn wrap(value: T) -> Self {
        Self(value)
    }
}

impl<T: Send + Sync + 'static> std::ops::Deref for SceneValue<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Send + Sync + 'static> std::ops::DerefMut for SceneValue<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}
