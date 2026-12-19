//! Numeric LOD selection contract shared by content policies and render
//! consumers. It describes ordered distance tests, not a game family.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LodMetric {
    Raw,
    Divide(f32),
    Multiply(f32),
    Infinite,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LodTransform {
    Identity,
    Multiply(f32),
    Affine(f32, f32),
    AffinePost(f32, f32, f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodScan {
    pub start: u8,
    pub end: u8,
    pub transform: LodTransform,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodProgram {
    pub metric: LodMetric,
    pub thresholds: [f32; 4],
    pub scans: [Option<LodScan>; 2],
    pub fallback: Option<u8>,
}

impl LodProgram {
    pub const fn fixed(lod: Option<u8>) -> Self {
        Self {
            metric: LodMetric::Raw,
            thresholds: [0.0; 4],
            scans: [None; 2],
            fallback: lod,
        }
    }

    pub fn select_distance(self, distance: f32) -> Option<u8> {
        let distance = match self.metric {
            LodMetric::Raw => distance,
            LodMetric::Divide(scale) => distance / scale,
            LodMetric::Multiply(scale) => distance * scale,
            LodMetric::Infinite => f32::INFINITY,
        };
        for scan in self.scans.into_iter().flatten() {
            let distance = match scan.transform {
                LodTransform::Identity => distance,
                LodTransform::Multiply(scale) => distance * scale,
                LodTransform::Affine(scale, bias) => distance * scale + bias,
                LodTransform::AffinePost(scale, bias, post) => post * (distance * scale + bias),
            };
            for lod in scan.start..scan.end.min(4) {
                if distance < self.thresholds[usize::from(lod)] {
                    return Some(lod);
                }
            }
        }
        self.fallback
    }
}
