use crate::scene::camera_state::Projection;
use crate::scene::{ActiveSceneCamera, SmodelPassMaterial};
use net::{LocalPresentClient, PresentedSnapshot};
use render_gpu::contracts::skinning::PackedSkinJob;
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
fn texture(dir: &Path, m: &SmodelPassMaterial, seen: &mut HashSet<String>) -> Option<String> {
    let handle = m.color.as_ref()?;
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    handle.hash(&mut hash);
    let tag = format!("texture-{:016x}", hash.finish());
    if !seen.contains(&tag) {
        let (w, h, pix) = asset_material::decode_texture_top_level_rgba8(
            &handle.descriptor(),
            handle.retained_texels.as_deref(),
        )
        .ok()?;
        let mut f = w.to_le_bytes().to_vec();
        f.extend(h.to_le_bytes());
        f.extend(pix);
        fs::write(dir.join(&tag), f).unwrap();
        seen.insert(tag.clone());
    }
    Some(tag)
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CaptureVertex {
    position: [f32; 3],
    normal: [f32; 3],
    color: [f32; 4],
    uv0: [f32; 2],
}

impl CaptureVertex {
    fn decode(row: &[u8; asset_iw4::size::GFX_PACKED_VERTEX]) -> Self {
        use asset_model::{
            normalize_or_up, unpack_color, unpack_packed_tex_coords, unpack_unit_vec,
        };
        let word = |offset| u32::from_le_bytes(row[offset..offset + 4].try_into().unwrap());
        Self {
            position: [0, 4, 8].map(|offset| f32::from_bits(word(offset))),
            normal: normalize_or_up(unpack_unit_vec(word(24))),
            color: unpack_color(word(16)),
            uv0: unpack_packed_tex_coords(word(20)),
        }
    }
}

struct PacketWriter<'a> {
    dir: &'a Path,
    tess: &'a crate::scene::TessMaterials,
    seen: &'a mut HashSet<String>,
}

impl PacketWriter<'_> {
    fn packet(
        &mut self,
        jobs: &[PackedSkinJob],
        indices: &[u32],
        ranges: &[(u32, u32)],
        mats: &[SmodelPassMaterial],
        draws: Vec<Value>,
        prefix: &str,
    ) -> Value {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        for job in jobs {
            job.shape.id().hash(&mut hash);
        }
        let id = if jobs.is_empty() {
            format!("{prefix}-")
        } else {
            format!("{prefix}-{:016x}", hash.finish())
        };
        if !self.seen.contains(&id) {
            let bindings = mats
                .iter()
                .map(|m| {
                    let mat = self
                        .tess
                        .catalog()
                        .material_for_sorted_ordinal(m.material_sorted_index?)?;
                    Some(format!(
                        "{}-{}",
                        mat.namespace.as_str(),
                        mat.name.replace('/', "_")
                    ))
                })
                .collect::<Vec<_>>();
            let textures: Vec<_> = mats
                .iter()
                .map(|material| texture(self.dir, material, self.seen))
                .collect();
            let desc = json!({
                "materials": bindings,
                "indices": indices,
                "ranges": ranges,
                "textures": textures,
            });
            fs::write(
                self.dir.join(format!("{id}.json")),
                serde_json::to_vec(&desc).unwrap(),
            )
            .unwrap();
            self.seen.insert(id.clone());
        }
        let shapes: Vec<_> = jobs
            .iter()
            .map(|job| {
                let key = format!("shape-{}", job.shape.id());
                if self.seen.insert(key.clone()) {
                    fs::write(
                        self.dir.join(&key),
                        bytemuck::cast_slice(job.shape.vertices()),
                    )
                    .unwrap();
                }
                let ranges: Vec<_> = job
                    .ranges
                    .iter()
                    .map(|r| (r.start, r.count, r.rigid))
                    .collect();
                json!({
                    "shape": key,
                    "dest": job.destination,
                    "offset": job.offset,
                    "bones": &*job.bones,
                    "ranges": ranges,
                })
            })
            .collect();
        json!({"geometry":id,"jobs":shapes,"draws":draws})
    }

    fn rigid_packet(
        &mut self,
        kind: &str,
        geometry: u64,
        rows: &crate::presentation_anim::PackedModelRows,
        draws: &[crate::scene::XModelSurfaceDraw],
    ) -> Value {
        let prefix = format!("{kind}-{geometry}");
        let vertices = self.dir.join(format!("{prefix}.verts"));
        if !vertices.exists()
            && let asset_world::PackedVertexPayload::Iw4(packed) = rows.packed_vertices()
        {
            let decoded: Vec<_> = packed.iter().map(CaptureVertex::decode).collect();
            fs::write(vertices, bytemuck::cast_slice(&decoded)).unwrap();
        }
        let draws = draws
            .iter()
            .map(|draw| {
                let object_id = u32::from(draw.object_id);
                let owner = if kind == "missile" {
                    draw.scene_entnum.unwrap_or(object_id)
                } else {
                    object_id
                };
                json!([
                    draw.surface,
                    draw.material,
                    draw.world_from_local.to_cols_array_2d(),
                    owner
                ])
            })
            .collect();
        self.packet(
            &[],
            rows.indices(),
            rows.surface_ranges(),
            rows.materials(),
            draws,
            &prefix,
        )
    }
}

pub(super) struct CaptureScene<'w> {
    presented: &'w PresentedSnapshot,
    local: &'w LocalPresentClient,
    fpv: &'w crate::presentation_anim::FpvDrawPlan,
    bodies: &'w crate::presentation_anim::RemoteBodyDrawPlan,
    items: &'w crate::presentation_anim::ItemDrawPlan,
    scripted: &'w crate::presentation_anim::ScriptModelDrawPlan,
    missiles: &'w crate::presentation_anim::MissileDrawPlan,
    tess: &'w crate::scene::TessMaterials,
    view: &'w crate::scene::PreparedSceneView,
}

pub(super) fn capture(
    scene: &crate::scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
) {
    let Some(dir) = std::env::var_os("IW4L_FILM_CAPTURE").map(PathBuf::from) else {
        return;
    };
    let capture_scene = CaptureScene {
        presented: &net.presented,
        local: &net.local_present_client,
        fpv: &anim.fpv_draw_plan,
        bodies: &anim.remote_body_draw_plan,
        items: &anim.item_draw_plan,
        scripted: &anim.script_model_draw_plan,
        missiles: &anim.missile_draw_plan,
        tess: &scene.tess_materials,
        view: &scene.prepared_scene_view,
    };
    let Some(scene_cam) = ActiveSceneCamera::get(&scene.active_camera) else {
        return;
    };
    let p = capture_scene.presented;
    let local = capture_scene.local;
    let fpv = capture_scene.fpv;
    let bodies = Some(capture_scene.bodies);
    let items = Some(capture_scene.items);
    let scripted = Some(capture_scene.scripted);
    let missiles = Some(capture_scene.missiles);
    let tess = capture_scene.tess;
    let view = Some(capture_scene.view);
    let cam = &scene_cam.host_pose;
    let proj = Some(&scene_cam.projection);
    let Some(tick) = p.tick().map(|t| t.0) else {
        return;
    };
    let Some(ps) = p.player(local.0) else { return };
    let film = anim.pending_film_output.0.take();
    let state = &mut anim.film_capture_state;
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
        Some(Projection(crate::scene::camera_state::ProjectionState::Perspective(a))) => {
            Some(a.fov)
        }
        _ => None,
    };
    let mut doc = json!({"tick":tick,"cmdtime":ps.command_time,"weapon":ps.weapon,"weapAnim":ps.weap_anim,"weaponstate":ps.weaponstate_primary,"origin":ps.origin,"angles":ps.viewangles,"camera":view.as_ref().filter(|v|v.ready).map(|v|v.view_from_world.inverse()).unwrap_or_else(||cam.to_matrix()).to_cols_array_2d(),"world":view.as_ref().map(|v|v.physical_world),"projection":view.as_ref().filter(|v|v.ready).map(|v|v.fov).or_else(||fov(proj)),"fpv_projection":fov(Some(&scene_cam.projection)),"fpv_visible":fpv.visible,"fpv_placement":fpv.world_from_local.to_cols_array_2d()});
    let mut writer = PacketWriter {
        dir: &dir,
        tess,
        seen: &mut state.seen,
    };
    if fpv.visible {
        doc["fpv"] = writer.packet(
            &fpv.skin_jobs,
            fpv.indices(),
            fpv.surface_ranges(),
            fpv.materials(),
            fpv.draws()
                .iter()
                .map(|d| json!([d.surface, d.material]))
                .collect(),
            &format!("fpv-{}", fpv.rig_generation),
        );
    }
    if let Some(b) = bodies
        && !b.draws().is_empty()
    {
        doc["bodies"] = writer.packet(
            &b.skin_jobs,
            b.indices(),
            b.surface_ranges(),
            b.materials(),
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
            &format!("body-{}", b.revisions.topology),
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
        doc["scripted"] = writer.packet(
            &plan.skin_jobs,
            plan.indices(),
            plan.surface_ranges(),
            plan.materials(),
            draws,
            &format!("scripted-{}", plan.revisions.topology),
        );
    }
    if let Some(it) = items
        && !it.draws().is_empty()
    {
        doc["items"] = writer.rigid_packet("item", it.revisions.topology, &it.rows, it.draws());
    }
    if let Some(plan) = missiles
        && !plan.draws().is_empty()
    {
        use std::hash::{DefaultHasher, Hash, Hasher};
        // Different projectile models can share the same index layout.
        let mut hash = DefaultHasher::new();
        plan.revisions.topology.hash(&mut hash);
        for owner in &plan.owners {
            owner.model.hash(&mut hash);
        }
        for mat in plan.materials() {
            mat.material_sorted_index.hash(&mut hash);
            mat.color.hash(&mut hash);
        }
        doc["missiles"] = writer.rigid_packet("missile", hash.finish(), &plan.rows, plan.draws());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_vertex_preserves_legacy_layout() {
        let words = [
            1.0f32.to_bits(),
            (-2.0f32).to_bits(),
            3.0f32.to_bits(),
            0,
            0xff_80_40_20,
            0x3c00_3800,
            u32::from_le_bytes([127, 127, 254, 0]),
            0,
        ];
        let mut row = [0; asset_iw4::size::GFX_PACKED_VERTEX];
        for (dst, word) in row.chunks_exact_mut(4).zip(words) {
            dst.copy_from_slice(&word.to_le_bytes());
        }
        let decoded = CaptureVertex::decode(&row);
        assert_eq!(std::mem::size_of::<CaptureVertex>(), 48);
        assert_eq!(decoded.position, [1.0, -2.0, 3.0]);
        assert_eq!(decoded.normal, [0.0, 0.0, 1.0]);
        assert_eq!(
            decoded.color,
            [128.0 / 255.0, 64.0 / 255.0, 32.0 / 255.0, 1.0]
        );
        assert_eq!(decoded.uv0, [1.0, 0.5]);
    }
}
