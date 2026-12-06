
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneStatus {
    SupportedPopulated,
    SupportedEmpty,
    MissingDecoder,
    MissingEvidence,
    UnsupportedByRuntimeProfile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PreparedCapability {
    Envelope,
    PreparedWorld,
    CollisionSpawns,
    WeaponCatalog,

    BodySkeleton,
    PlayableFfa,
}
