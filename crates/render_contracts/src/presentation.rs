use crate::{
    FrameViewTarget as ViewTarget,
    camera_state::{CameraOutputMode, ClearColor, ClearColorConfig, gpu_clear_color},
    native_camera::{NativeCamera, NativeView},
    native_outputs::FrameOutputs,
};
use gpu_core::{
    present::{PresentBlitter, PresentKey},
    timing::RecordDiagnostics,
    wgpu,
};

pub fn clear_native_view_into(
    target: &ViewTarget,
    encoder: &mut wgpu::CommandEncoder,
    recorder: &gpu_core::timing::TimingRecorder,
) {
    let attachment = target.get_color_attachment();
    let diagnostics = Some(recorder);
    let span = diagnostics.time_span(encoder, "native_view_clear");
    let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("native view clear"),
        color_attachments: &[Some(attachment)],
        ..Default::default()
    });
    drop(pass);
    span.end(encoder);
}

pub fn clear_native_view(
    target: &ViewTarget,
    device: &wgpu::Device,
    recorder: &gpu_core::timing::TimingRecorder,
) -> wgpu::CommandEncoder {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("native view clear"),
    });
    clear_native_view_into(target, &mut encoder, recorder);
    encoder
}

#[expect(
    clippy::too_many_arguments,
    reason = "Explicit native presentation inputs."
)]
pub fn present_native_view_into(
    target: &ViewTarget,
    camera: &NativeCamera,
    view: &NativeView,
    device: &wgpu::Device,
    clear: &ClearColor,
    outputs: &FrameOutputs,
    recorder: &gpu_core::timing::TimingRecorder,
    blitter: &mut Option<PresentBlitter>,
    encoder: &mut wgpu::CommandEncoder,
) -> bool {
    let CameraOutputMode::Write {
        blend_state,
        clear_color,
    } = camera.output_mode
    else {
        return false;
    };
    let Some(output) = camera
        .target
        .as_ref()
        .and_then(|target| outputs.get(target))
    else {
        return false;
    };
    let format = output.view_format;
    let clear_color = match clear_color {
        ClearColorConfig::Default => Some(gpu_clear_color(
            clear.0,
            gpu_core::present::SourceColour::Linear,
        )),
        ClearColorConfig::Custom(color) => Some(gpu_clear_color(
            color,
            gpu_core::present::SourceColour::Linear,
        )),
        ClearColorConfig::None => None,
    };
    let attachment = output.get_attachment(clear_color);
    let blend = blend_state.or_else(|| {
        (camera.sorted_camera_index_for_target > 0).then_some(wgpu::BlendState::ALPHA_BLENDING)
    });
    let source = view.source;
    if blitter
        .as_ref()
        .is_none_or(|blitter| !blitter.belongs_to(device))
    {
        *blitter = Some(PresentBlitter::new(device));
    }
    let scissor = camera.viewport;
    let diagnostics = Some(recorder);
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
    true
}

pub fn present_native_view(
    target: &ViewTarget,
    camera: &NativeCamera,
    view: &NativeView,
    device: &wgpu::Device,
    clear: &ClearColor,
    outputs: &FrameOutputs,
    recorder: &gpu_core::timing::TimingRecorder,
    blitter: &mut Option<PresentBlitter>,
) -> Option<wgpu::CommandEncoder> {
    let CameraOutputMode::Write {
        blend_state,
        clear_color,
    } = camera.output_mode
    else {
        return None;
    };
    let Some(output) = camera
        .target
        .as_ref()
        .and_then(|target| outputs.get(target))
    else {
        return None;
    };
    let format = output.view_format;
    let clear_color = match clear_color {
        ClearColorConfig::Default => Some(gpu_clear_color(
            clear.0,
            gpu_core::present::SourceColour::Linear,
        )),
        ClearColorConfig::Custom(color) => Some(gpu_clear_color(
            color,
            gpu_core::present::SourceColour::Linear,
        )),
        ClearColorConfig::None => None,
    };
    let attachment = output.get_attachment(clear_color);
    let blend = blend_state.or_else(|| {
        (camera.sorted_camera_index_for_target > 0).then_some(wgpu::BlendState::ALPHA_BLENDING)
    });
    let source = view.source;
    if blitter
        .as_ref()
        .is_none_or(|blitter| !blitter.belongs_to(device))
    {
        *blitter = Some(PresentBlitter::new(device));
    }
    let scissor = camera.viewport;
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("native view present"),
    });
    let diagnostics = Some(recorder);
    let span = diagnostics.time_span(&mut encoder, "native_view_present");
    blitter.as_mut().expect("native present").record(
        &mut encoder,
        target.main_texture_view(),
        attachment,
        PresentKey {
            format,
            blend,
            source,
        },
        scissor,
    );
    span.end(&mut encoder);
    Some(encoder)
}
