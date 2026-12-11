pub use asset_material::runtime::postfx_catalog::WATER_SHEETING_MATERIAL;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterSheetingFrame {
    pub distortion: [f32; 4],
    pub fade: f32,
}
