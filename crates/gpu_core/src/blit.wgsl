@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;

struct Varying {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}
@vertex fn vs(@builtin(vertex_index) i: u32) -> Varying {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return Varying(vec4<f32>(uv * vec2<f32>(2., -2.) + vec2<f32>(-1., 1.), 0., 1.), uv);
}
@fragment fn fs(in: Varying) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSample(source,source_sampler,in.uv).rgb,1.);
}
@fragment fn fs_encode_srgb(in: Varying) -> @location(0) vec4<f32> {
    let rgb = textureSample(source,source_sampler,in.uv).rgb;
    let encoded = select(rgb * 12.92, 1.055 * pow(max(rgb, vec3(0.)),vec3(1./2.4)) - 0.055, rgb > vec3(0.0031308));
    return vec4<f32>(encoded, 1.);
}
