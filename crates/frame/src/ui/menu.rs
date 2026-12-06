pub use runtime_contracts::AssetFamilies as AssetFamiliesValue;
pub use runtime_contracts::ui::{
    UiExecCommand as UiExecCommandValue, UiMenuKey, UiMenuRequest as UiMenuRequestValue,
};
pub type AssetFamilies = crate::FrameValue<AssetFamiliesValue>;
pub type UiMenuDvars = crate::FrameValue<runtime_contracts::UiMenuDvars>;
pub type FrontendContentLoading = crate::FrameValue<runtime_contracts::ui::FrontendContentLoading>;
#[allow(non_upper_case_globals)]
pub const FrontendContentLoading: FrontendContentLoading = crate::FrameValue {
    value: runtime_contracts::ui::FrontendContentLoading,
};
pub type HostMatchRules = crate::FrameValue<runtime_contracts::ui::HostMatchRules>;
#[allow(non_snake_case)]
pub fn HostMatchRules(value: Vec<(String, String)>) -> HostMatchRules {
    HostMatchRules::wrap(runtime_contracts::ui::HostMatchRules(value))
}
pub type UiPartyState = crate::FrameValue<runtime_contracts::ui::UiPartyState>;
pub use runtime_contracts::ui::{UiExecCommand, UiMenuRequest};
#[allow(non_snake_case)]
pub fn AssetFamilies(value: master_protocol::ContentFamilies) -> AssetFamilies {
    AssetFamilies::wrap(AssetFamiliesValue(value))
}
impl AssetFamilies {
    pub fn all_installed() -> Self {
        Self::wrap(AssetFamiliesValue::all_installed())
    }
    pub fn settings() -> Vec<(asset_core::FamilyId, String)> {
        AssetFamiliesValue::settings()
    }
    pub fn from_families<'a>(families: impl IntoIterator<Item = &'a str>) -> Self {
        Self::wrap(AssetFamiliesValue::from_families(families))
    }
    pub fn from_inventory(
        have: &master_protocol::ContentFamilies,
        dvars: &UiMenuDvars,
    ) -> Result<Self, String> {
        AssetFamiliesValue::from_inventory(have, dvars).map(Self::wrap)
    }
}
