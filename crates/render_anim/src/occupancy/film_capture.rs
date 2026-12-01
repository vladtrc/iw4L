use bevy::prelude::*;
use net::{LocalPresentClient, PresentedSnapshot};
use render_frame::skinning::PackedSkinJob;
use render_scene::{FlyCamera, FpvLens, SmodelPassMaterial};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};
#[derive(Default)]
pub struct State {
    tick: Option<u32>,
    seen: HashSet<String>,
}
fn texture(
    dir: &Path,
    images: &Assets<Image>,
    m: &SmodelPassMaterial,
    seen: &mut HashSet<String>,
) -> Option<String> {
    let handle = m.color.as_ref()?;
    let tag =
        format!("texture-{:?}", handle.id()).replace(|c: char| !c.is_ascii_alphanumeric(), "_");
    if !seen.contains(&tag) {
        let image = images.get(handle)?;
        let (w, h, pix) = asset_material::decoded_image_top_level_rgba8(image).ok()?;
        let mut f = w.to_le_bytes().to_vec();
        f.extend(h.to_le_bytes());
        f.extend(pix);
        fs::write(dir.join(&tag), f).unwrap();
        seen.insert(tag.clone());
    }
    Some(tag)
}
fn packet(
    dir: &Path,
    jobs: &[PackedSkinJob],
    indices: &[u32],
    ranges: &[(u32, u32)],
    mats: &[SmodelPassMaterial],
    tess: &render_scene::TessMaterials,
    images: &Assets<Image>,
    draws: Vec<Value>,
    kind: &str,
    rev: u64,
    seen: &mut HashSet<String>,
) -> Value {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    for job in jobs {
        job.shape.id().hash(&mut hash);
    }
    let id = if jobs.is_empty() {
        format!("{kind}-{rev}-")
    } else {
        format!("{kind}-{rev}-{:016x}", hash.finish())
    };
    if !seen.contains(&id) {
        let bindings = mats
            .iter()
            .map(|m| {
                let mat = tess
                    .catalog()
                    .material_for_sorted_ordinal(m.material_sorted_index?)?;
                Some(format!(
                    "{}-{}",
                    mat.namespace.as_str(),
                    mat.name.replace('/', "_")
                ))
            })
            .collect::<Vec<_>>();
        let desc = json!({"materials":bindings,"indices":indices,"ranges":ranges,"textures":mats.iter().map(|m|texture(dir,images,m,seen)).collect::<Vec<_>>()});
        fs::write(
            dir.join(format!("{id}.json")),
            serde_json::to_vec(&desc).unwrap(),
        )
        .unwrap();
        seen.insert(id.clone());
    }
    let shapes=jobs.iter().map(|j|{
        let key=format!("shape-{}",j.shape.id());
        if seen.insert(key.clone()){fs::write(dir.join(&key),bytemuck::cast_slice(j.shape.vertices())).unwrap();}
        json!({"shape":key,"dest":j.destination,"offset":j.offset,"bones":&*j.bones,"ranges":j.ranges.iter().map(|r|(r.start,r.count,r.rigid)).collect::<Vec<_>>()})
    }).collect::<Vec<_>>();
    json!({"geometry":id,"jobs":shapes,"draws":draws})
}
pub fn capture(
    presented: Option<Res<PresentedSnapshot>>,
    local: Option<Res<LocalPresentClient>>,
    fpv: Option<Res<crate::FpvDrawPlan>>,
    bodies: Option<Res<crate::RemoteBodyDrawPlan>>,
    items: Option<Res<crate::ItemDrawPlan>>,
    scripted: Option<Res<crate::ScriptModelDrawPlan>>,
    tess: Option<Res<render_scene::TessMaterials>>,
    images: Res<Assets<Image>>,
    view: Option<Res<render_scene::PreparedSceneView>>,
    cameras: Query<(&Transform, Option<&Projection>), With<FlyCamera>>,
    lenses: Query<&Projection, With<FpvLens>>,
    output: Query<&crate::FilmOutputFrame, Added<crate::FilmOutputFrame>>,
    mut state: Local<State>,
) {
    let Some(dir) = std::env::var_os("IW4L_FILM_CAPTURE").map(PathBuf::from) else {
        return;
    };
    let (Some(p), Some(local), Some(fpv), Ok((cam, proj))) =
        (presented, local, fpv, cameras.single())
    else {
        return;
    };
    let Some(tess) = tess else { return };
    let Some(tick) = p.tick().map(|t| t.0) else {
        return;
    };
    let Some(ps) = p.player(local.0) else { return };
    let film = output.iter().next();
    if dir.join(".pause").exists()
        || (film.is_none() && state.tick == Some(tick) && !dir.join(".sample").is_file())
    {
        return;
    }
    if dir.join(".sample").is_file() {
        let _ = fs::remove_file(dir.join(".sample"));
    }
    state.tick = Some(tick);
    fs::create_dir_all(&dir).unwrap();
    let fov = |p: Option<&Projection>| match p {
        Some(Projection::Perspective(a)) => Some(a.fov),
        _ => None,
    };
    let mut doc = json!({"tick":tick,"cmdtime":ps.command_time,"weapon":ps.weapon,"weapAnim":ps.weap_anim,"weaponstate":ps.weaponstate_primary,"origin":ps.origin,"angles":ps.viewangles,"camera":view.as_ref().filter(|v|v.ready).map(|v|v.view_from_world.inverse()).unwrap_or_else(||cam.to_matrix()).to_cols_array_2d(),"world":view.as_ref().map(|v|v.physical_world),"projection":view.as_ref().filter(|v|v.ready).map(|v|v.fov).or_else(||fov(proj)),"fpv_projection":fov(lenses.iter().next()),"fpv_visible":fpv.visible,"fpv_placement":fpv.world_from_local.to_cols_array_2d()});
    if fpv.visible {
        doc["fpv"] = packet(
            &dir,
            &fpv.skin_jobs,
            fpv.indices(),
            fpv.surface_ranges(),
            fpv.materials(),
            &tess,
            &images,
            fpv.draws()
                .iter()
                .map(|d| json!([d.surface, d.material]))
                .collect(),
            "fpv",
            fpv.rig_generation,
            &mut state.seen,
        );
    }
    if let Some(b) = bodies
        && !b.draws().is_empty()
    {
        doc["bodies"] = packet(
            &dir,
            &b.skin_jobs,
            b.indices(),
            b.surface_ranges(),
            b.materials(),
            &tess,
            &images,
            b.draws()
                .iter()
                .map(|d| {
                    json!([
                        d.surface,
                        d.material,
                        d.world_from_local.to_cols_array_2d(),
                        d.scene_entnum
                    ])
                })
                .collect(),
            "body",
            b.revisions.topology,
            &mut state.seen,
        );
    }
    if let Some(plan) = scripted
        && !plan.draws().is_empty()
    {
        let draws = plan
            .draws()
            .iter()
            .map(|d| {
                json!([
                    d.surface,
                    d.material,
                    d.world_from_local.to_cols_array_2d(),
                    d.object_id
                ])
            })
            .collect();
        doc["scripted"] = packet(
            &dir,
            &plan.skin_jobs,
            plan.indices(),
            plan.surface_ranges(),
            plan.materials(),
            &tess,
            &images,
            draws,
            "scripted",
            plan.revisions.topology,
            &mut state.seen,
        );
    }
    if let Some(it) = items
        && !it.draws().is_empty()
    {
        let id = format!("item-{}", it.revisions.topology);
        if !dir.join(format!("{id}.verts")).exists() {
            fs::write(
                dir.join(format!("{id}.verts")),
                bytemuck::cast_slice(it.vertices()),
            )
            .unwrap();
        }
        doc["items"] = packet(
            &dir,
            &[],
            it.indices(),
            it.surface_ranges(),
            it.materials(),
            &tess,
            &images,
            it.draws()
                .iter()
                .map(|d| {
                    json!([
                        d.surface,
                        d.material,
                        d.world_from_local.to_cols_array_2d(),
                        d.object_id
                    ])
                })
                .collect(),
            "item",
            it.revisions.topology,
            &mut state.seen,
        );
    }
    let name = match film {
        Some(frame) => {
            doc["film_frame"] = json!(frame.number);
            doc["fps"] = json!(frame.fps);
            format!("sample-{:07}.json", frame.number)
        }
        None => format!("frame-{tick:07}.json"),
    };
    fs::write(dir.join(name), serde_json::to_vec(&doc).unwrap()).unwrap();
}
