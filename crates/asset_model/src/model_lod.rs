use asset_core::{LodMetric, LodProgram, LodScan, LodTransform};

/// Authored LOD data. Selection semantics belong to the owning family.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ModelLodSelector {
    pub family: asset_core::FamilyId,
    pub lod_start: u8,
    pub num_lods: i16,
    pub lod_dist: [f32; 4],
}
impl ModelLodSelector {
    pub const fn lod_dist(self) -> [f32; 4] {
        self.lod_dist
    }
    pub const fn num_lods(self) -> i16 {
        self.num_lods
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodControls {
    pub scale: f32,
    pub bias: f32,
    pub fov_threshold: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LodProjectionState {
    pub applied_scale: f32,
    pub distance_scale: f32,
    pub distance_bias: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct LodSelectionSample {
    pub offset: [f32; 3],
    pub placement_scale: f32,
    pub scale_mid: Option<f32>,
    pub bias_mid: Option<f32>,
    pub scale_last: Option<f32>,
    pub world_unit: Option<f32>,
    pub no_cull_out: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ModelLodPolicy {
    pub rigid: LodControls,
    pub skinned: LodControls,
    pub update_view: fn(&mut LodProjectionState, f32, LodControls),
    pub program: fn(ModelLodSelector, LodSelectionSample, LodProjectionState) -> LodProgram,
    pub distance: fn([f32; 3]) -> f32,
}

impl ModelLodPolicy {
    pub fn select(
        self,
        lod: ModelLodSelector,
        sample: LodSelectionSample,
        state: LodProjectionState,
    ) -> Option<u8> {
        (self.program)(lod, sample, state).select_distance((self.distance)(sample.offset))
    }
}

pub const REFERENCE_MODEL_LOD_POLICY: ModelLodPolicy = ModelLodPolicy {
    rigid: LodControls {
        scale: 1.0,
        bias: 0.0,
        fov_threshold: 1.0,
    },
    skinned: LodControls {
        scale: 1.0,
        bias: 0.0,
        fov_threshold: 1.0,
    },
    update_view: |_, _, _| {},
    program: reference_lod_program,
    distance: |[x, y, z]| dpvs_iw4::xmodel_lod_camera_dist(x, y, z, 1.0, None),
};

fn reference_lod_program(
    lod: ModelLodSelector,
    sample: LodSelectionSample,
    _: LodProjectionState,
) -> LodProgram {
    let metric = if sample.placement_scale == 0.0 {
        LodMetric::Infinite
    } else if let Some(unit) = sample.world_unit {
        LodMetric::Multiply(unit / sample.placement_scale)
    } else {
        LodMetric::Divide(sample.placement_scale)
    };
    let (mid, last) = match (sample.scale_mid, sample.bias_mid, sample.scale_last) {
        (Some(s), Some(b), Some(l)) => (LodTransform::Affine(s, b), LodTransform::Multiply(l)),
        (Some(s), Some(b), None) => (LodTransform::Affine(s, b), LodTransform::Identity),
        (None, None, Some(l)) => (LodTransform::Identity, LodTransform::Multiply(l)),
        _ => (LodTransform::Identity, LodTransform::Identity),
    };
    let mut scans = [None, None];
    if let Ok(count) = u8::try_from(lod.num_lods) {
        let start = i32::from(lod.lod_start);
        let end = i32::from(count) - 1;
        if start < end {
            scans[0] = Some(LodScan {
                start: (start as u8).min(4),
                end: (end as u8).min(4),
                transform: mid,
            });
        }
        if start <= end && end < 4 {
            scans[1] = Some(LodScan {
                start: end as u8,
                end: end as u8 + 1,
                transform: last,
            });
        }
    }
    LodProgram {
        metric,
        thresholds: lod.lod_dist,
        scans,
        fallback: None,
    }
}
