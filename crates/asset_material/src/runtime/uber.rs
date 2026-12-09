use std::sync::{Arc, OnceLock};

use d3d9_sm3::PassWgsl;

use crate::runtime::{PassProgramAbi, RuntimeShaderStage, SamplerSource};

pub const UBER_VERTEX_CONST_LEN: usize = 1;
pub const UBER_PIXEL_CONST_LEN: usize = 0;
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

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
        use UberClass::*;
        match self {
            LitWorldLightmap
            | LitWorldLightmapNormal
            | LitWorldLightmapNormalSpec
            | LitWorldDecal
            | UnlitWorld
            | EmissiveWorld => UberVertexKind::World,
            LitPackedProbe
            | LitPackedProbeNormal
            | LitPackedProbeNormalSpec
            | UnlitPacked
            | EmissivePacked => UberVertexKind::Packed,
            LitCachedProbe
            | LitCachedProbeNormal
            | LitCachedProbeNormalSpec
            | UnlitCached
            | EmissiveCached => UberVertexKind::Cached,
        }
    }
    pub const fn uses_normal_map(self) -> bool {
        use UberClass::*;
        matches!(
            self,
            LitWorldLightmapNormal
                | LitWorldLightmapNormalSpec
                | LitPackedProbeNormal
                | LitPackedProbeNormalSpec
                | LitCachedProbeNormal
                | LitCachedProbeNormalSpec
        )
    }
    pub const fn uses_spec_map(self) -> bool {
        use UberClass::*;
        matches!(
            self,
            LitWorldLightmapNormalSpec | LitPackedProbeNormalSpec | LitCachedProbeNormalSpec
        )
    }
    pub const fn is_unlit(self) -> bool {
        matches!(
            self,
            Self::UnlitWorld | Self::UnlitPacked | Self::UnlitCached
        )
    }
    pub const fn is_emissive(self) -> bool {
        matches!(
            self,
            Self::EmissiveWorld | Self::EmissivePacked | Self::EmissiveCached
        )
    }
    pub const fn is_world_lightmap(self) -> bool {
        use UberClass::*;
        matches!(
            self,
            LitWorldLightmap | LitWorldLightmapNormal | LitWorldLightmapNormalSpec | LitWorldDecal
        )
    }
    pub const fn index(self) -> usize {
        self as usize
    }
}

pub fn uber_shaders_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("IW4L_UBER_SHADERS").ok().map_or(true, |v| {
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
    if !uber_shaders_enabled()
        || abi.depth_to_colour
        || !abi
            .samplers
            .iter()
            .any(|s| s.dimension == d3d9_sm3::SamplerTextureDimension::D2)
    {
        return None;
    }
    // Only admit passes whose vertex shader directly consumes a full WVP
    // matrix code constant (0x6a/0x76/0x82). Passes that use camera-relative
    // VIEW_PROJECTION (0x56) + WORLD0 (0x62) separately, split WV+P, skinning,
    // or custom billboard/sky transforms stay on exact d3d9_sm3.
    let has_wvp = abi.vertex_constants.iter().any(|c| {
        matches!(c.source, crate::runtime::ConstantSource::Code { index, .. } if matches!(index, 0x6a | 0x76 | 0x82))
    });
    if !has_wvp {
        return None;
    }
    let (p, v) = (pixel_name, vertex_name);

    // Exclude exotic shaders that rely on custom UV scrolling, refraction,
    // water ripples, scope lenses, or procedural vertex deformation so they
    // stay on exact d3d9_sm3.
    const P_EXCL: &[&str] = &[
        "water",
        "refract",
        "distort",
        "scroll",
        "scope",
        "thermal",
        "nightvision",
        "sky",
        "cloud",
        "foliage",
    ];
    if P_EXCL.iter().any(|k| p.contains(k)) || v.contains("foliage") || v.contains("scroll") {
        return None;
    }

    let is_emissive = p.contains("emissive") || p.starts_with("glow_") || p.contains("_glow_");
    let is_unlit = ["unlit", "vertcol_", "effect_"]
        .iter()
        .any(|k| p.starts_with(k))
        || v.starts_with("unlit")
        || v.starts_with("vertcol_");
    let is_decal = p.contains("decal") || p.contains("blend");

    const P_LIT_PROBE: &[&str] = &[
        "lp_",
        "pimp_shader_lprobe_",
        "pimp_shader_lpoint_",
        "l_sm_",
        "l_hsm_",
        "l_spot_",
        "l_omni_",
        "l_r0",
        "l_b0",
        "l_t0",
    ];
    const V_LIT_PROBE: &[&str] = &["lp_", "pimp_shader_lprobe_", "pimp_shader_lpoint_"];
    let is_lit_probe_or_dyn = P_LIT_PROBE.iter().any(|k| p.starts_with(k))
        || V_LIT_PROBE.iter().any(|k| v.starts_with(k));
    let is_lit_world = p.starts_with("lm_") || v.starts_with("lm_");

    let mat_2d_count = abi
        .samplers
        .iter()
        .filter(|s| {
            s.dimension == d3d9_sm3::SamplerTextureDimension::D2
                && matches!(s.source, SamplerSource::MaterialTexture { .. })
        })
        .count();
    let has_normal =
        p.contains("n0") || p.contains("_b0") || p.contains("bump") || mat_2d_count >= 2;
    let has_spec = p.contains("s0") || p.contains("spec") || mat_2d_count >= 3;

    let pick_lit = |base, norm, spec| {
        if has_normal && has_spec {
            spec
        } else if has_normal {
            norm
        } else {
            base
        }
    };
    use UberClass::*;
    match vertex_type {
        asset_iw4::vertex_decl::WORLD_VERTEX_TYPE => {
            if is_emissive {
                Some(EmissiveWorld)
            } else if is_unlit {
                Some(UnlitWorld)
            } else if is_lit_world {
                Some(if is_decal {
                    LitWorldDecal
                } else {
                    pick_lit(
                        LitWorldLightmap,
                        LitWorldLightmapNormal,
                        LitWorldLightmapNormalSpec,
                    )
                })
            } else {
                None
            }
        }
        asset_iw4::vertex_decl::PACKED_VERTEX_TYPE => {
            if is_emissive {
                Some(EmissivePacked)
            } else if is_unlit {
                Some(UnlitPacked)
            } else if is_lit_probe_or_dyn {
                Some(pick_lit(
                    LitPackedProbe,
                    LitPackedProbeNormal,
                    LitPackedProbeNormalSpec,
                ))
            } else {
                None
            }
        }
        asset_iw4::vertex_decl::STATICMODELCACHE_VERTEX_TYPE => {
            if is_emissive {
                Some(EmissiveCached)
            } else if is_unlit {
                Some(UnlitCached)
            } else if is_lit_probe_or_dyn {
                Some(pick_lit(
                    LitCachedProbe,
                    LitCachedProbeNormal,
                    LitCachedProbeNormalSpec,
                ))
            } else {
                None
            }
        }
        _ => None,
    }
}

const UBER_HEADER_TOP: &str = r#"enable wgpu_binding_array;
struct Sm3ConstantArena { c: array<vec4<f32>> }
@group(0) @binding(0) var<storage, read> sm3_constants: Sm3ConstantArena;
@group(0) @binding(1) var<storage, read> sm3_material_slots: array<u32>;
"#;

const UBER_HEADER_REST: &str = r#"@group(1) @binding(0) var sm3_textures_2d: binding_array<texture_2d<f32>>;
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

fn uber_slot_word(slot_base: u32, idx: u32) -> u32 {
    return sm3_material_slots[slot_base + idx];
}

fn uber_sample_2d(slot_base: u32, slot_idx: u32, uv: vec2<f32>) -> vec4<f32> {
    let w = uber_slot_word(slot_base, slot_idx);
    return textureSample(sm3_textures_2d[w & 0xFFFFu], sm3_samplers[w >> 16u], uv);
}

fn uber_apply_fog(world_pos: vec3<f32>, rgb: vec3<f32>) -> vec3<f32> {
    let fog = sm3_view.code_consts[0x25u];
    let fog_col = sm3_view.code_consts[0x26u].rgb;
    let dist = length(world_pos);
    let fog_t = clamp(exp(dist * fog.z + fog.w), fog.y, 1.0);
    return mix(fog_col, rgb, fog_t);
}
"#;

fn uber_entrypoints() -> String {
    const ATEST: [(&str, Option<&str>); 5] = [
        ("", None),
        ("_atest0", Some("c.a <= 0.0")),
        ("_atest1", Some("c.a >= (128.0 / 255.0)")),
        ("_atest2", Some("c.a < (128.0 / 255.0)")),
        ("_atest3", Some("c.a < 1.0")),
    ];
    let mut out = String::new();
    for suffix in ["", "_effect_depth"] {
        for (name, cond) in ATEST {
            out.push_str(&format!(
                "\n@fragment\nfn sm3_fragment_main{name}{suffix}(in: Sm3Varyings) -> @location(0) vec4<f32> {{\n"
            ));
            match cond {
                None => out.push_str("    return sm3_colour_output(uber_shade(in), sm3_draws[in.sm3_constant_base].flags);\n}\n"),
                Some(c) => out.push_str(&format!(
                    "    let c = uber_shade(in);\n    if ({c}) {{ discard; }}\n    return sm3_colour_output(c, sm3_draws[in.sm3_constant_base].flags);\n}}\n"
                )),
            }
        }
    }
    out
}

fn build_uber_vertex(kind: UberVertexKind) -> String {
    let (pos_ty, pos_xyz, uv_decl, uv_expr) = match kind {
        UberVertexKind::Packed => (
            "vec4<f32>",
            "pos.xyz",
            "uv_packed: vec4<u32>",
            "vec4<f32>(unpack_iw_uv(uv_packed), 0.0, 0.0)",
        ),
        UberVertexKind::World => ("vec4<f32>", "pos.xyz", "uv_lm: vec4<f32>", "uv_lm"),
        UberVertexKind::Cached => (
            "vec3<f32>",
            "pos",
            "uv_packed: vec4<u32>",
            "vec4<f32>(unpack_iw_uv(uv_packed), 0.0, 0.0)",
        ),
    };
    format!(
        r#"
@vertex
fn sm3_vertex_main(
    @location(0) pos: {pos_ty},
    @location(1) color: vec4<f32>,
    @location(2) {uv_decl},
    @location(3) normal_packed: vec4<u32>,
    @location(4) tangent_packed: vec4<u32>,
    @builtin(instance_index) sm3_constant_base: u32,
) -> Sm3Varyings {{
    let draw = sm3_draws[sm3_constant_base];
    var clip = sm3_view.clip_from_world;
    if (draw.flags & 1u) != 0u {{ clip = sm3_view.viewmodel_clip_from_world; }}
    let world_abs = draw.world_from_local * vec4<f32>({pos_xyz}, 1.0);
    var out: Sm3Varyings;
    out.position = clip * world_abs;
    out.uv = {uv_expr};
    out.color = color;
    let n = unpack_iw_unit_vec(normal_packed);
    let t = unpack_iw_unit_vec(tangent_packed);
    out.world_normal = vec4<f32>(normalize((draw.world_from_local * vec4<f32>(n.xyz, 0.0)).xyz + vec3<f32>(0.0, 0.0, 1e-5)), 0.0);
    out.world_tangent = vec4<f32>(normalize((draw.world_from_local * vec4<f32>(t.xyz, 0.0)).xyz + vec3<f32>(0.0, 0.0, 1e-5)), t.w);
    out.world_pos = vec4<f32>(world_abs.xyz - sm3_view.view_origin.xyz, 1.0);
    out.sm3_constant_base = sm3_constant_base;
    return out;
}}
"#
    )
}

fn build_uber_shade(class: UberClass) -> String {
    if class.is_emissive() || class.is_unlit() {
        let (mat_decl, rgb_mul, a_mul) = if class.is_unlit() {
            (
                "\n    let raw_mc = sm3_view.code_consts[0x24u];\n    let mat_col = select(vec4<f32>(1.0), raw_mc, raw_mc.x >= 0.0 && raw_mc.x <= 16.0 && raw_mc.y <= 16.0 && raw_mc.z <= 16.0);",
                " * mat_col.rgb",
                " * mat_col.a",
            )
        } else {
            ("", "", "")
        };
        return format!(
            r#"
fn uber_shade(in: Sm3Varyings) -> vec4<f32> {{
    let draw = sm3_draws[in.sm3_constant_base];
    let slot_base = draw.mat_slot_base;
    let map_xy = bitcast<u32>(sm3_constants.c[draw.mat_const_base].x);
    let color_slot = map_xy & 0xFFFFu;
    let albedo = select(vec4<f32>(1.0), uber_sample_2d(slot_base, color_slot, in.uv.xy), color_slot != 0xFFFFu);{mat_decl}
    let rgb = uber_apply_fog(in.world_pos.xyz, albedo.rgb * in.color.rgb{rgb_mul});
    return vec4<f32>(rgb, albedo.a * in.color.a{a_mul});
}}
"#
        );
    }

    let normal_code = if class.uses_normal_map() {
        r#"
    var N = normalize(in.world_normal.xyz);
    if (normal_slot != 0xFFFFu) {
        let ns = uber_sample_2d(slot_base, normal_slot, in.uv.xy);
        let nx = select(ns.r, ns.a, ns.a < 0.999) * 2.0 - 1.0;
        let ny = ns.g * 2.0 - 1.0;
        let nz = sqrt(max(1.0 - nx * nx - ny * ny, 0.0001));
        let T = normalize(in.world_tangent.xyz);
        let B = cross(N, T) * in.world_tangent.w;
        N = normalize(T * nx + B * ny + N * nz);
    }
"#
    } else {
        "\n    let N = normalize(in.world_normal.xyz);\n"
    };

    let world = class.is_world_lightmap();
    let spec_code = if class.uses_spec_map() {
        let env_scale = if world { "0.25" } else { "0.30" };
        format!(
            r#"
    var spec_rgb = vec3<f32>(0.0);
    if (spec_slot != 0xFFFFu) {{
        let sp = uber_sample_2d(slot_base, spec_slot, in.uv.xy);
        let V = normalize(-in.world_pos.xyz + vec3<f32>(0.0, 0.0, 1e-5));
        let H = normalize(sun_dir + V);
        let gloss = mix(8.0, 64.0, sp.a);
        let spec_pow = pow(max(dot(N, H), 0.0), gloss);
        spec_rgb = sp.rgb * sun_spec * spec_pow * sun_vis;
        if (probe_slot != 0xFFFFu) {{
            let pw = uber_slot_word(slot_base, probe_slot);
            let R = reflect(-V, N);
            let env = textureSample(sm3_textures_cube[pw & 0xFFFFu], sm3_samplers[pw >> 16u], R).rgb;
            spec_rgb = spec_rgb + env * sp.rgb * {env_scale};
        }}
    }}
"#
        )
    } else {
        "\n    let spec_rgb = vec3<f32>(0.0);\n".to_owned()
    };

    let (gi_slots, gi_code) = if world {
        (
            "    let lm_prim_slot = map1 >> 16u;\n    let lm_sec_slot = map2 & 0xFFFFu;",
            r#"    var ambient_gi = vec3<f32>(0.35);
    if (lm_prim_slot != 0xFFFFu) {
        ambient_gi = uber_sample_2d(slot_base, lm_prim_slot, in.uv.zw).rgb;
    }
    var sun_vis = 1.0;
    if (lm_sec_slot != 0xFFFFu) {
        let lm_sec = uber_sample_2d(slot_base, lm_sec_slot, in.uv.zw);
        sun_vis = lm_sec.a;
        ambient_gi = ambient_gi + lm_sec.rgb * 0.25;
    }"#,
        )
    } else {
        (
            "    let ml3d_slot = map2 >> 16u;",
            r#"    var ambient_gi = draw.light_probe_ambient.rgb;
    var sun_vis = 1.0;
    if (ml3d_slot != 0xFFFFu) {
        let mlw = uber_slot_word(slot_base, ml3d_slot);
        let base_coords = draw.lighting_coords.xyz;
        let lookup_scale = sm3_view.code_consts[0x22u].xyz;
        let luv = base_coords + N * lookup_scale;
        let sample3d = textureSample(sm3_textures_3d[mlw & 0xFFFFu], sm3_samplers[mlw >> 16u], luv);
        ambient_gi = sample3d.rgb;
        sun_vis = sample3d.a;
    }"#,
        )
    };

    format!(
        r#"
fn uber_shade(in: Sm3Varyings) -> vec4<f32> {{
    let draw = sm3_draws[in.sm3_constant_base];
    let slot_base = draw.mat_slot_base;
    let map_row = sm3_constants.c[draw.mat_const_base];
    let map0 = bitcast<u32>(map_row.x);
    let map1 = bitcast<u32>(map_row.y);
    let map2 = bitcast<u32>(map_row.z);
    let map3 = bitcast<u32>(map_row.w);
    let color_slot = map0 & 0xFFFFu;
    let normal_slot = map0 >> 16u;
    let spec_slot = map1 & 0xFFFFu;
{gi_slots}
    let probe_slot = map3 & 0xFFFFu;

    let albedo = select(vec4<f32>(1.0), uber_sample_2d(slot_base, color_slot, in.uv.xy), color_slot != 0xFFFFu);
{normal_code}
    let light = sm3_lights[draw.light_index];
    let sun_dir = normalize(light.position.xyz + vec3<f32>(0.0, 0.0, 1e-5));
    let sun_diff = light.diffuse.rgb;
    let sun_spec = light.specular.rgb;

{gi_code}
    let ndotl = max(dot(N, sun_dir), 0.0);
{spec_code}
    let lit = albedo.rgb * in.color.rgb * (ambient_gi + sun_diff * ndotl * sun_vis) + spec_rgb;
    let final_rgb = uber_apply_fog(in.world_pos.xyz, lit);
    return vec4<f32>(final_rgb, albedo.a * in.color.a);
}}
"#
    )
}

fn build_uber_wgsl(class: UberClass) -> String {
    format!(
        "{UBER_HEADER_TOP}{}{UBER_HEADER_REST}{}{}{}{}",
        d3d9_sm3::STRUCTURED_SCENE_WGSL_DECLS,
        d3d9_sm3::srgb_output_wgsl(),
        build_uber_vertex(class.vertex_kind()),
        build_uber_shade(class),
        uber_entrypoints()
    )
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
            structured: true,
        })
    }))
}

pub fn is_wvp_code_index(stage: RuntimeShaderStage, index: u16) -> bool {
    stage == RuntimeShaderStage::Vertex && matches!(index, 0x6a | 0x76 | 0x82)
}

pub fn is_world_code_index(stage: RuntimeShaderStage, index: u16) -> bool {
    stage == RuntimeShaderStage::Vertex && matches!(index, 0x62 | 0x6e | 0x7a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::shader_wgsl::validate_wgsl;

    #[test]
    fn all_uber_wgsl_modules_validate() {
        let all = [
            UberClass::LitWorldLightmap,
            UberClass::LitWorldLightmapNormal,
            UberClass::LitWorldLightmapNormalSpec,
            UberClass::LitWorldDecal,
            UberClass::LitPackedProbe,
            UberClass::LitPackedProbeNormal,
            UberClass::LitPackedProbeNormalSpec,
            UberClass::LitCachedProbe,
            UberClass::LitCachedProbeNormal,
            UberClass::LitCachedProbeNormalSpec,
            UberClass::UnlitWorld,
            UberClass::UnlitPacked,
            UberClass::UnlitCached,
            UberClass::EmissiveWorld,
            UberClass::EmissivePacked,
            UberClass::EmissiveCached,
        ];
        for class in all {
            let module = uber_pass_wgsl(class);
            assert!(module.structured, "{class:?} must be structured");
            validate_wgsl(&module.source)
                .unwrap_or_else(|err| panic!("uber WGSL invalid for {class:?}: {err:?}"));
        }
    }
}
