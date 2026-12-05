use bevy_app::prelude::*;
use bevy_ecs::message::MessageCursor;
use bevy_ecs::prelude::*;
use frame::render_runtime::NativeRenderRegistration;

use super::colour_submit::{
    ColourSubmitScratch, ExactColourBindingCache, ExactPipelineKickCache, ExactShadowBindingCache,
    ShadowSubmitScratch,
};
use super::exact_pipeline::ExactPipelineRegistry;
use super::iw_tess::SavedScreenGpu;
use super::shellshock_screen::TemporalScreenGpu;
use super::{InstalledRenderWorld, PublishedRenderFrame};

pub(crate) fn register(app: &mut App) {
    if let Some(render_app) = NativeRenderRegistration::get(app) {
        render_app
            .init_resource::<InstalledRenderWorld>()
            .init_resource::<PublishedRenderFrame>()
            .init_resource::<render_scene::SkinFailure>()
            .init_resource::<render_scene::WorldPresentAck>()
            .init_resource::<ScopeCursors>();
    }
}

#[derive(Resource, Default)]
struct ScopeCursors {
    matches: MessageCursor<frame::LifecycleTransition<frame::MatchScope>>,
    timelines: MessageCursor<frame::LifecycleTransition<frame::Timeline>>,
}

pub(super) fn apply_scope_transitions(main: &World, render: &mut World) {
    let mut cursors = render.resource_mut::<ScopeCursors>();
    let mut match_boundary = false;
    for transition in cursors
        .matches
        .read(main.resource::<Messages<frame::LifecycleTransition<frame::MatchScope>>>())
    {
        if transition.entered != transition.exited || transition.allow_same_state_transitions {
            match_boundary |= transition.entered == Some(frame::MatchScope::Live)
                || transition.exited == Some(frame::MatchScope::Live);
        }
    }
    let mut timeline_boundary = false;
    for transition in cursors
        .timelines
        .read(main.resource::<Messages<frame::LifecycleTransition<frame::Timeline>>>())
    {
        timeline_boundary |=
            transition.entered != transition.exited || transition.allow_same_state_transitions;
    }
    if match_boundary {
        *render.resource_mut::<ExactPipelineRegistry>() = Default::default();
        *render.resource_mut::<ColourSubmitScratch>() = Default::default();
        *render.resource_mut::<ShadowSubmitScratch>() = Default::default();
        *render.resource_mut::<ExactColourBindingCache>() = Default::default();
        *render.resource_mut::<ExactShadowBindingCache>() = Default::default();
        *render.resource_mut::<ExactPipelineKickCache>() = Default::default();
        *render.resource_mut::<crate::WorldPipelineWarmup>() = Default::default();
        *render.resource_mut::<crate::ColourWorkingSet>() = Default::default();
        *render.resource_mut::<render_scene::SkinFailure>() = Default::default();
        *render.resource_mut::<render_scene::WorldPresentAck>() = Default::default();
        *render.resource_mut::<InstalledRenderWorld>() = Default::default();
        *render.resource_mut::<PublishedRenderFrame>() = Default::default();
    }
    if match_boundary || timeline_boundary {
        *render.resource_mut::<TemporalScreenGpu>() = Default::default();
        *render.resource_mut::<SavedScreenGpu>() = Default::default();
    }
}
