




pub fn decode_model_lighting_sample(sample: [f32; 3]) -> [f32; 3] {
    let scaled = [
        sample[0] + sample[0],
        sample[1] + sample[1],
        sample[2] + sample[2],
    ];
    [
        scaled[0] * scaled[0],
        scaled[1] * scaled[1],
        scaled[2] * scaled[2],
    ]
}

pub fn lit_albedo(color_map: [f32; 3], vertex_color: [f32; 3]) -> [f32; 3] {
    let tinted = [
        color_map[0] * vertex_color[0],
        color_map[1] * vertex_color[1],
        color_map[2] * vertex_color[2],
    ];
    [
        tinted[0] * tinted[0],
        tinted[1] * tinted[1],
        tinted[2] * tinted[2],
    ]
}





pub const MODEL_LIGHTING_LOCAL_TILE_LOOKUP_SCALE: f32 =
    crate::expand::MODEL_LIGHTING_LOOKUP_SCALE_W;

pub fn lit_fragment_color(
    lit_albedo: [f32; 3],
    decoded_lighting: [f32; 3],
    specular_term: [f32; 3],
) -> [f32; 3] {
    [
        lit_albedo[0] * decoded_lighting[0] + specular_term[0],
        lit_albedo[1] * decoded_lighting[1] + specular_term[1],
        lit_albedo[2] * decoded_lighting[2] + specular_term[2],
    ]
}
