use bevy_ecs::prelude::*;
pub use runtime_contracts::session::*;
pub use runtime_contracts::{
    LaunchIdentity, MapLoadApproved, MapLoadFailed, MatchKey, RuntimeRole, TeardownReason,
    WorldProducts,
};
#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct HostClassLoadouts {
    pub slots: Vec<HostClassSlot>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostClassSlot {
    pub name: String,
    pub primary: String,
    pub primary_attachments: Vec<String>,
    pub secondary: String,
    pub secondary_attachments: Vec<String>,
    pub lethal: String,
    pub tactical: String,
    pub perks: [String; 3],

    pub deathstreak: String,
    pub camos: [String; 2],
}

impl Default for HostClassLoadouts {
    fn default() -> Self {
        Self {
            slots: crate::showcase_classes()
                .iter()
                .take(5)
                .map(HostClassSlot::from)
                .collect(),
        }
    }
}

#[derive(Component)]
pub struct UiCamera;

#[derive(Component, Clone)]
pub struct DisplayEncodedCamera;
