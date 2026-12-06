struct VsIn {
    @location(0) xyzw: vec4<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec2<f32>,
}

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
}

struct Params {
    set2d: vec4<f32>,
    upscale: vec4<f32>,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var color_tex: texture_2d<f32>;
@group(0) @binding(2) var color_samp: sampler;

@vertex
fn vs_tess(in: VsIn) -> VsOut {
    var out: VsOut;
    let x = in.xyzw.x * params.set2d.x + params.set2d.z;
    let y = in.xyzw.y * params.set2d.y + params.set2d.w;
    out.clip = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = in.uv;

    out.color = vec4<f32>(in.color.b, in.color.g, in.color.r, in.color.a);
    return out;
}

fn luma_alpha(c: vec4<f32>) -> f32 {
    return dot(c.rgb, vec3<f32>(0.299, 0.587, 0.114)) * 0.65 + c.a * 0.35;
}

fn sample_catmull_rom_5tap(uv: vec2<f32>, tex_size: vec2<f32>) -> vec4<f32> {
    let inv_size = 1.0 / tex_size;
    let sample_pos = uv * tex_size;
    let tex_pos1 = floor(sample_pos - 0.5) + 0.5;
    let f = sample_pos - tex_pos1;

    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);

    let w12 = w1 + w2;
    let offset12 = w2 / max(w12, vec2<f32>(1e-5));

    let tc0 = (tex_pos1 - 1.0) * inv_size;
    let tc3 = (tex_pos1 + 2.0) * inv_size;
    let tc12 = (tex_pos1 + offset12) * inv_size;

    let s0 = textureSampleLevel(color_tex, color_samp, vec2<f32>(tc12.x, tc0.y), 0.0);
    let s1 = textureSampleLevel(color_tex, color_samp, vec2<f32>(tc0.x, tc12.y), 0.0);
    let s2 = textureSampleLevel(color_tex, color_samp, vec2<f32>(tc12.x, tc12.y), 0.0);
    let s3 = textureSampleLevel(color_tex, color_samp, vec2<f32>(tc3.x, tc12.y), 0.0);
    let s4 = textureSampleLevel(color_tex, color_samp, vec2<f32>(tc12.x, tc3.y), 0.0);

    let cw0 = w12.x * w0.y;
    let cw1 = w0.x * w12.y;
    let cw2 = w12.x * w12.y;
    let cw3 = w3.x * w12.y;
    let cw4 = w12.x * w3.y;
    let total_w = cw0 + cw1 + cw2 + cw3 + cw4;
    let filtered = (s0 * cw0 + s1 * cw1 + s2 * cw2 + s3 * cw3 + s4 * cw4) / max(total_w, 1e-5);

    let c00 = textureSampleLevel(color_tex, color_samp, tex_pos1 * inv_size, 0.0);
    let c10 = textureSampleLevel(color_tex, color_samp, (tex_pos1 + vec2<f32>(1.0, 0.0)) * inv_size, 0.0);
    let c01 = textureSampleLevel(color_tex, color_samp, (tex_pos1 + vec2<f32>(0.0, 1.0)) * inv_size, 0.0);
    let c11 = textureSampleLevel(color_tex, color_samp, (tex_pos1 + vec2<f32>(1.0, 1.0)) * inv_size, 0.0);
    let cmin = min(min(c00, c10), min(c01, c11));
    let cmax = max(max(c00, c10), max(c01, c11));
    return clamp(filtered, cmin, cmax);
}

fn apply_rcas_soft(center: vec4<f32>, uv: vec2<f32>, tex_size: vec2<f32>, strength: f32) -> vec4<f32> {
    let step = 0.75 / tex_size;
    let n = textureSampleLevel(color_tex, color_samp, uv + vec2<f32>(0.0, -step.y), 0.0);
    let s = textureSampleLevel(color_tex, color_samp, uv + vec2<f32>(0.0, step.y), 0.0);
    let w = textureSampleLevel(color_tex, color_samp, uv + vec2<f32>(-step.x, 0.0), 0.0);
    let e = textureSampleLevel(color_tex, color_samp, uv + vec2<f32>(step.x, 0.0), 0.0);

    let mn = min(min(n, s), min(w, e));
    let mx = max(max(n, s), max(w, e));
    let mn_l = luma_alpha(mn);
    let mx_l = luma_alpha(mx);
    let amp = clamp(min(mn_l, 1.0 - mx_l) / max(mx_l, 1e-4), 0.0, 1.0);
    let w_sharp = -sqrt(amp) * strength;
    let sharpened = (center + (n + s + w + e) * w_sharp) / (1.0 + 4.0 * w_sharp);
    return clamp(sharpened, min(mn, center), max(mx, center));
}

@fragment
fn fs_tess(in: VsOut) -> @location(0) vec4<f32> {
    let base = textureSample(color_tex, color_samp, in.uv);
    let tex_size = vec2<f32>(textureDimensions(color_tex));
    let duv_x = dpdx(in.uv) * tex_size;
    let duv_y = dpdy(in.uv) * tex_size;
    let texel_step = max(length(duv_x), length(duv_y));

    if params.upscale.x < 0.5 || tex_size.x <= 2.0 || tex_size.y <= 2.0 {
        return base * in.color;
    }

    let mag_blend = smoothstep(0.95, 0.70, texel_step);
    if mag_blend <= 0.001 {
        return base * in.color;
    }

    let cubic = sample_catmull_rom_5tap(in.uv, tex_size);
    let soft_sharp = apply_rcas_soft(cubic, in.uv, tex_size, params.upscale.y);
    return mix(base, soft_sharp, mag_blend) * in.color;
}
