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
@fragment fn fs_linear(in: Varying) -> @location(0) vec4<f32> {
    return textureSample(source,source_sampler,in.uv);
}
@fragment fn fs_srgb(in: Varying) -> @location(0) vec4<f32> {
    let color = textureSample(source,source_sampler,in.uv);
    let rgb = select(color.rgb / 12.92, pow(max((color.rgb + 0.055)/1.055,vec3(0.)),vec3(2.4)), color.rgb > vec3(0.04045));
    return vec4<f32>(rgb,color.a);
}
@fragment fn fs_oklab(in: Varying) -> @location(0) vec4<f32> {
    let color=textureSample(source,source_sampler,in.uv);
    let lms=vec3(
        color.r+0.3963377774*color.g+0.2158037573*color.b,
        color.r-0.1055613458*color.g-0.0638541728*color.b,
        color.r-0.0894841775*color.g-1.2914855480*color.b
    );
    let t=lms*lms*lms;
    let rgb=vec3(
        4.0767416621*t.x-3.3077115913*t.y+0.2309699292*t.z,
        -1.2684380046*t.x+2.6097574011*t.y-0.3413193965*t.z,
        -0.0041960863*t.x-0.7034186147*t.y+1.7076147010*t.z
    );
    return vec4<f32>(rgb,color.a);
}
