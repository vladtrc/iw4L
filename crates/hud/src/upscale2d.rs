//! Load-time 2D HUD texture upscaling (diagonal-gated structure-tensor EWA +
//! Catmull-Rom hybrid), transparent RGB bleeding, and sRGB-aware mipmap chain
//! generation.

const TANGENT_SIGMA: f32 = 1.20;
const NORMAL_SIGMA: f32 = 0.35;
const DIAG_BOOST: f32 = 1.18;

pub(crate) fn hud_2d_upscale_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        !matches!(
            std::env::var("IW4L_2D_CLASSIC")
                .ok()
                .as_deref()
                .map(str::trim),
            Some("1") | Some("true") | Some("yes")
        )
    })
}

/// Choose an integer load-time upscale factor for small 2D HUD color textures
/// (reticles, hitmarkers, stance/perk/weapon icons) while keeping VRAM bounded.
pub(crate) fn load_time_upscale_factor(width: u32, height: u32) -> u32 {
    let max_dim = width.max(height);
    let min_dim = width.min(height);
    if min_dim < 8 {
        1
    } else if max_dim <= 128 {
        4
    } else if max_dim <= 256 {
        2
    } else {
        1
    }
}

/// Fill RGB of fully transparent texels from neighboring opaque texels so
/// bilinear/bicubic filtering and mipmapping do not introduce dark fringes.
pub(crate) fn rgb_bleed_transparent(width: u32, height: u32, rgba: &mut [u8]) {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return;
    }
    let mut any_transparent = false;
    let mut any_opaque = false;
    for i in 0..w * h {
        if rgba[i * 4 + 3] == 0 {
            any_transparent = true;
        } else {
            any_opaque = true;
        }
        if any_transparent && any_opaque {
            break;
        }
    }
    if !any_transparent || !any_opaque {
        return;
    }
    let mut mask: Vec<bool> = (0..w * h).map(|i| rgba[i * 4 + 3] > 0).collect();
    let mut next_rgb = rgba.to_vec();
    let mut next_mask = mask.clone();
    for _ in 0..3 {
        let mut changed = false;
        for y in 0..h {
            let y0 = y.saturating_sub(1);
            let y1 = (y + 1).min(h - 1);
            for x in 0..w {
                let idx = y * w + x;
                if mask[idx] {
                    continue;
                }
                let x0 = x.saturating_sub(1);
                let x1 = (x + 1).min(w - 1);
                let mut r = 0u32;
                let mut g = 0u32;
                let mut b = 0u32;
                let mut count = 0u32;
                for ny in y0..=y1 {
                    for nx in x0..=x1 {
                        let nidx = ny * w + nx;
                        if mask[nidx] {
                            let p = nidx * 4;
                            r += u32::from(rgba[p]);
                            g += u32::from(rgba[p + 1]);
                            b += u32::from(rgba[p + 2]);
                            count += 1;
                        }
                    }
                }
                if count > 0 {
                    let p = idx * 4;
                    next_rgb[p] = (r / count) as u8;
                    next_rgb[p + 1] = (g / count) as u8;
                    next_rgb[p + 2] = (b / count) as u8;
                    next_mask[idx] = true;
                    changed = true;
                }
            }
        }
        rgba.copy_from_slice(&next_rgb);
        mask.copy_from_slice(&next_mask);
        if !changed {
            break;
        }
    }
}

#[inline]
fn luma_alpha(rgba: &[u8], idx: usize) -> f32 {
    let p = idx * 4;
    let r = f32::from(rgba[p]);
    let g = f32::from(rgba[p + 1]);
    let b = f32::from(rgba[p + 2]);
    let a = f32::from(rgba[p + 3]);
    let luma = 0.299 * r + 0.587 * g + 0.114 * b;
    (luma * (a / 255.0) * 0.65 + a * 0.35) / 255.0
}

#[inline]
fn catmull_weight(x_in: f32) -> f32 {
    let x = x_in.abs();
    if x < 1.0 {
        1.5 * x * x * x - 2.5 * x * x + 1.0
    } else if x < 2.0 {
        -0.5 * x * x * x + 2.5 * x * x - 4.0 * x + 2.0
    } else {
        0.0
    }
}

fn blur_3x3(src: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; w * h];
    const KW: [f32; 3] = [1.0, 2.0, 1.0];
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0.0f32;
            for (ky, dy) in (-1isize..=1).enumerate() {
                let yy = (y as isize + dy).clamp(0, h as isize - 1) as usize;
                let wy = KW[ky];
                for (kx, dx) in (-1isize..=1).enumerate() {
                    let xx = (x as isize + dx).clamp(0, w as isize - 1) as usize;
                    sum += src[yy * w + xx] * wy * KW[kx];
                }
            }
            out[y * w + x] = sum * (1.0 / 16.0);
        }
    }
    out
}

/// Upscale an RGBA8 image by an integer factor (`2` or `4`) using a hybrid of:
/// - premultiplied Catmull-Rom cubic interpolation on axis-aligned/flat regions
///   (preserving discrete dots, tick marks, and straight borders), and
/// - structure-tensor oriented anisotropic EWA on diagonal strokes (`25°..65°`),
///   eliminating diagonal "beading" on thin reticles, hitmarkers, and icons.
pub(crate) fn upscale_diag_ewa_catmull(
    width: u32,
    height: u32,
    rgba: &[u8],
    scale: u32,
) -> (u32, u32, Vec<u8>) {
    if scale <= 1 || width == 0 || height == 0 {
        return (width, height, rgba.to_vec());
    }
    let w = width as usize;
    let h = height as usize;
    let mut guide = vec![0.0f32; w * h];
    for i in 0..w * h {
        guide[i] = luma_alpha(rgba, i);
    }

    let at_guide = |x: isize, y: isize| -> f32 {
        let cx = x.clamp(0, w as isize - 1) as usize;
        let cy = y.clamp(0, h as isize - 1) as usize;
        guide[cy * w + cx]
    };

    let mut jxx = vec![0.0f32; w * h];
    let mut jxy = vec![0.0f32; w * h];
    let mut jyy = vec![0.0f32; w * h];
    for y in 0..h {
        let yi = y as isize;
        for x in 0..w {
            let xi = x as isize;
            let gx = (3.0 * at_guide(xi + 1, yi - 1)
                + 10.0 * at_guide(xi + 1, yi)
                + 3.0 * at_guide(xi + 1, yi + 1)
                - 3.0 * at_guide(xi - 1, yi - 1)
                - 10.0 * at_guide(xi - 1, yi)
                - 3.0 * at_guide(xi - 1, yi + 1))
                * (1.0 / 32.0);
            let gy = (3.0 * at_guide(xi - 1, yi + 1)
                + 10.0 * at_guide(xi, yi + 1)
                + 3.0 * at_guide(xi + 1, yi + 1)
                - 3.0 * at_guide(xi - 1, yi - 1)
                - 10.0 * at_guide(xi, yi - 1)
                - 3.0 * at_guide(xi + 1, yi - 1))
                * (1.0 / 32.0);
            let idx = y * w + x;
            jxx[idx] = gx * gx;
            jxy[idx] = gx * gy;
            jyy[idx] = gy * gy;
        }
    }

    let sxx = blur_3x3(&jxx, w, h);
    let sxy = blur_3x3(&jxy, w, h);
    let syy = blur_3x3(&jyy, w, h);

    // Precompute premultiplied linear RGBA so cubic/EWA filtering does not suffer
    // from sRGB gamma darkening at high-contrast borders.
    let mut srgb_lut = [0.0f32; 256];
    for (i, slot) in srgb_lut.iter_mut().enumerate() {
        *slot = srgb_u8_to_linear(i as u8);
    }
    let mut premul = vec![[0.0f32; 4]; w * h];
    for i in 0..w * h {
        let p = i * 4;
        let a = f32::from(rgba[p + 3]) * (1.0 / 255.0);
        premul[i] = [
            srgb_lut[usize::from(rgba[p])] * a,
            srgb_lut[usize::from(rgba[p + 1])] * a,
            srgb_lut[usize::from(rgba[p + 2])] * a,
            a,
        ];
    }

    let ow = w * scale as usize;
    let oh = h * scale as usize;
    let mut out = vec![0u8; ow * oh * 4];
    let inv_scale = 1.0 / scale as f32;

    for oy in 0..oh {
        let sy = (oy as f32 + 0.5) * inv_scale - 0.5;
        let iy0 = sy.floor() as isize;
        let fy = sy - iy0 as f32;
        let y0 = iy0.clamp(0, h as isize - 1) as usize;
        let y1 = (iy0 + 1).clamp(0, h as isize - 1) as usize;

        for ox in 0..ow {
            let sx = (ox as f32 + 0.5) * inv_scale - 0.5;
            let ix0 = sx.floor() as isize;
            let fx = sx - ix0 as f32;
            let x0 = ix0.clamp(0, w as isize - 1) as usize;
            let x1 = (ix0 + 1).clamp(0, w as isize - 1) as usize;

            let w00 = (1.0 - fx) * (1.0 - fy);
            let w10 = fx * (1.0 - fy);
            let w01 = (1.0 - fx) * fy;
            let w11 = fx * fy;
            let i00 = y0 * w + x0;
            let i10 = y0 * w + x1;
            let i01 = y1 * w + x0;
            let i11 = y1 * w + x1;

            let a = w00 * sxx[i00] + w10 * sxx[i10] + w01 * sxx[i01] + w11 * sxx[i11];
            let b = w00 * sxy[i00] + w10 * sxy[i10] + w01 * sxy[i01] + w11 * sxy[i11];
            let d = w00 * syy[i00] + w10 * syy[i10] + w01 * syy[i01] + w11 * syy[i11];

            let tr = a + d;
            let diff = a - d;
            let rad = (diff * diff + 4.0 * b * b).sqrt();
            let lam1 = 0.5 * (tr + rad);
            let lam2 = 0.5 * (tr - rad);
            let coh = (lam1 - lam2) / (lam1 + lam2 + 1e-4);
            let energy = (lam1 * 80.0).min(1.0);

            let (tx, ty, nx, ny, steer) =
                if coh * energy > 0.02 && (b.abs() > 1e-7 || diff.abs() > 1e-7) {
                    let (mut vx, mut vy) = (lam1 - d, b);
                    if vx * vx + vy * vy < 1e-12 {
                        vx = b;
                        vy = lam1 - a;
                    }
                    let inv_len = 1.0 / (vx.hypot(vy) + 1e-12);
                    let nx = vx * inv_len;
                    let ny = vy * inv_len;
                    let tx = -ny;
                    let ty = nx;
                    let diag_gate = (((tx * ty).abs() - 0.12) / 0.25).clamp(0.0, 1.0);
                    (tx, ty, nx, ny, coh * energy * diag_gate)
                } else {
                    (1.0, 0.0, 0.0, 1.0, 0.0)
                };

            let mut cr = 0.0f32;
            let mut cg = 0.0f32;
            let mut cb = 0.0f32;
            let mut ca = 0.0f32;
            let mut cw = 0.0f32;
            for dy in -1isize..=2 {
                let yy = (iy0 + dy).clamp(0, h as isize - 1) as usize;
                let wy = catmull_weight(dy as f32 - fy);
                for dx in -1isize..=2 {
                    let xx = (ix0 + dx).clamp(0, w as isize - 1) as usize;
                    let wk = catmull_weight(dx as f32 - fx) * wy;
                    let px = premul[yy * w + xx];
                    cr += px[0] * wk;
                    cg += px[1] * wk;
                    cb += px[2] * wk;
                    ca += px[3] * wk;
                    cw += wk;
                }
            }

            // Anti-ringing clamp to the surrounding 2x2 neighborhood so negative
            // Catmull-Rom lobes cannot produce dark or oversaturated edge halos.
            let p00 = premul[i00];
            let p10 = premul[i10];
            let p01 = premul[i01];
            let p11 = premul[i11];
            let min_c = [
                p00[0].min(p10[0]).min(p01[0]).min(p11[0]),
                p00[1].min(p10[1]).min(p01[1]).min(p11[1]),
                p00[2].min(p10[2]).min(p01[2]).min(p11[2]),
                p00[3].min(p10[3]).min(p01[3]).min(p11[3]),
            ];
            let max_c = [
                p00[0].max(p10[0]).max(p01[0]).max(p11[0]),
                p00[1].max(p10[1]).max(p01[1]).max(p11[1]),
                p00[2].max(p10[2]).max(p01[2]).max(p11[2]),
                p00[3].max(p10[3]).max(p01[3]).max(p11[3]),
            ];

            let (mut cr_f, mut cg_f, mut cb_f, mut ca_f) = if cw > 1e-6 {
                let inv = 1.0 / cw;
                (
                    (cr * inv).clamp(min_c[0], max_c[0]),
                    (cg * inv).clamp(min_c[1], max_c[1]),
                    (cb * inv).clamp(min_c[2], max_c[2]),
                    (ca * inv).clamp(min_c[3], max_c[3]),
                )
            } else {
                (0.0, 0.0, 0.0, 0.0)
            };

            if steer > 0.01 {
                let sig_t = 0.55 + (TANGENT_SIGMA - 0.55) * steer;
                let sig_n = 0.55 + (NORMAL_SIGMA - 0.55) * steer;
                let inv_2t = 0.5 / (sig_t * sig_t);
                let inv_2n = 0.5 / (sig_n * sig_n);
                let mut ar = 0.0f32;
                let mut ag = 0.0f32;
                let mut ab = 0.0f32;
                let mut aa = 0.0f32;
                let mut wsum = 0.0f32;
                for dy in -2isize..=3 {
                    let yy = iy0 + dy;
                    if yy < 0 || yy >= h as isize {
                        continue;
                    }
                    let ry = yy as f32 - sy;
                    let row = yy as usize * w;
                    for dx in -2isize..=3 {
                        let xx = ix0 + dx;
                        if xx < 0 || xx >= w as isize {
                            continue;
                        }
                        let rx = xx as f32 - sx;
                        let ut = rx * tx + ry * ty;
                        let un = rx * nx + ry * ny;
                        let w_k = (-(ut * ut * inv_2t + un * un * inv_2n)).exp();
                        let px = premul[row + xx as usize];
                        ar += px[0] * w_k;
                        ag += px[1] * w_k;
                        ab += px[2] * w_k;
                        aa += px[3] * w_k;
                        wsum += w_k;
                    }
                }
                if wsum > 1e-6 {
                    let inv_w = 1.0 / wsum;
                    let ewa_a = aa * inv_w;
                    // Only recover thin semi-transparent diagonal strokes (e.g. 1px
                    // reticles); never over-brighten opaque colored icons.
                    let thin_stroke = (1.0 - ewa_a).clamp(0.0, 1.0);
                    let boost = 1.0 + (DIAG_BOOST - 1.0) * steer * thin_stroke;
                    let inv = inv_w * boost;
                    let one_minus = 1.0 - steer;
                    ca_f = ca_f * one_minus + (aa * inv).min(1.0) * steer;
                    cr_f = cr_f * one_minus + (ar * inv).min(1.0) * steer;
                    cg_f = cg_f * one_minus + (ag * inv).min(1.0) * steer;
                    cb_f = cb_f * one_minus + (ab * inv).min(1.0) * steer;
                }
            }

            let dst = (oy * ow + ox) * 4;
            if ca_f > 1e-4 {
                let inv_a = 1.0 / ca_f;
                out[dst] = linear_to_srgb_u8(cr_f * inv_a);
                out[dst + 1] = linear_to_srgb_u8(cg_f * inv_a);
                out[dst + 2] = linear_to_srgb_u8(cb_f * inv_a);
                out[dst + 3] = (ca_f * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            } else {
                out[dst] = 0;
                out[dst + 1] = 0;
                out[dst + 2] = 0;
                out[dst + 3] = 0;
            }
        }
    }

    (ow as u32, oh as u32, out)
}

#[inline]
fn srgb_u8_to_linear(v: u8) -> f32 {
    let s = f32::from(v) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn linear_to_srgb_u8(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

/// Build a full mipmap chain for an RGBA8 texture, weighting RGB by alpha in
/// linear light when `srgb` is true.
pub(crate) fn build_rgba_mip_chain(
    width: u32,
    height: u32,
    base: &[u8],
    srgb: bool,
) -> (u32, Vec<u8>) {
    let mut levels = 1u32;
    let mut cur_w = width;
    let mut cur_h = height;
    let mut all = base.to_vec();
    let mut prev = base.to_vec();
    while cur_w > 1 || cur_h > 1 {
        let next_w = (cur_w / 2).max(1);
        let next_h = (cur_h / 2).max(1);
        let mut next = vec![0u8; (next_w * next_h * 4) as usize];
        for y in 0..next_h {
            for x in 0..next_w {
                let mut r = 0.0f32;
                let mut g = 0.0f32;
                let mut b = 0.0f32;
                let mut a = 0.0f32;
                let mut wsum = 0.0f32;
                for dy in 0..2 {
                    let sy = (y * 2 + dy).min(cur_h - 1);
                    for dx in 0..2 {
                        let sx = (x * 2 + dx).min(cur_w - 1);
                        let p = ((sy * cur_w + sx) * 4) as usize;
                        let alpha = f32::from(prev[p + 3]) / 255.0;
                        let weight = alpha.max(1e-4);
                        if srgb {
                            r += srgb_u8_to_linear(prev[p]) * weight;
                            g += srgb_u8_to_linear(prev[p + 1]) * weight;
                            b += srgb_u8_to_linear(prev[p + 2]) * weight;
                        } else {
                            r += (f32::from(prev[p]) / 255.0) * weight;
                            g += (f32::from(prev[p + 1]) / 255.0) * weight;
                            b += (f32::from(prev[p + 2]) / 255.0) * weight;
                        }
                        a += alpha;
                        wsum += weight;
                    }
                }
                let out = ((y * next_w + x) * 4) as usize;
                let inv = 1.0 / wsum;
                if srgb {
                    next[out] = linear_to_srgb_u8(r * inv);
                    next[out + 1] = linear_to_srgb_u8(g * inv);
                    next[out + 2] = linear_to_srgb_u8(b * inv);
                } else {
                    next[out] = (r * inv * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                    next[out + 1] = (g * inv * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                    next[out + 2] = (b * inv * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                }
                next[out + 3] = ((a * 0.25) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            }
        }
        all.extend_from_slice(&next);
        prev = next;
        cur_w = next_w;
        cur_h = next_h;
        levels += 1;
    }
    (levels, all)
}
