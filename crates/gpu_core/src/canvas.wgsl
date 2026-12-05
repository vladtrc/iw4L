@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var image_sampler: sampler;
struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) colour: vec4<f32>,
    @location(2) conversion: f32,
}
@vertex fn vs(@location(0) position:vec2<f32>, @location(1) uv:vec2<f32>, @location(2) colour:vec4<f32>, @location(3) conversion:f32) -> Out {
    return Out(vec4(position,0.,1.),uv,colour,conversion);
}
fn to_linear(v: vec3<f32>) -> vec3<f32> {
    return select(v / 12.92, pow((v + 0.055) / 1.055, vec3(2.4)), v > vec3(0.04045));
}
fn to_srgb(v: vec3<f32>) -> vec3<f32> {
    return select(v * 12.92, 1.055 * pow(max(v, vec3(0.)), vec3(1./2.4)) - 0.055, v > vec3(0.0031308));
}
@fragment fn fs(in: Out) -> @location(0) vec4<f32> {
    let sampled = textureSample(image,image_sampler,in.uv);
    var rgb = sampled.rgb;
    if in.conversion > 0.5 { rgb = to_linear(rgb); }
    if in.conversion < -0.5 { rgb = to_srgb(rgb); }
    return vec4(rgb,sampled.a) * in.colour;
}
