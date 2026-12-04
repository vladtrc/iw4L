//! Camera compatibility boundary. The camera driver invokes our view schedule;
//! none of its stock scene, tonemapping or upscaling passes run here.
use bevy::{
    camera::{CameraOutputMode, CompositingSpace, NormalizedRenderTarget},
    ecs::schedule::{ScheduleBuildSettings, ScheduleLabel},
    prelude::*,
    render::{
        Extract, ExtractSchedule, RenderApp,
        camera::{CameraRenderGraph, ExtractedCamera, SortedCameras},
        diagnostic::RecordDiagnostics,
        renderer::{
            CurrentView, PendingCommandBuffers, RenderContext, RenderDevice, RenderGraph,
            RenderGraphSystems, RenderQueue, ViewQuery,
        },
        sync_world::{MainEntity, RenderEntity},
        view::{ExtractedWindow, ResolvedCompositingSpace, ViewTarget},
    },
};
use frame::{NativeOverlayView, NativeSceneView, NativeViewStage};
use gpu_core::{
    present::{PresentBlitter, PresentKey, SourceColour},
    wgpu,
};

pub fn register_native_views(app: &mut App) {
    app.register_required_components_with::<Camera3d, CameraRenderGraph>(|| {
        CameraRenderGraph::new(NativeSceneView)
    })
    .register_required_components_with::<Camera2d, CameraRenderGraph>(|| {
        CameraRenderGraph::new(NativeOverlayView)
    });
    let Some(render) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render
        .add_systems(ExtractSchedule, extract_camera_kinds)
        .add_systems(
            RenderGraph,
            drive_native_views.in_set(RenderGraphSystems::Render),
        )
        .add_systems(
            RenderGraph,
            submit_native_views.in_set(RenderGraphSystems::Submit),
        )
        .init_schedule(NativeSceneView)
        .init_schedule(NativeOverlayView);
    for label in [NativeSceneView.intern(), NativeOverlayView.intern()] {
        let schedule = render
            .get_schedule_mut(label)
            .expect("native view schedule");
        schedule.set_build_settings(ScheduleBuildSettings {
            auto_insert_apply_deferred: false,
            ..Default::default()
        });
        schedule.configure_sets(
            (
                NativeViewStage::Clear,
                NativeViewStage::Scene,
                NativeViewStage::Background,
                NativeViewStage::Sun,
                NativeViewStage::Effects,
                NativeViewStage::Hud,
                NativeViewStage::Overlay,
                NativeViewStage::Present,
            )
                .chain(),
        );
        render.add_systems(
            label,
            (
                clear_native_view.in_set(NativeViewStage::Clear),
                present_native_view.in_set(NativeViewStage::Present),
            ),
        );
    }
}

// The remaining camera adapter extracts view transforms and target sizes.
// Only the camera kind is needed by the native scene preparation.
fn extract_camera_kinds(
    cameras: Extract<Query<(&RenderEntity, Option<&Camera3d>, Has<Camera2d>), With<Camera>>>,
    mut commands: Commands,
) {
    for (entity, scene, overlay) in &cameras {
        let mut entity = commands.entity(entity.id());
        if let Some(scene) = scene {
            entity.insert(scene.clone());
        } else {
            entity.remove::<Camera3d>();
        }
        if overlay {
            entity.insert(Camera2d);
        } else {
            entity.remove::<Camera2d>();
        }
    }
}

fn drive_native_views(world: &mut World) {
    let ordered: Vec<_> = world
        .resource::<SortedCameras>()
        .0
        .iter()
        .map(|camera| camera.entity)
        .collect();
    let mut covered = std::collections::HashSet::new();
    for entity in ordered {
        let Some(camera) = world.get::<ExtractedCamera>(entity) else {
            continue;
        };
        if world.get::<ViewTarget>(entity).is_none() {
            continue;
        }
        let schedule = camera.schedule;
        let window = match camera.target {
            Some(NormalizedRenderTarget::Window(window)) => Some(window.entity()),
            _ => None,
        };
        world.insert_resource(CurrentView(entity));
        world.run_schedule(schedule);
        if let Some(window) = window
            && world
                .get::<ViewTarget>(entity)
                .is_some_and(ViewTarget::needs_present)
        {
            covered.insert(window);
        }
    }
    world.remove_resource::<CurrentView>();
    // An otherwise uncovered drawable still needs a valid first frame.
    let clear = world.resource::<ClearColor>().0.to_linear();
    let device = world.resource::<RenderDevice>().wgpu_device().clone();
    let mut encoder = None;
    for (entity, mut window) in world
        .query::<(MainEntity, &mut ExtractedWindow)>()
        .iter_mut(world)
    {
        if covered.contains(&entity.entity()) || !window.needs_initial_present {
            continue;
        }
        let Some(view) = window.swap_chain_texture_view.as_ref() else {
            continue;
        };
        let encoder = encoder.get_or_insert_with(|| {
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("native uncovered output"),
            })
        });
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("native uncovered clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear.into()),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        drop(pass);
        window.needs_initial_present = true;
    }
    if let Some(encoder) = encoder {
        world
            .resource_mut::<PendingCommandBuffers>()
            .push_encoder(encoder, "native uncovered output");
    }
}

fn submit_native_views(mut pending: ResMut<PendingCommandBuffers>, queue: Res<RenderQueue>) {
    if !pending.is_empty() {
        queue.submit(pending.finish());
    }
}

fn clear_native_view(view: ViewQuery<&ViewTarget>, mut context: RenderContext) {
    let target = view.into_inner();
    let attachment = target.get_color_attachment();
    let diagnostics = context.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let encoder = context.command_encoder();
    let span = diagnostics.time_span(encoder, "native_view_clear");
    let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("native view clear"),
        color_attachments: &[Some(attachment)],
        ..Default::default()
    });
    drop(pass);
    span.end(encoder);
}

fn present_native_view(
    view: ViewQuery<(
        &ViewTarget,
        &ExtractedCamera,
        Option<&ResolvedCompositingSpace>,
    )>,
    device: Res<RenderDevice>,
    clear: Res<ClearColor>,
    mut context: RenderContext,
    mut blitter: Local<Option<PresentBlitter>>,
) {
    let (target, camera, space) = view.into_inner();
    let CameraOutputMode::Write {
        blend_state,
        clear_color,
    } = camera.output_mode
    else {
        return;
    };
    let Some(format) = target.out_texture_view_format() else {
        return;
    };
    let clear_color = match clear_color {
        ClearColorConfig::Default => Some(clear.0.to_linear()),
        ClearColorConfig::Custom(color) => Some(color.to_linear()),
        ClearColorConfig::None => None,
    };
    let Some(attachment) = target.out_texture_color_attachment(clear_color) else {
        return;
    };
    let blend = blend_state.or_else(|| {
        (camera.sorted_camera_index_for_target > 0).then_some(wgpu::BlendState::ALPHA_BLENDING)
    });
    let source = match ResolvedCompositingSpace::space(space) {
        Some(CompositingSpace::Srgb) => SourceColour::Srgb,
        Some(CompositingSpace::Oklab) => SourceColour::Oklab,
        _ => SourceColour::Linear,
    };
    let device = device.wgpu_device();
    if blitter
        .as_ref()
        .is_none_or(|blitter| !blitter.belongs_to(device))
    {
        *blitter = Some(PresentBlitter::new(device));
    }
    let scissor = camera.viewport.as_ref().map(|viewport| {
        [
            viewport.physical_position.x,
            viewport.physical_position.y,
            viewport.physical_size.x,
            viewport.physical_size.y,
        ]
    });
    let diagnostics = context.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let encoder = context.command_encoder();
    let span = diagnostics.time_span(encoder, "native_view_present");
    blitter.as_mut().expect("native present").record(
        encoder,
        target.main_texture_view(),
        attachment,
        PresentKey {
            format,
            blend,
            source,
        },
        scissor,
    );
    span.end(encoder);
}
