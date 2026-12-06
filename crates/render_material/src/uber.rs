use std::sync::{Arc, OnceLock};

use d3d9_sm3::PassWgsl;

use crate::{PassProgramAbi, RuntimeShaderStage, SamplerSource};

pub const UBER_VERTEX_CONST_LEN: usize = 8;
pub const UBER_PIXEL_CONST_LEN: usize = 8;
pub const UBER_SLOT_ROW_BASE: usize = UBER_VERTEX_CONST_LEN + UBER_PIXEL_CONST_LEN;
pub const UBER_SLOT_NONE: u32 = 0xFFFF;
pub const UBER_TS_COLOR_MAP: u8 = 2;
pub const UBER_TS_NORMAL_MAP: u8 = 5;
pub const UBER_TS_SPECULAR_MAP: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UberVertexKind {
    Packed,
    World,
    Cached,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UberClass {
    LitWorldLightmap,
    LitWorldLightmapNormal,
    LitWorldLightmapNormalSpec,
    LitWorldDecal,
    LitPackedProbe,
    LitPackedProbeNormal,
    LitPackedProbeNormalSpec,
    LitCachedProbe,
    LitCachedProbeNormal,
    LitCachedProbeNormalSpec,
    UnlitWorld,
    UnlitPacked,
    UnlitCached,
    EmissiveWorld,
    EmissivePacked,
    EmissiveCached,
}

impl UberClass {
    pub const fn vertex_kind(self) -> UberVertexKind {
        match self {
            Self::LitWorldLightmap
            | Self::LitWorldLightmapNormal
            | Self::LitWorldLightmapNormalSpec
            | Self::LitWorldDecal
            | Self::UnlitWorld
            | Self::EmissiveWorld => UberVertexKind::World,
            Self::LitPackedProbe
            | Self::LitPackedProbeNormal
            | Self::LitPackedProbeNormalSpec
            | Self::UnlitPacked
            | Self::EmissivePacked => UberVertexKind::Packed,
            Self::LitCachedProbe
            | Self::LitCachedProbeNormal
            | Self::LitCachedProbeNormalSpec
            | Self::UnlitCached
            | Self::EmissiveCached => UberVertexKind::Cached,
        }
    }

    pub const fn uses_normal_map(self) -> bool {
        matches!(
            self,
            Self::LitWorldLightmapNormal
                | Self::LitWorldLightmapNormalSpec
                | Self::LitPackedProbeNormal
                | Self::LitPackedProbeNormalSpec
                | Self::LitCachedProbeNormal
                | Self::LitCachedProbeNormalSpec
        )
    }

    pub const fn uses_spec_map(self) -> bool {
        matches!(
            self,
            Self::LitWorldLightmapNormalSpec
                | Self::LitPackedProbeNormalSpec
                | Self::LitCachedProbeNormalSpec
        )
    }

    pub const fn is_unlit(self) -> bool {
        matches!(self, Self::UnlitWorld | Self::UnlitPacked | Self::UnlitCached)
    }

    pub const fn is_emissive(self) -> bool {
        matches!(
            self,
            Self::EmissiveWorld | Self::EmissivePacked | Self::EmissiveCached
        )
    }

    pub const fn is_world_lightmap(self) -> bool {
        matches!(
            self,
            Self::LitWorldLightmap
                | Self::LitWorldLightmapNormal
                | Self::LitWorldLightmapNormalSpec
                | Self::LitWorldDecal
        )
    }

    pub const fn index(self) -> usize {
        match self {
            Self::LitWorldLightmap => 0,
            Self::LitWorldLightmapNormal => 1,
            Self::LitWorldLightmapNormalSpec => 2,
            Self::LitWorldDecal => 3,
            Self::LitPackedProbe => 4,
            Self::LitPackedProbeNormal => 5,
            Self::LitPackedProbeNormalSpec => 6,
            Self::LitCachedProbe => 7,
            Self::LitCachedProbeNormal => 8,
            Self::LitCachedProbeNormalSpec => 9,
            Self::UnlitWorld => 10,
            Self::UnlitPacked => 11,
            Self::UnlitCached => 12,
            Self::EmissiveWorld => 13,
            Self::EmissivePacked => 14,
            Self::EmissiveCached => 15,
        }
    }
}

pub fn uber_shaders_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("IW4L_UBER_SHADERS")
            .ok()
            .map_or(true, |v| {
                !matches!(v.as_str(), "0" | "false" | "FALSE" | "no" | "off")
            })
    })
}

pub fn classify_uber_class(
    vertex_name: &str,
    pixel_name: &str,
    vertex_type: u8,
    abi: &PassProgramAbi,
) -> Option<UberClass> {
    if !uber_shaders_enabled() {
        return None;
    }
    if abi.depth_to_colour || abi.samplers.is_empty() {
        return None;
    }
    let has_2d_sampler = abi
        .samplers
        .iter()
        .any(|s| s.dimension == d3d9_sm3::SamplerTextureDimension::D2);
    if !has_2d_sampler {
        return None;
    }
    // Only admit passes whose vertex shader directly consumes a full WVP
    // matrix code constant (0x6a/0x76/0x82). Passes that use camera-relative
    // VIEW_PROJECTION (0x56) + WORLD0 (0x62) separately, split WV+P, skinning,
    // or custom billboard/sky transforms stay on exact d3d9_sm3.
    let has_wvp = abi.vertex_constants.iter().any(|c| {
        matches!(
            c.source,
            crate::ConstantSource::Code { index, .. } if matches!(index, 0x6a | 0x76 | 0x82)
        )
    });
    if !has_wvp {
        return None;
    }
    let p = pixel_name;
    let v = vertex_name;

    // Exclude exotic shaders that rely on custom UV scrolling, refraction,
    // water ripples, scope lenses, or procedural vertex deformation so they
    // stay on exact d3d9_sm3.
    if p.contains("water")
        || p.contains("refract")
        || p.contains("distort")
        || p.contains("scroll")
        || p.contains("scope")
        || p.contains("thermal")
        || p.contains("nightvision")
        || p.contains("sky")
        || p.contains("cloud")
        || p.contains("foliage")
        || v.contains("foliage")
        || v.contains("scroll")
    {
        return None;
    }

    let is_emissive = p.contains("emissive") || p.starts_with("glow_") || p.contains("_glow_");
    let is_unlit = p.starts_with("unlit")
        || p.starts_with("vertcol_")
        || p.starts_with("effect_")
        || v.starts_with("unlit")
        || v.starts_with("vertcol_");
    let is_decal = p.contains("decal") || p.contains("blend");

    let is_lit_probe_or_dyn = p.starts_with("lp_")
        || p.starts_with("pimp_shader_lprobe_")
        || p.starts_with("pimp_shader_lpoint_")
        || p.starts_with("l_sm_")
        || p.starts_with("l_hsm_")
        || p.starts_with("l_spot_")
        || p.starts_with("l_omni_")
        || p.starts_with("l_r0")
        || p.starts_with("l_b0")
        || p.starts_with("l_t0")
        || v.starts_with("lp_")
        || v.starts_with("pimp_shader_lprobe_")
        || v.starts_with("pimp_shader_lpoint_");

    let is_lit_world = p.starts_with("lm_") || v.starts_with("lm_");

    let mat_2d_count = abi
        .samplers
        .iter()
        .filter(|s| {
            s.dimension == d3d9_sm3::SamplerTextureDimension::D2
                && matches!(s.source, SamplerSource::MaterialTexture { .. })
        })
        .count();
    let has_normal_hint = p.contains("n0") || p.contains("_b0") || p.contains("bump") || mat_2d_count >= 2;
    let has_spec_hint = p.contains("s0") || p.contains("spec") || mat_2d_count >= 3;

    match vertex_type {
        asset_iw4::vertex_decl::WORLD_VERTEX_TYPE => {
            if is_emissive {
                Some(UberClass::EmissiveWorld)
            } else if is_unlit {
                Some(UberClass::UnlitWorld)
            } else if is_lit_world {
                if is_decal {
                    Some(UberClass::LitWorldDecal)
                } else if has_normal_hint && has_spec_hint {
                    Some(UberClass::LitWorldLightmapNormalSpec)
                } else if has_normal_hint {
                    Some(UberClass::LitWorldLightmapNormal)
                } else {
                    Some(UberClass::LitWorldLightmap)
                }
            } else {
                None
            }
        }
        asset_iw4::vertex_decl::PACKED_VERTEX_TYPE => {
            if is_emissive {
                Some(UberClass::EmissivePacked)
            } else if is_unlit {
                Some(UberClass::UnlitPacked)
            } else if is_lit_probe_or_dyn {
                if has_normal_hint && has_spec_hint {
                    Some(UberClass::LitPackedProbeNormalSpec)
                } else if has_normal_hint {
                    Some(UberClass::LitPackedProbeNormal)
                } else {
                    Some(UberClass::LitPackedProbe)
                }
            } else {
                None
            }
        }
        asset_iw4::vertex_decl::STATICMODELCACHE_VERTEX_TYPE => {
            if is_emissive {
                Some(UberClass::EmissiveCached)
            } else if is_unlit {
                Some(UberClass::UnlitCached)
            } else if is_lit_probe_or_dyn {
                if has_normal_hint && has_spec_hint {
                    Some(UberClass::LitCachedProbeNormalSpec)
                } else if has_normal_hint {
                    Some(UberClass::LitCachedProbeNormal)
                } else {
                    Some(UberClass::LitCachedProbe)
                }
            } else {
                None
            }
        }
        _ => None,
    }
}

const UBER_HEADER: &str = r#"enable wgpu_binding_array;
struct Sm3ConstantArena { c: array<vec4<f32>> }
@group(0) @binding(0) var<storage, read> sm3_constants: Sm3ConstantArena;
@group(1) @binding(0) var sm3_textures_2d: binding_array<texture_2d<f32>>;
@group(1) @binding(1) var sm3_textures_cube: binding_array<texture_cube<f32>>;
@group(1) @binding(2) var sm3_textures_3d: binding_array<texture_3d<f32>>;
@group(1) @binding(3) var sm3_samplers: binding_array<sampler>;

struct Sm3Varyings {
    @builtin(position) @invariant position: vec4<f32>,
    @location(0) uv: vec4<f32>,
    @location(1) color: vec4<f32>,
    @location(2) world_normal: vec4<f32>,
    @location(3) world_tangent: vec4<f32>,
    @location(4) world_pos: vec4<f32>,
    @interpolate(flat) @location(5) sm3_constant_base: u32,
}

fn unpack_iw_uv(v: vec4<u32>) -> vec2<f32> {
    let packed = (v.x & 0xFFu) | ((v.y & 0xFFu) << 8u) | ((v.z & 0xFFu) << 16u) | ((v.w & 0xFFu) << 24u);
    return unpack2x16float(packed);
}

fn unpack_iw_unit_vec(v: vec4<u32>) -> vec4<f32> {
    let n = (vec3<f32>(f32(v.x), f32(v.y), f32(v.z)) - vec3<f32>(127.0)) / 127.0;
    let sign = select(-1.0, 1.0, v.w >= 128u);
    return vec4<f32>(normalize(n + vec3<f32>(0.0, 0.0, 1e-5)), sign);
}

fn transform_clip(base: u32, p: vec3<f32>) -> vec4<f32> {
    let p4 = vec4<f32>(p, 1.0);
    return vec4<f32>(
        dot(p4, sm3_constants.c[base + 0u]),
        dot(p4, sm3_constants.c[base + 1u]),
        dot(p4, sm3_constants.c[base + 2u]),
        dot(p4, sm3_constants.c[base + 3u]),
    );
}

fn transform_world_pos(base: u32, p: vec3<f32>) -> vec3<f32> {
    let p4 = vec4<f32>(p, 1.0);
    return vec3<f32>(
        dot(p4, sm3_constants.c[base + 4u]),
        dot(p4, sm3_constants.c[base + 5u]),
        dot(p4, sm3_constants.c[base + 6u]),
    );
}

fn transform_world_dir(base: u32, d: vec3<f32>) -> vec3<f32> {
    let r = vec3<f32>(
        dot(d, sm3_constants.c[base + 4u].xyz),
        dot(d, sm3_constants.c[base + 5u].xyz),
        dot(d, sm3_constants.c[base + 6u].xyz),
    );
    return normalize(r + vec3<f32>(0.0, 0.0, 1e-5));
}

fn uber_slot_word(base: u32, idx: u32) -> u32 {
    let row = sm3_constants.c[base + 16u + (idx >> 2u)];
    let lane = idx & 3u;
    if (lane == 0u) { return bitcast<u32>(row.x); }
    if (lane == 1u) { return bitcast<u32>(row.y); }
    if (lane == 2u) { return bitcast<u32>(row.z); }
    return bitcast<u32>(row.w);
}

fn uber_sample_2d(base: u32, slot_idx: u32, uv: vec2<f32>) -> vec4<f32> {
    let w = uber_slot_word(base, slot_idx);
    return textureSample(sm3_textures_2d[w & 0xFFFFu], sm3_samplers[w >> 16u], uv);
}

fn uber_apply_fog(base: u32, world_pos: vec3<f32>, rgb: vec3<f32>) -> vec3<f32> {
    let fog = sm3_constants.c[base + 7u];
    let fog_col = sm3_constants.c[base + 11u].rgb;
    let dist = length(world_pos);
    let fog_t = clamp(exp(dist * fog.z + fog.w), fog.y, 1.0);
    return mix(fog_col, rgb, fog_t);
}
"#;

const UBER_ENTRYPOINTS: &str = r#"
@fragment
fn sm3_fragment_main(in: Sm3Varyings) -> @location(0) vec4<f32> {
    return uber_shade(in);
}

@fragment
fn sm3_fragment_main_atest0(in: Sm3Varyings) -> @location(0) vec4<f32> {
    let c = uber_shade(in);
    if (c.a <= 0.0) { discard; }
    return c;
}

@fragment
fn sm3_fragment_main_atest1(in: Sm3Varyings) -> @location(0) vec4<f32> {
    let c = uber_shade(in);
    if (c.a >= (128.0 / 255.0)) { discard; }
    return c;
}

@fragment
fn sm3_fragment_main_atest2(in: Sm3Varyings) -> @location(0) vec4<f32> {
    let c = uber_shade(in);
    if (c.a < (128.0 / 255.0)) { discard; }
    return c;
}

@fragment
fn sm3_fragment_main_atest3(in: Sm3Varyings) -> @location(0) vec4<f32> {
    let c = uber_shade(in);
    if (c.a < 1.0) { discard; }
    return c;
}

@fragment
fn sm3_fragment_main_effect_depth(in: Sm3Varyings) -> @location(0) vec4<f32> {
    return uber_shade(in);
}

@fragment
fn sm3_fragment_main_atest0_effect_depth(in: Sm3Varyings) -> @location(0) vec4<f32> {
    let c = uber_shade(in);
    if (c.a <= 0.0) { discard; }
    return c;
}

@fragment
fn sm3_fragment_main_atest1_effect_depth(in: Sm3Varyings) -> @location(0) vec4<f32> {
    let c = uber_shade(in);
    if (c.a >= (128.0 / 255.0)) { discard; }
    return c;
}

@fragment
fn sm3_fragment_main_atest2_effect_depth(in: Sm3Varyings) -> @location(0) vec4<f32> {
    let c = uber_shade(in);
    if (c.a < (128.0 / 255.0)) { discard; }
    return c;
}

@fragment
fn sm3_fragment_main_atest3_effect_depth(in: Sm3Varyings) -> @location(0) vec4<f32> {
    let c = uber_shade(in);
    if (c.a < 1.0) { discard; }
    return c;
}
"#;

fn build_uber_wgsl(class: UberClass) -> String {
    let vs = match class.vertex_kind() {
        UberVertexKind::Packed => r#"
@vertex
fn sm3_vertex_main(
    @location(0) pos: vec4<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv_packed: vec4<u32>,
    @location(3) normal_packed: vec4<u32>,
    @location(4) tangent_packed: vec4<u32>,
    @builtin(instance_index) sm3_constant_base: u32,
) -> Sm3Varyings {
    var out: Sm3Varyings;
    out.position = transform_clip(sm3_constant_base, pos.xyz);
    out.uv = vec4<f32>(unpack_iw_uv(uv_packed), 0.0, 0.0);
    out.color = color;
    let n = unpack_iw_unit_vec(normal_packed);
    let t = unpack_iw_unit_vec(tangent_packed);
    out.world_normal = vec4<f32>(transform_world_dir(sm3_constant_base, n.xyz), 0.0);
    out.world_tangent = vec4<f32>(transform_world_dir(sm3_constant_base, t.xyz), t.w);
    out.world_pos = vec4<f32>(transform_world_pos(sm3_constant_base, pos.xyz), 1.0);
    out.sm3_constant_base = sm3_constant_base;
    return out;
}
"#,
        UberVertexKind::World => r#"
@vertex
fn sm3_vertex_main(
    @location(0) pos: vec4<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv_lm: vec4<f32>,
    @location(3) normal_packed: vec4<u32>,
    @location(4) tangent_packed: vec4<u32>,
    @builtin(instance_index) sm3_constant_base: u32,
) -> Sm3Varyings {
    var out: Sm3Varyings;
    out.position = transform_clip(sm3_constant_base, pos.xyz);
    out.uv = uv_lm;
    out.color = color;
    let n = unpack_iw_unit_vec(normal_packed);
    let t = unpack_iw_unit_vec(tangent_packed);
    out.world_normal = vec4<f32>(transform_world_dir(sm3_constant_base, n.xyz), 0.0);
    out.world_tangent = vec4<f32>(transform_world_dir(sm3_constant_base, t.xyz), t.w);
    out.world_pos = vec4<f32>(transform_world_pos(sm3_constant_base, pos.xyz), 1.0);
    out.sm3_constant_base = sm3_constant_base;
    return out;
}
"#,
        UberVertexKind::Cached => r#"
@vertex
fn sm3_vertex_main(
    @location(0) pos: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv_packed: vec4<u32>,
    @location(3) normal_packed: vec4<u32>,
    @location(4) tangent_packed: vec4<u32>,
    @builtin(instance_index) sm3_constant_base: u32,
) -> Sm3Varyings {
    var out: Sm3Varyings;
    out.position = transform_clip(sm3_constant_base, pos);
    out.uv = vec4<f32>(unpack_iw_uv(uv_packed), 0.0, 0.0);
    out.color = color;
    let n = unpack_iw_unit_vec(normal_packed);
    let t = unpack_iw_unit_vec(tangent_packed);
    out.world_normal = vec4<f32>(transform_world_dir(sm3_constant_base, n.xyz), 0.0);
    out.world_tangent = vec4<f32>(transform_world_dir(sm3_constant_base, t.xyz), t.w);
    out.world_pos = vec4<f32>(transform_world_pos(sm3_constant_base, pos), 1.0);
    out.sm3_constant_base = sm3_constant_base;
    return out;
}
"#,
    };

    let fs_body = if class.is_emissive() {
        r#"
fn uber_shade(in: Sm3Varyings) -> vec4<f32> {
    let base = in.sm3_constant_base;
    let map_xy = bitcast<u32>(sm3_constants.c[base + 15u].x);
    let color_slot = map_xy & 0xFFFFu;
    let albedo = select(vec4<f32>(1.0), uber_sample_2d(base, color_slot, in.uv.xy), color_slot != 0xFFFFu);
    let rgb = uber_apply_fog(base, in.world_pos.xyz, albedo.rgb * in.color.rgb);
    return vec4<f32>(rgb, albedo.a * in.color.a);
}
"#
    } else if class.is_unlit() {
        r#"
fn uber_shade(in: Sm3Varyings) -> vec4<f32> {
    let base = in.sm3_constant_base;
    let map_xy = bitcast<u32>(sm3_constants.c[base + 15u].x);
    let color_slot = map_xy & 0xFFFFu;
    let albedo = select(vec4<f32>(1.0), uber_sample_2d(base, color_slot, in.uv.xy), color_slot != 0xFFFFu);
    let mat_col = sm3_constants.c[base + 14u];
    let rgb = uber_apply_fog(base, in.world_pos.xyz, albedo.rgb * in.color.rgb * mat_col.rgb);
    return vec4<f32>(rgb, albedo.a * in.color.a * mat_col.a);
}
"#
    } else if class.is_world_lightmap() {
        let normal_code = if class.uses_normal_map() {
            r#"
    var N = normalize(in.world_normal.xyz);
    if (normal_slot != 0xFFFFu) {
        let ns = uber_sample_2d(base, normal_slot, in.uv.xy);
        let nx = select(ns.r, ns.a, ns.a < 0.999) * 2.0 - 1.0;
        let ny = ns.g * 2.0 - 1.0;
        let nz = sqrt(max(1.0 - nx * nx - ny * ny, 0.0001));
        let T = normalize(in.world_tangent.xyz);
        let B = cross(N, T) * in.world_tangent.w;
        N = normalize(T * nx + B * ny + N * nz);
    }
"#
        } else {
            r#"
    let N = normalize(in.world_normal.xyz);
"#
        };
        let spec_code = if class.uses_spec_map() {
            r#"
    var spec_rgb = vec3<f32>(0.0);
    if (spec_slot != 0xFFFFu) {
        let sp = uber_sample_2d(base, spec_slot, in.uv.xy);
        let V = normalize(-in.world_pos.xyz + vec3<f32>(0.0, 0.0, 1e-5));
        let H = normalize(sun_dir + V);
        let gloss = mix(8.0, 64.0, sp.a);
        let spec_pow = pow(max(dot(N, H), 0.0), gloss);
        spec_rgb = sp.rgb * sun_spec * spec_pow * sun_vis;
        if (probe_slot != 0xFFFFu) {
            let pw = uber_slot_word(base, probe_slot);
            let R = reflect(-V, N);
            let env = textureSample(sm3_textures_cube[pw & 0xFFFFu], sm3_samplers[pw >> 16u], R).rgb;
            spec_rgb = spec_rgb + env * sp.rgb * 0.25;
        }
    }
"#
        } else {
            r#"
    let spec_rgb = vec3<f32>(0.0);
"#
        };
        return format!(
            "{UBER_HEADER}{vs}
fn uber_shade(in: Sm3Varyings) -> vec4<f32> {{
    let base = in.sm3_constant_base;
    let map0 = bitcast<u32>(sm3_constants.c[base + 15u].x);
    let map1 = bitcast<u32>(sm3_constants.c[base + 15u].y);
    let map2 = bitcast<u32>(sm3_constants.c[base + 15u].z);
    let map3 = bitcast<u32>(sm3_constants.c[base + 15u].w);
    let color_slot = map0 & 0xFFFFu;
    let normal_slot = map0 >> 16u;
    let spec_slot = map1 & 0xFFFFu;
    let lm_prim_slot = map1 >> 16u;
    let lm_sec_slot = map2 & 0xFFFFu;
    let probe_slot = map3 & 0xFFFFu;

    let albedo = select(vec4<f32>(1.0), uber_sample_2d(base, color_slot, in.uv.xy), color_slot != 0xFFFFu);
{normal_code}
    let sun_dir = normalize(sm3_constants.c[base + 8u].xyz + vec3<f32>(0.0, 0.0, 1e-5));
    let sun_diff = sm3_constants.c[base + 9u].rgb;
    let sun_spec = sm3_constants.c[base + 10u].rgb;

    var ambient_gi = vec3<f32>(0.35);
    if (lm_prim_slot != 0xFFFFu) {{
        ambient_gi = uber_sample_2d(base, lm_prim_slot, in.uv.zw).rgb;
    }}
    var sun_vis = 1.0;
    if (lm_sec_slot != 0xFFFFu) {{
        let lm_sec = uber_sample_2d(base, lm_sec_slot, in.uv.zw);
        sun_vis = lm_sec.a;
        ambient_gi = ambient_gi + lm_sec.rgb * 0.25;
    }}
    let ndotl = max(dot(N, sun_dir), 0.0);
{spec_code}
    let lit = albedo.rgb * in.color.rgb * (ambient_gi + sun_diff * ndotl * sun_vis) + spec_rgb;
    let final_rgb = uber_apply_fog(base, in.world_pos.xyz, lit);
    return vec4<f32>(final_rgb, albedo.a * in.color.a);
}}
{UBER_ENTRYPOINTS}"
        );
    } else {
        // Model / weapon / static-model 3D lightprobe volume shader
        let normal_code = if class.uses_normal_map() {
            r#"
    var N = normalize(in.world_normal.xyz);
    if (normal_slot != 0xFFFFu) {
        let ns = uber_sample_2d(base, normal_slot, in.uv.xy);
        let nx = select(ns.r, ns.a, ns.a < 0.999) * 2.0 - 1.0;
        let ny = ns.g * 2.0 - 1.0;
        let nz = sqrt(max(1.0 - nx * nx - ny * ny, 0.0001));
        let T = normalize(in.world_tangent.xyz);
        let B = cross(N, T) * in.world_tangent.w;
        N = normalize(T * nx + B * ny + N * nz);
    }
"#
        } else {
            r#"
    let N = normalize(in.world_normal.xyz);
"#
        };
        let spec_code = if class.uses_spec_map() {
            r#"
    var spec_rgb = vec3<f32>(0.0);
    if (spec_slot != 0xFFFFu) {
        let sp = uber_sample_2d(base, spec_slot, in.uv.xy);
        let V = normalize(-in.world_pos.xyz + vec3<f32>(0.0, 0.0, 1e-5));
        let H = normalize(sun_dir + V);
        let gloss = mix(8.0, 64.0, sp.a);
        let spec_pow = pow(max(dot(N, H), 0.0), gloss);
        spec_rgb = sp.rgb * sun_spec * spec_pow * sun_vis;
        if (probe_slot != 0xFFFFu) {
            let pw = uber_slot_word(base, probe_slot);
            let R = reflect(-V, N);
            let env = textureSample(sm3_textures_cube[pw & 0xFFFFu], sm3_samplers[pw >> 16u], R).rgb;
            spec_rgb = spec_rgb + env * sp.rgb * 0.30;
        }
    }
"#
        } else {
            r#"
    let spec_rgb = vec3<f32>(0.0);
"#
        };
        return format!(
            "{UBER_HEADER}{vs}
fn uber_shade(in: Sm3Varyings) -> vec4<f32> {{
    let base = in.sm3_constant_base;
    let map0 = bitcast<u32>(sm3_constants.c[base + 15u].x);
    let map1 = bitcast<u32>(sm3_constants.c[base + 15u].y);
    let map2 = bitcast<u32>(sm3_constants.c[base + 15u].z);
    let map3 = bitcast<u32>(sm3_constants.c[base + 15u].w);
    let color_slot = map0 & 0xFFFFu;
    let normal_slot = map0 >> 16u;
    let spec_slot = map1 & 0xFFFFu;
    let ml3d_slot = map2 >> 16u;
    let probe_slot = map3 & 0xFFFFu;

    let albedo = select(vec4<f32>(1.0), uber_sample_2d(base, color_slot, in.uv.xy), color_slot != 0xFFFFu);
{normal_code}
    let sun_dir = normalize(sm3_constants.c[base + 8u].xyz + vec3<f32>(0.0, 0.0, 1e-5));
    let sun_diff = sm3_constants.c[base + 9u].rgb;
    let sun_spec = sm3_constants.c[base + 10u].rgb;

    var ambient_gi = sm3_constants.c[base + 14u].rgb;
    var sun_vis = 1.0;
    if (ml3d_slot != 0xFFFFu) {{
        let mlw = uber_slot_word(base, ml3d_slot);
        let base_coords = sm3_constants.c[base + 12u].xyz;
        let lookup_scale = sm3_constants.c[base + 13u].xyz;
        let luv = base_coords + N * lookup_scale;
        let sample3d = textureSample(sm3_textures_3d[mlw & 0xFFFFu], sm3_samplers[mlw >> 16u], luv);
        ambient_gi = sample3d.rgb;
        sun_vis = sample3d.a;
    }}
    let ndotl = max(dot(N, sun_dir), 0.0);
{spec_code}
    let lit = albedo.rgb * in.color.rgb * (ambient_gi + sun_diff * ndotl * sun_vis) + spec_rgb;
    let final_rgb = uber_apply_fog(base, in.world_pos.xyz, lit);
    return vec4<f32>(final_rgb, albedo.a * in.color.a);
}}
{UBER_ENTRYPOINTS}"
        );
    };

    format!("{UBER_HEADER}{vs}{fs_body}{UBER_ENTRYPOINTS}")
}

pub fn uber_pass_wgsl(class: UberClass) -> Arc<PassWgsl> {
    static CACHE: [OnceLock<Arc<PassWgsl>>; 16] = [const { OnceLock::new() }; 16];
    Arc::clone(CACHE[class.index()].get_or_init(|| {
        Arc::new(PassWgsl {
            source: build_uber_wgsl(class),
            attribute_count: 5,
            varying_count: 5,
            vertex_constant_len: UBER_VERTEX_CONST_LEN,
            pixel_constant_len: UBER_PIXEL_CONST_LEN,
            sampler_count: 1,
        })
    }))
}

pub fn is_wvp_code_index(stage: RuntimeShaderStage, index: u16) -> bool {
    stage == RuntimeShaderStage::Vertex && matches!(index, 0x6a | 0x76 | 0x82)
}

pub fn is_world_code_index(stage: RuntimeShaderStage, index: u16) -> bool {
    stage == RuntimeShaderStage::Vertex && matches!(index, 0x62 | 0x6e | 0x7a)
}
