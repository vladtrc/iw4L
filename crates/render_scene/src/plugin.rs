use frame::ScopeApp;

use crate::{
    DynAtPointLookup, HostGfxScene, ModelLightingRequests, RLockPvs, RSubwindowDvar,
    RZnearDepthhackDvar, RZnearDvar, ResolvedModelLightingTable, SceneEntSkinInputs,
    SceneEntSurfaceCache, SimCamera, SmEnableDvar, SmSunEnableDvar, SpotShadowEntityOriginTrack,
    SpotShadowSceneOccupancy,
};

pub fn register_scene(app: &mut impl ScopeApp) {
    app.scoped::<HostGfxScene>(frame::MatchScope::Live)
        .scoped::<crate::PreparedSunShadowFrame>(frame::MatchScope::Live)
        .scoped::<crate::ModelLightingAtlasTileWrites>(frame::MatchScope::Live)
        .scoped::<DynAtPointLookup>(frame::MatchScope::Live)
        .scoped::<crate::WorldDpvsCells>(frame::MatchScope::Live)
        .scoped::<crate::PublishedCellVis>(frame::MatchScope::Live)
        .scoped::<crate::TessMaterials>(frame::MatchScope::Live)
        .scoped::<crate::WorldPresentFacts>(frame::MatchScope::Live)
        .scoped::<SpotShadowSceneOccupancy>(frame::MatchScope::Live)
        .scoped::<SpotShadowEntityOriginTrack>(frame::MatchScope::Live)
        .scoped::<SceneEntSkinInputs>(frame::MatchScope::Live)
        .scoped::<SceneEntSurfaceCache>(frame::MatchScope::Live)
        .scoped::<ModelLightingRequests>(frame::MatchScope::Live)
        .scoped::<ResolvedModelLightingTable>(frame::MatchScope::Live)
        .init_app::<SimCamera>()
        .init_app::<crate::PreparedSceneView>()
        .init_app::<crate::LodRampSkinnedDvar>()
        .init_app::<RZnearDvar>()
        .init_app::<RZnearDepthhackDvar>()
        .init_app::<RSubwindowDvar>()
        .init_app::<RLockPvs>()
        .init_app::<crate::PortalRenderControls>()
        .init_app::<SmEnableDvar>()
        .init_app::<SmSunEnableDvar>();
}
