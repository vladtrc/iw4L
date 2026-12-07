mod actor_overlay;
mod ammo;
mod blood;
mod breath_hint;
mod campaign_controls;
mod campaign_objectives;
mod chrome;
mod compass;
mod connection_notice;
mod controller_icons;
mod damage_direction;
mod draw2d;
mod emp_static;
mod expr_cache;
mod expr_host;
mod flash;
mod font_overlay {
    pub(crate) const HUD_SMALL_FONT: &str = "fonts/hudsmallfont";
}
mod gpu_list;
mod hud_elems;
mod hudelem;
mod images;
mod iris;
mod killcam_skip;
mod killfeed;
mod mantle_hint;
mod menus;
mod objective_markers;
mod overhead_names;
mod posed_overhead;
pub use posed_overhead::{update_overhead_posed_models, update_overhead_posed_players};
mod playercard;
mod plugin;
mod presentation_scale;
mod reticle;
mod scorebar;
mod scoreboard;
mod splash;
mod state;
mod surface;
mod targetmap;
mod upscale2d;
mod vector_font;
mod weapon_name;
mod weaponbar;

pub use draw2d::{
    Draw2dCmd, Draw2dList, Draw2dOp, Draw2dProvenance, Draw2dQuad,
    TEXT_STYLE_HUDELEM, TextRunFx, tessellate, tessellate_fonts,
};
pub use gpu_list::{
    HudTessBatch, HudTessGpuFrame, HudTessTechnique, HudTessVertex, ShellshockScreen,
};
pub use hudelem::HudElemSoundLatch;
pub use killfeed::on_entity_obituary;
pub use menus::{MenuState, ScriptMenus};
pub use overhead_names::{
    OverheadNameState, OverheadNameStates, OverheadPosedHead, OverheadPosedModelFrame,
};
pub use plugin::{
    update_connection_notice, update_overhead_and_flush, update_secondary,
    update_surfaces_and_primary, update_ui_open, update_ui_setup, update_ui_visibility,
};
pub use presentation_scale::{PresentationScale, ScaleClass, VIRTUAL_HEIGHT};
pub use splash::PendingSplash;
pub use state::{HudAssets, HudState};
pub use surface::Hud2dSurface;

mod use_hint;

pub use killfeed::team_name_color;

pub(crate) fn gameplay_hud_visible(presentation: &net::LocalPresentation<'_>) -> bool {
    let Some(snapshot) = presentation.snapshot() else {
        return false;
    };
    let Some(ps) = presentation.player() else {
        return false;
    };
    let dvars = snapshot.meta.script_dvars(presentation.client_id());
    dvars.int("hud_drawhud").unwrap_or(1) != 0
        && dvars.int("cg_drawhud").unwrap_or(1) != 0
        && (!snapshot.meta.objectives.campaign_mode
            || ps.other_flags & playerstate_iw4::other_flags::SP_HIDE_HUD == 0)
}
