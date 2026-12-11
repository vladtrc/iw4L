use asset_core::{LodMetric, LodProgram, LodScan, LodTransform};
use asset_model::{
    LodControls, LodProjectionState, LodSelectionSample, ModelLodPolicy, ModelLodSelector,
};

pub const POLICY: ModelLodPolicy = ModelLodPolicy {
    rigid: LodControls {
        scale: 1.0,
        bias: 0.0,
        fov_threshold: 2.4,
    },
    skinned: LodControls {
        scale: 1.0,
        bias: 0.0,
        fov_threshold: 2.4,
    },
    update_view,
    program,
    distance: |[x, y, z]| (x * x + y * y + z * z).sqrt(),
};
fn update_view(state: &mut LodProjectionState, tan: f32, controls: LodControls) {
    let target = tan * 2.118_673_1;
    if state.applied_scale <= target || controls.fov_threshold < state.applied_scale / target {
        state.applied_scale = target;
    }
    state.distance_scale = state.applied_scale * controls.scale;
    state.distance_bias = state.applied_scale * controls.bias;
}
fn program(
    lod: ModelLodSelector,
    sample: LodSelectionSample,
    state: LodProjectionState,
) -> LodProgram {
    let inv = 1.0 / sample.placement_scale.max(1.0);
    let end = i32::from(lod.num_lods).clamp(0, 4) as u8;
    LodProgram {
        metric: LodMetric::Raw,
        thresholds: lod.lod_dist,
        scans: [
            Some(LodScan {
                start: 0,
                end,
                transform: LodTransform::AffinePost(state.distance_scale, state.distance_bias, inv),
            }),
            Some(LodScan {
                start: 0,
                end,
                transform: LodTransform::Multiply(inv),
            }),
        ],
        fallback: sample
            .no_cull_out
            .then(|| (i32::from(lod.num_lods) - 2).clamp(0, 3) as u8),
    }
}
