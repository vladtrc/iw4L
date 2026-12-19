use asset_world::*;

pub fn flag_descriptors_iw5(s: &ext_iw5_fastfile::ZoneStream<'_>) -> Vec<FlagDescriptor> {
    let Some(text) = entity_string_iw5(s) else {
        return Vec::new();
    };
    parse_flag_descriptors(&decode_entity_keys(text))
}

pub fn map_script_structs_iw5(s: &ext_iw5_fastfile::ZoneStream<'_>) -> Vec<MapScriptStruct> {
    let Some(text) = entity_string_iw5(s) else {
        return Vec::new();
    };
    parse_map_script_structs(&decode_entity_keys(text))
}

pub fn map_use_triggers_iw5(s: &ext_iw5_fastfile::ZoneStream<'_>) -> Vec<MapUseTrigger> {
    let Some(text) = entity_string_iw5(s) else {
        return Vec::new();
    };
    parse_map_use_triggers(&decode_entity_keys(text))
}

pub fn airstrike_height_iw5(s: &ext_iw5_fastfile::ZoneStream<'_>) -> Option<f32> {
    parse_airstrike_height(&decode_entity_keys(entity_string_iw5(s)?))
}

pub fn minimap_corners_iw5(s: &ext_iw5_fastfile::ZoneStream<'_>) -> Option<MinimapCorners> {
    let text = entity_string_iw5(s)?;
    parse_minimap_corners(&decode_entity_keys(text))
}

pub fn worldspawn_north_yaw_iw5(s: &ext_iw5_fastfile::ZoneStream<'_>) -> Option<f32> {
    parse_worldspawn_north_yaw(&decode_entity_keys(entity_string_iw5(s)?))
}

pub fn dm_spawn_points_iw5(s: &ext_iw5_fastfile::ZoneStream<'_>) -> Vec<SpawnPoint> {
    let Some(text) = entity_string_iw5(s) else {
        return Vec::new();
    };
    parse_spawn_points(&decode_entity_keys(text), REFERENCE_MP_SPAWN_CLASSNAMES)
}

pub fn intermission_view_iw5(s: &ext_iw5_fastfile::ZoneStream<'_>) -> Option<IntermissionView> {
    let text = entity_string_iw5(s)?;
    parse_intermission_view(&decode_entity_keys(text))
}

pub fn script_model_placements_iw5(
    s: &ext_iw5_fastfile::ZoneStream<'_>,
) -> Vec<ScriptModelPlacement> {
    let Some(text) = entity_string_iw5(s) else {
        return Vec::new();
    };
    parse_script_model_placements(&decode_entity_keys(text))
}

pub fn script_brush_model_placements_iw5(
    s: &ext_iw5_fastfile::ZoneStream<'_>,
) -> Vec<ScriptBrushModelPlacement> {
    let Some(text) = entity_string_iw5(s) else {
        return Vec::new();
    };
    parse_script_brush_model_placements(&decode_entity_keys(text))
}

pub fn map_ents_entity_string_iw5<'a>(s: &'a ext_iw5_fastfile::ZoneStream<'_>) -> Option<&'a str> {
    entity_string_iw5(s)
}

fn entity_string_iw5<'a>(s: &'a ext_iw5_fastfile::ZoneStream<'_>) -> Option<&'a str> {
    let map_ents = s.map_ents()?;
    read_native_entity_string(map_ents.entity_string, map_ents.entity_chars, |p, len| {
        s.slice_at(p, 0, len).ok()
    })
}

pub fn sun_stages_iw5(s: &ext_iw5_fastfile::ZoneStream<'_>) -> Vec<MapSunStage> {
    let Some(clip) = s.clip_map() else {
        return Vec::new();
    };
    let Some(stages) = clip.stages else {
        return Vec::new();
    };
    let stride = s.layout(ext_iw5_fastfile::size::STAGE, 24);
    let ptr = s.layout(4, 8);
    capture_native_sun_stages(
        stages,
        clip.stage_count,
        stride,
        ptr,
        |p, off| s.f32_at(p, off).ok(),
        |p, off| s.u16_at(p, off).ok(),
        |p, off| s.u8_at(p, off).ok(),
        |trigger| capture_iw5_trigger_hulls(s, clip.stage_trigger, trigger),
    )
}

pub fn trigger_models_iw5(s: &ext_iw5_fastfile::ZoneStream<'_>) -> Vec<Vec<MapTriggerHull>> {
    let Some(geo) = s.map_ents() else {
        return Vec::new();
    };
    (0..geo.trigger_model_count)
        .map(|n| capture_iw5_trigger_hulls(s, geo, n).unwrap_or(Vec::new()))
        .collect()
}

fn capture_iw5_trigger_hulls(
    s: &ext_iw5_fastfile::ZoneStream<'_>,
    g: ext_iw5_fastfile::MapEntsGeometry,
    index: usize,
) -> Option<Vec<MapTriggerHull>> {
    capture_native_trigger_hulls(
        NativeTriggerGeometry {
            trigger_models: g.trigger_models,
            trigger_model_count: g.trigger_model_count,
            trigger_hulls: g.trigger_hulls,
            trigger_hull_count: g.trigger_hull_count,
            trigger_slabs: g.trigger_slabs,
            trigger_slab_count: g.trigger_slab_count,
        },
        |p, off| s.u16_at(p, off).ok(),
        |p, off| s.f32_at(p, off).ok(),
        index,
    )
}

const IW5_KEYS: &[(&str, &str)] = &[
    ("1668", "classname"),
    ("1669", "origin"),
    ("1670", "model"),
    ("1671", "spawnflags"),
    ("1672", "target"),
    ("1673", "targetname"),
    ("1676", "dmg"),
    ("1677", "angles"),
    ("1679", "script_linkname"),
    ("1774", "script_noteworthy"),
    ("1782", "radius"),
    ("1783", "height"),
    ("2009", "script_exploder"),
    ("2328", "script_linkto"),
    ("2369", "destructible_type"),
    ("2814", "ltOrigin"),
    ("7864", "script_prefab_exploder"),
    ("11039", "animation"),
    ("11848", "script_gameobjectname"),
    ("11996", "script_label"),
    ("12906", "script_type"),
];

pub fn decode_entity_keys(text: &str) -> String {
    decode_numbered_entity_keys(text, IW5_KEYS)
}
