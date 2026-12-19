pub fn classify(name: &str) -> Option<asset_model::ModelKind> {
    asset_model::model_kind(name)
}
pub const POLICY: asset_model::ModelFamily = asset_model::ModelFamily {
    lod: asset_model::REFERENCE_MODEL_LOD_POLICY,
    light_grid: &asset_model::RGB8_LIGHT_GRID_CODEC,
    soldier_hands: asset_model::reference_soldier_hands,
    classify,
    default_hands: "viewmodel_base_viewhands",
    head_shared_bones: false,
};
