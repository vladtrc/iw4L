use serde_json::json;
use std::{collections::HashSet, fs, path::PathBuf};
fn main() {
    bootstrap::initialize_runtime();
    let mut args = std::env::args().skip(1);
    let games = asset_transport::GamesRoot(PathBuf::from(args.next().unwrap()));
    let zone = args.next().unwrap();
    let dir = PathBuf::from(args.next().unwrap());
    fs::create_dir_all(&dir).unwrap();
    let found = asset_transport::find_zone_file(&games, &zone).unwrap();
    let common = asset_transport::find_runtime_common_mp(&games, &found.path).map(|z| z.path);
    let inventory = net::content_inventory(
        assets::NamespaceTrees::discover(&games)
            .present()
            .map(|(ns, _)| ns.as_str()),
    );
    let families =
        frame::AssetFamilies::from_inventory(&inventory, &frame::UiMenuDvars::default()).unwrap();
    let assets::MatchLoadOutcome::Ready(p) =
        bevy::tasks::futures_lite::future::block_on(assets::load_prepared_match(
            Ok(found.path),
            common,
            asset_transport::LoadProgress::default(),
            families,
        ))
    else {
        panic!("map materials unavailable")
    };
    if let Some(draw) = &p.world.draw {
        let lights=draw.primary_lights.iter().map(|l|json!({"sun":l.is_sun,"type":l.light_type,"color":l.color,"direction":l.direction,"origin":l.origin,"radius":l.radius,"cos_outer":l.cos_outer,"cos_inner":l.cos_inner,"name":l.def_name})).collect::<Vec<_>>();
        fs::write(
            dir.join("lights.json"),
            serde_json::to_vec(&lights).unwrap(),
        )
        .unwrap();
    }
    let mut entries = Vec::new();
    for i in 0..p.fpv_meshes.len() {
        if let Some(e) = p.fpv_meshes.get_at(i) {
            entries.push((e.skel.as_ref(), &e.material_keys));
        }
    }
    for name in p.bodies.names() {
        if let Some(e) = p.bodies.get(name) {
            entries.push((&e.skel, &e.material_keys));
        }
    }
    for i in 0..p.world_weapons.names().count() {
        if let Some(e) = p.world_weapons.get_at(i) {
            entries.push((e.skel.as_ref(), &e.material_keys));
        }
    }
    let mut rows = Vec::new();
    let mut saved = HashSet::new();
    let catalog = &p.materials.population;
    for (model, keys) in entries {
        let wanted = [
            "ballista", "pp90", "arm", "hand", "scope", "knife", "an94", "fnp", "fbi", "pmc",
            "gign", "gsg", "delta", "spetsnaz", "sas", "p99", "mp_body",
        ]
        .iter()
        .any(|k| model.name.contains(k));
        for (s, &(start, count)) in model.surface_index_ranges.iter().enumerate() {
            if count < 3 {
                continue;
            }
            let Some(Some(key)) = keys.get(s) else {
                continue;
            };
            let Some(idx) = model.indices.get(start as usize..start as usize + 3) else {
                continue;
            };
            let mut signature = idx
                .iter()
                .map(|i| model.positions[*i as usize].map(f32::to_bits))
                .collect::<Vec<_>>();
            signature.sort();
            let tag = format!("{}-{}", key.namespace.as_str(), key.name.replace('/', "_"));
            rows.push(json!([model.name, s, count, signature, tag]));
            if !wanted || dir.join(&tag).exists() || !saved.insert(tag.clone()) {
                continue;
            }
            let Some(mat) = catalog
                .materials
                .iter()
                .find(|m| m.namespace == key.namespace && m.name.as_str() == key.name)
            else {
                continue;
            };
            let Some(im) = mat
                .textures
                .iter()
                .filter(|t| t.semantic == asset_material::TS_COLOR_MAP)
                .filter_map(|t| t.image)
                .filter_map(|i| catalog.images.get(i))
                .find_map(|i| i.decoded.as_ref())
            else {
                continue;
            };
            if let Ok((w, h, rgba)) = asset_material::decoded_image_top_level_rgba8(im) {
                let mut bytes = Vec::with_capacity(rgba.len() + 8);
                bytes.extend(w.to_le_bytes());
                bytes.extend(h.to_le_bytes());
                bytes.extend(rgba);
                fs::write(dir.join(tag), bytes).unwrap();
            }
        }
    }
    fs::write(
        dir.join("surfaces.json"),
        serde_json::to_vec(&rows).unwrap(),
    )
    .unwrap();
    println!("{} surface bindings", rows.len());
}
