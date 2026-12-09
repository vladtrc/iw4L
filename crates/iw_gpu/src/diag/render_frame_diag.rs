use crate::contracts::NativeTimingResults;

pub(crate) const GPU_SPAN_COLOUR: &str = "iw4_colour";
pub(crate) const GPU_SPAN_EMISSIVE: &str = "iw4_emissive";
pub(crate) const GPU_SPAN_SUN: &str = "iw4_sun";
pub(crate) const GPU_SPAN_SPOT: &str = "iw4_spot";
pub(crate) const GPU_SPAN_FLOATZ: &str = "iw4_floatz";
pub(crate) const GPU_SPAN_POSTFX: &str = "iw4_postfx";

#[derive(Debug, Default)]
pub struct RenderFrameDiag {
    pub gpu_frame_ms: Option<f32>,
}

pub fn sample_render_frame_diag(
    diag: &mut RenderFrameDiag,
    timings: Option<&NativeTimingResults>,
    last_gpu_batch: &mut Option<u64>,
) {
    let Some(batch) = timings.and_then(|t| t.latest()) else {
        return;
    };
    let mut gpu_sum = 0.0;
    let mut gpu_any = false;
    let (mut colour, mut sun, mut spot, mut floatz, mut postfx) = (
        None::<f32>,
        None::<f32>,
        None::<f32>,
        None::<f32>,
        None::<f32>,
    );
    for span in &batch.spans {
        let Some(ms) = span.gpu_ms else {
            continue;
        };
        let slot = match span.label.as_str() {
            GPU_SPAN_COLOUR | GPU_SPAN_EMISSIVE => Some(&mut colour),
            GPU_SPAN_SUN => Some(&mut sun),
            GPU_SPAN_SPOT => Some(&mut spot),
            GPU_SPAN_FLOATZ => Some(&mut floatz),
            GPU_SPAN_POSTFX => Some(&mut postfx),
            _ => None,
        };
        if let Some(slot) = slot {
            *slot = Some(slot.unwrap_or(0.0) + ms as f32);
        }
        if !span.nested {
            gpu_any = true;
            gpu_sum += ms;
        }
    }
    let gpu_frame = gpu_any.then_some(gpu_sum as f32);
    if Some(batch.frame) != *last_gpu_batch {
        *last_gpu_batch = Some(batch.frame);
        if let Some(ms) = gpu_frame {
            perf::counter!("gpu_frame", "iw4l.render", f64::from(ms));
        }
        for (counter, value) in [
            (perf::counter!("gpu_colour", "iw4l.render", handle), colour),
            (perf::counter!("gpu_sun", "iw4l.render", handle), sun),
            (perf::counter!("gpu_spot", "iw4l.render", handle), spot),
            (perf::counter!("gpu_floatz", "iw4l.render", handle), floatz),
            (perf::counter!("gpu_postfx", "iw4l.render", handle), postfx),
        ] {
            if let Some(ms) = value {
                counter.emit(f64::from(ms));
            }
        }
    }
    diag.gpu_frame_ms = gpu_frame;
}
