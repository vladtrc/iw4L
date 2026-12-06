pub mod combat;
pub mod drawsurf;
pub mod entity_marks;
mod fire_occurrence;
pub mod host;
pub mod model_append;
pub mod model_draw;
pub mod present;
pub mod product;
mod state;
pub mod system;
pub mod tracer;

pub use drawsurf::*;
pub use entity_marks::{EntityMarkAttachment, EntityMarkRequest, EntityMarkStore, EntityMarks};
pub use fire_occurrence::{FireFxOccurrence, FireFxOutcome, FireFxRequest, PresentedFireFx};
pub use host::{
    CombatFxDump, FxCameraOrigin, FxDumpRequest, FxJournalCursor, FxMarkDvars, FxWorldColorImages,
    HostFxDlights, HostFxPostLights, HostFxSystem, LaserDvars, PreparedFxCatalog,
    PreparedFxElemInfos, PreparedFxModels, PreparedImpactFx, PresentedVehicleFx,
    PresentedVehicleFxRow,
};
pub use model_append::{append_fx_model_asset, fx_model_packed_mismatch};
pub use model_draw::{
    FxModelAssetDraw, FxModelDrawPlan, FxModelStaging, PreparedFxModelGeometry,
    XMODEL_OBJECT_ID_FX_BASE,
};
pub use product::{
    FxFrameOutcome, FxGeneratedFrame, FxUnavailableCause, clear_fx_owned_plans,
    publish_empty_fx_owned_plans,
};
pub use state::RenderFxState;
pub use tracer::{
    PreparedTracers, QueuedBeam, TracerDrawGate, TracerPellet, TracerSegment, TracerSpawnSkip,
    TracerWorld, tick_tracer_beams,
};

use entity_iw4::bullet_hit_event;
use fx_iw4::impact_table_row;

pub fn fire_weapon_fx_should_client_trace(impact_type: i32) -> bool {
    impact_table_row(impact_type, false).is_some() && bullet_hit_event(impact_type, false).is_none()
}
