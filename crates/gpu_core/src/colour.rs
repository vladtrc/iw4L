use crate::{present::SourceColour, wgpu};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rgba {
    Srgb([f32; 4]),
    Linear([f32; 4]),
}

impl Rgba {
    pub const BLACK: Self = Self::Srgb([0.0, 0.0, 0.0, 1.0]);
    pub const TRANSPARENT: Self = Self::Srgb([0.0; 4]);

    pub const fn srgb(r: f32, g: f32, b: f32) -> Self {
        Self::srgba(r, g, b, 1.0)
    }

    pub const fn srgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self::Srgb([r, g, b, a])
    }

    pub const fn linear_rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self::Linear([r, g, b, a])
    }

    pub fn srgb_array(self) -> [f32; 4] {
        match self {
            Self::Srgb(value) => value,
            Self::Linear([r, g, b, a]) => {
                [linear_to_srgb(r), linear_to_srgb(g), linear_to_srgb(b), a]
            }
        }
    }

    pub fn linear_array(self) -> [f32; 4] {
        match self {
            Self::Linear(value) => value,
            Self::Srgb([r, g, b, a]) => {
                [srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b), a]
            }
        }
    }

    pub fn srgb_bytes(self) -> [u8; 4] {
        self.srgb_array()
            .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
    }

    pub fn clear(self, target: SourceColour) -> wgpu::Color {
        let [r, g, b, a] = match target {
            SourceColour::Linear => self.linear_array(),
            SourceColour::Srgb => self.srgb_array(),
            SourceColour::Oklab => linear_to_oklab(self.linear_array()),
        };
        wgpu::Color {
            r: r.into(),
            g: g.into(),
            b: b.into(),
            a: a.into(),
        }
    }
}

pub fn srgb_to_linear(x: f32) -> f32 {
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(x: f32) -> f32 {
    if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

fn linear_to_oklab([r, g, b, alpha]: [f32; 4]) -> [f32; 4] {
    let l = (0.41222146 * r + 0.53633255 * g + 0.051445995 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.107397 * b).cbrt();
    let s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
    [
        0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
        1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
        0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
        alpha,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_encodings_preserve_alpha_and_colour() {
        let source = Rgba::srgba(0.5, 0.25, 0.75, 0.4);
        let linear = source.linear_array();
        assert!((linear[0] - 0.21404114).abs() < 1e-6);
        assert_eq!(source.srgb_bytes(), [128, 64, 191, 102]);
        for (expected, actual) in source
            .srgb_array()
            .into_iter()
            .zip(Rgba::Linear(linear).srgb_array())
        {
            assert!((expected - actual).abs() < 1e-6);
        }
        let red = Rgba::srgb(1.0, 0.0, 0.0).clear(SourceColour::Oklab);
        assert!((red.r - 0.62795536).abs() < 1e-6);
        assert!((red.g - 0.22486306).abs() < 1e-6);
        assert!((red.b - 0.12584630).abs() < 1e-6);
        assert_eq!(red.a, 1.0);
    }
}
