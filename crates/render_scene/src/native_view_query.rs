use bevy::{
    ecs::{
        query::{QueryData, QueryFilter},
        system::SystemParam,
    },
    prelude::*,
};

/// Temporary ECS adapter for the explicit view selected by the native driver.
#[derive(Resource)]
pub struct NativeCurrentView(pub Entity);

#[derive(SystemParam)]
pub struct NativeViewQuery<'w, 's, D: QueryData + 'static, F: QueryFilter + 'static = ()> {
    current: Res<'w, NativeCurrentView>,
    query: Query<'w, 's, D, F>,
}

impl<'w, 's, D: QueryData + 'static, F: QueryFilter + 'static> NativeViewQuery<'w, 's, D, F> {
    pub fn entity(&self) -> Entity {
        self.current.0
    }

    pub fn into_inner(self) -> Option<D::Item<'w, 's>> {
        self.query.get_inner(self.current.0).ok()
    }
}
