use crate::scene::TextureHandle;
use std::collections::HashMap;

use asset_game::FxDefinitions;
use fx::FxSystemHost;
use fx_iw4::FxPostLight;

use crate::presentation_fx::present::FxElemInfoCache;

#[derive(Default)]
pub struct PreparedFxCatalog(pub FxDefinitions);

#[derive(Default)]
pub struct PreparedFxModels(pub asset_game::FxModelCatalog);

#[derive(Default)]
pub struct PreparedFxElemInfos(pub FxElemInfoCache);

#[derive(Default)]
pub struct PreparedImpactFx {
    pub map: Option<asset_game::OwnedFxImpactTable>,
    pub families: std::sync::Arc<Vec<asset_game::OwnedFxImpactTable>>,
}

impl PreparedImpactFx {
    pub fn explosion_table(
        &self,
        weapon_namespace: Option<asset_core::FamilyId>,
    ) -> Option<&asset_game::OwnedFxImpactTable> {
        self.families
            .iter()
            .find(|table| Some(table.namespace) == weapon_namespace)
            .or(self.map.as_ref())
    }
}

#[derive(Default)]
pub struct FxWorldColorImages {
    pub motion_tracker: [Option<crate::presentation_fx::drawsurf::tess::fx::FxPassMaterial>; 4],
    pub colors: HashMap<String, TextureHandle>,
    pub keys: HashMap<String, (u8, u16)>,
    pub colors_by_asset: HashMap<usize, TextureHandle>,
    pub keys_by_asset: HashMap<usize, (u8, u16)>,
    pub mark_materials: std::sync::Arc<std::collections::HashSet<u16>>,
}

#[derive(Clone, Copy, Debug)]
pub struct FxMarkDvars {
    pub fx_marks: bool,
    pub fx_marks_smodels: bool,
    pub fx_marks_ents: bool,
    pub fx_mark_profile: bool,

    pub fx_cull_elem_draw: bool,
}

impl Default for FxMarkDvars {
    fn default() -> Self {
        Self {
            fx_marks: true,
            fx_marks_smodels: true,
            fx_marks_ents: true,
            fx_mark_profile: false,
            fx_cull_elem_draw: true,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LaserDvars {
    pub light: bool,
    pub range: f32,
    pub range_player: f32,
    pub radius: f32,
    pub end_offset: f32,
}

impl Default for LaserDvars {
    fn default() -> Self {
        Self {
            light: true,
            range: 1500.0,
            range_player: 1500.0,
            radius: 0.8,
            end_offset: 0.5,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct HostFxDlights {
    pub scene: Vec<lighting_iw4::GfxLightPack>,
}

#[derive(Clone, Debug, Default)]
pub struct HostFxPostLights {
    pub queued: Vec<FxPostLight>,
}

impl HostFxPostLights {
    pub fn add(&mut self, light: FxPostLight) {
        if !fx_iw4::post_light_add_allows(self.queued.len() as u32) {
            return;
        }
        self.queued.push(light);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PresentedVehicleFxRow {
    pub fx_spawn: Option<&'static str>,
    pub fx_spawn_def: Option<String>,
}

#[derive(Default, Debug)]
pub struct PresentedVehicleFx {
    pub by_id: HashMap<u32, PresentedVehicleFxRow>,
}

#[derive(Default)]
pub struct HostFxSystem(pub FxSystemHost);

#[derive(Default)]
pub struct FxCameraOrigin(pub [f32; 3]);
