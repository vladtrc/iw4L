#[derive(bevy_ecs::prelude::Message, Clone, Debug, PartialEq, Eq)]
pub struct SvcObjective(pub sim::ObjectiveUpdate);
