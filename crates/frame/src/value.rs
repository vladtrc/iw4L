use bevy_ecs::prelude::{Message, Resource};

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameValue<T: Send + Sync + 'static> {
    pub value: T,
}

impl<T: Send + Sync + 'static> FrameValue<T> {
    pub fn wrap(value: T) -> Self {
        Self { value }
    }
}
impl<T: Send + Sync + 'static> std::ops::Deref for FrameValue<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}
impl<T: Send + Sync + 'static> std::ops::DerefMut for FrameValue<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameMessage<T: Send + Sync + 'static> {
    pub value: T,
}

impl<T: Send + Sync + 'static> FrameMessage<T> {
    pub fn wrap(value: T) -> Self {
        Self { value }
    }
}
impl<T: Send + Sync + 'static> std::ops::Deref for FrameMessage<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}
