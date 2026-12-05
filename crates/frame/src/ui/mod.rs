use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
pub type UiQueue<T> = crate::FrameValue<runtime_contracts::ui::UiCommandQueue<T>>;

pub mod audio;
pub mod input;
pub mod menu;

pub use audio::{UiPlayMusic, UiPlayMusicValue, UiPlaySound, UiPlaySoundValue, UiStopMusic};
pub use input::{UiBindRequest, UiBindRequestValue, UiBindingCapture};
pub use menu::{
    AssetFamilies, FrontendContentLoading, HostMatchRules, UiExecCommand, UiMenuDvars, UiMenuKey,
    UiMenuRequest, UiMenuRequestValue, UiExecCommandValue, AssetFamiliesValue, UiPartyState,
};

pub fn register_ui_contracts(app: &mut App) {
    app.init_resource::<UiMenuDvars>()
        .init_resource::<UiBindingCapture>()
        .init_resource::<UiPartyState>()
        .init_resource::<UiQueue<UiBindRequest>>()
        .init_resource::<UiQueue<UiPlaySound>>()
        .init_resource::<UiQueue<UiPlayMusic>>()
        .init_resource::<UiQueue<UiStopMusic>>()
        .init_resource::<UiQueue<UiExecCommand>>()
        .init_resource::<UiQueue<UiMenuRequest>>();
}


pub fn advance_ui_queues(world: &mut World) {
    fn advance<T: Send + Sync + 'static>(world: &mut World) {
        if let Some(mut queue) = world.get_resource_mut::<UiQueue<T>>() {
            queue.advance_frame();
        }
    }
    advance::<UiBindRequest>(world);
    advance::<UiPlaySound>(world);
    advance::<UiPlayMusic>(world);
    advance::<UiStopMusic>(world);
    advance::<UiExecCommand>(world);
    advance::<UiMenuRequest>(world);
}
