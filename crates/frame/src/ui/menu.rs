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
pub type UiExecCommand = crate::FrameMessage<UiExecCommandValue>;
pub type UiMenuRequest = crate::FrameMessage<UiMenuRequestValue>;

#[allow(non_snake_case, non_upper_case_globals)]
impl UiMenuRequest {
    pub const Toggle: Self = Self {
        value: UiMenuRequestValue::Toggle,
    };
    pub const RestoreLobby: Self = Self {
        value: UiMenuRequestValue::RestoreLobby,
    };
    pub fn Open(name: String) -> Self {
        Self::wrap(UiMenuRequestValue::Open(name))
    }
    pub fn Close(name: String) -> Self {
        Self::wrap(UiMenuRequestValue::Close(name))
    }
    pub fn Key(key: UiMenuKey) -> Self {
        Self::wrap(UiMenuRequestValue::Key(key))
    }
    pub fn Text(text: String) -> Self {
        Self::wrap(UiMenuRequestValue::Text(text))
    }
}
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
