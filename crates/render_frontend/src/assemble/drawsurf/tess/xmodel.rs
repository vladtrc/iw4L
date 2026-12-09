use render_gpu::contracts::skinning::{
    PackedSkinJob, PackedSkinShape, PackedSkinVertex, PackedVertexLayout, SkinVertexRange,
    skin_output_ranges,
};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use glam::prelude::*;

use super::smodel::{PackedVertexRefusal, SmodelPassMaterial};

pub use crate::presentation_anim::{
    DynEntAssetDraw, DynEntDrawPlan, DynEntOwnerDraw, FPV_PACKED_EMPTY_PLAN,
    FPV_PACKED_UNAVAILABLE, FpvDrawPlan, FpvSurfaceDraw, ItemAssetDraw, ItemDrawPlan,
    ItemOwnerDraw, MissileDrawPlan, MissileOwnerDraw, RemoteBodyDrawPlan, RemoteBodySurfaceDraw,
    ScriptModelAssetDraw, ScriptModelDrawPlan, ScriptModelOwnerDraw, XMODEL_OBJECT_ID_BODY_BASE,
    XMODEL_OBJECT_ID_DYNENT_BASE, XMODEL_OBJECT_ID_ITEM_BASE, XMODEL_OBJECT_ID_MISSILE_BASE,
    XMODEL_PACKED_EMPTY_PLAN, XMODEL_PACKED_UNAVAILABLE,
};
pub use crate::presentation_anim::{
    append_dynent_asset, append_dynent_surfaces, append_item_surfaces, append_missile_surfaces,
    append_remote_body_topology, append_script_model_asset, authored_lit_xmodel_pass_material,
    body_lit_pass_material, bound_lit_xmodel_pass_material, finish_remote_body_draw_plan,
    push_remote_body_cpu_draw, retain_script_model_assets,
};
pub use crate::presentation_fx::{
    FxModelAssetDraw, FxModelDrawPlan, XMODEL_OBJECT_ID_FX_BASE, append_fx_model_asset,
};
pub use crate::scene::XModelSurfaceDraw;
pub use render_gpu::contracts::XMODEL_OBJECT_ID_VIEWMODEL;

type SkyInput<'a> = Option<(
    &'a super::sky::SkyModelDrawPlan,
    Vec3,
    Option<&'a render_gpu::contracts::PortalView>,
)>;

#[derive(Default)]
struct PackedVertexAssembly {
    vertex_count: usize,
    rows: Vec<[u8; asset_iw4::size::GFX_PACKED_VERTEX]>,
    spans: Vec<(usize, std::ops::Range<usize>)>,
}

impl PackedVertexAssembly {
    fn clear(&mut self) {
        self.vertex_count = 0;
        self.rows.clear();
        self.spans.clear();
    }

    fn append(&mut self, destination: usize, rows: &[[u8; asset_iw4::size::GFX_PACKED_VERTEX]]) {
        if rows.is_empty() {
            return;
        }
        let start = self.rows.len();
        self.rows.extend_from_slice(rows);
        let end = self.rows.len();
        if let Some((previous, range)) = self.spans.last_mut()
            && *previous + range.len() == destination
            && range.end == start
        {
            range.end = end;
        } else {
            self.spans.push((destination, start..end));
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct XModelDrawPlan {
    pub skin_jobs: Vec<render_gpu::contracts::skinning::PackedSkinJob>,
    pub decoded_n: usize,
    pub indices: Vec<u32>,
    pub surface_ranges: Vec<(u32, u32)>,
    pub materials: Vec<SmodelPassMaterial>,
    pub draws: Vec<XModelSurfaceDraw>,
    pub fx_object_id_exhausted: u32,
    pub revision: u64,
    pub topology_revision: u64,
    pub packed_share: Option<Arc<PackedVertexLayout>>,
    published_packed: Option<PackedContentKey>,
    rigid_shape: Option<Arc<PackedSkinShape>>,
    rigid_shape_base: usize,
    dynent_skin: Option<PackedSkinJob>,
    dynent_skin_key: Option<(u64, u64, usize)>,
    pub index_share: Option<Arc<Vec<u32>>>,
    pub range_share: Option<Arc<Vec<(u32, u32)>>>,
    skin_coverage: [Vec<std::ops::Range<usize>>; 4],
    index_banks: super::ShareBanks<u32>,
    range_banks: super::ShareBanks<(u32, u32)>,
    last_input: Option<XModelMergeStamp>,
    last_topology: Option<XModelTopologyKey>,
    last_admitted: u8,
}

impl XModelDrawPlan {
    pub fn clear(&mut self) {
        self.skin_jobs.clear();
        self.decoded_n = 0;
        self.indices.clear();
        self.surface_ranges.clear();
        self.materials.clear();
        self.draws.clear();
        self.fx_object_id_exhausted = 0;
        self.packed_share = None;
        self.rigid_shape = None;
        self.index_share = None;
        self.range_share = None;
        self.last_input = None;
        self.last_topology = None;
        self.last_admitted = 0;
        self.skin_coverage.iter_mut().for_each(Vec::clear);
    }

    pub fn packed_vertex_count(&self) -> Option<usize> {
        self.packed_share.as_ref().map(|share| share.vertex_count)
    }

    pub fn index_rows(&self) -> &[u32] {
        super::published_rows(&self.index_share)
    }

    pub fn range_rows(&self) -> &[(u32, u32)] {
        super::published_rows(&self.range_share)
    }

    pub fn exact_packed_vertices(&self) -> Result<&Arc<PackedVertexLayout>, PackedVertexRefusal> {
        let table_stride =
            asset_iw4::vertex_decl::stream_extent(asset_iw4::vertex_decl::PACKED_VERTEX_TYPE, 0);
        if table_stride != Some(asset_iw4::size::GFX_PACKED_VERTEX as u16) {
            return Err(PackedVertexRefusal::StrideMismatch { table_stride });
        }
        let Some(vertices) = self.packed_share.as_ref() else {
            return Err(PackedVertexRefusal::ForeignLayout {
                source_layout: if self.decoded_n == 0 {
                    XMODEL_PACKED_EMPTY_PLAN
                } else {
                    XMODEL_PACKED_UNAVAILABLE
                },
            });
        };
        if vertices.vertex_count != self.decoded_n {
            return Err(PackedVertexRefusal::VertexCountMismatch {
                packed: vertices.vertex_count,
                decoded: self.decoded_n,
            });
        }
        Ok(vertices)
    }

    fn publish_topology_shares(
        &mut self,
        prev_index: Option<Arc<Vec<u32>>>,
        prev_range: Option<Arc<Vec<(u32, u32)>>>,
    ) {
        let indices_same = prev_index
            .as_ref()
            .is_some_and(|p| p.as_slice() == self.indices.as_slice());
        let ranges_same = prev_range
            .as_ref()
            .is_some_and(|p| p.as_slice() == self.surface_ranges.as_slice());
        self.index_banks
            .put_write(std::mem::take(&mut self.indices));
        self.range_banks
            .put_write(std::mem::take(&mut self.surface_ranges));
        if indices_same && ranges_same {
            self.index_share = prev_index;
            self.range_share = prev_range;
            return;
        }
        self.topology_revision = self.topology_revision.wrapping_add(1);
        self.index_share = Some(self.index_banks.published());
        self.range_share = Some(self.range_banks.published());
    }

    fn publish_packed(
        &mut self,
        prev: Option<Arc<PackedVertexLayout>>,
        packed_ok: bool,
        packed: PackedVertexAssembly,
        stamp: &XModelMergeStamp,
        coverage_changed: bool,
    ) {
        if packed_ok && packed.vertex_count == self.decoded_n && self.decoded_n != 0 {
            let key = PackedContentKey {
                topology: stamp.topology,
                admitted: self.last_admitted,
                rows: self.decoded_n,
                vertices: stamp.vertices,
            };
            if !coverage_changed && self.published_packed == Some(key) && prev.is_some() {
                self.packed_share = prev;
                return;
            }
            self.rigid_shape_base = packed.spans.first().map_or(0, |(base, _)| *base);
            self.rigid_shape = rigid_skin_shape(&packed, self.rigid_shape_base);
            self.revision = self.revision.wrapping_add(1);
            self.packed_share = Some(Arc::new(PackedVertexLayout {
                vertex_count: packed.vertex_count,
            }));
            self.published_packed = Some(key);
        } else {
            if prev.is_some() {
                self.revision = self.revision.wrapping_add(1);
            }
            self.packed_share = None;
            self.published_packed = None;
            self.rigid_shape = None;
        }
    }
}

fn rigid_skin_shape(packed: &PackedVertexAssembly, base: usize) -> Option<Arc<PackedSkinShape>> {
    if packed.spans.is_empty() {
        return None;
    }
    let mut vertices = vec![
        PackedSkinVertex {
            bones: [u32::MAX; 4],
            ..Default::default()
        };
        packed.vertex_count - base
    ];
    for (destination, source) in &packed.spans {
        for (offset, row) in packed.rows[source.clone()].iter().enumerate() {
            let vertex = &mut vertices[*destination + offset - base];
            for (word, bytes) in vertex.packed.iter_mut().zip(row.as_chunks::<4>().0) {
                *word = u32::from_le_bytes(*bytes);
            }
        }
    }
    Some(PackedSkinShape::new(vertices))
}

#[must_use]
fn fpv_scene_colour(fpv: &FpvDrawPlan, scene: Option<&crate::GfxScene>) -> bool {
    fpv.admits_colour() && scene.is_some_and(|s| s.scene_dobj_live(crate::SCENE_VIEWMODEL_ENTNUM))
}

#[must_use]
fn scene_ent_admitted(scene: Option<&crate::GfxScene>, entnum: Option<u32>) -> bool {
    match entnum {
        None => true,
        Some(n) => scene.is_some_and(|s| s.scene_ent_live(n) && !s.scene_ent_skips_draw(n)),
    }
}

#[must_use]
fn script_draw_admitted(scene: Option<&crate::GfxScene>, draw: &XModelSurfaceDraw) -> bool {
    scene_ent_admitted(scene, draw.scene_entnum)
}

const PRODUCER_COUNT: usize = 8;
const ADMIT_BODY: u8 = 1 << 0;
const ADMIT_FPV: u8 = 1 << 1;
const ADMIT_SCRIPT: u8 = 1 << 2;
const ADMIT_MISSILE: u8 = 1 << 3;
const ADMIT_ITEM: u8 = 1 << 4;
const ADMIT_FX: u8 = 1 << 5;
const ADMIT_DYNENT: u8 = 1 << 6;
const ADMIT_SKY: u8 = 1 << 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct XModelTopologyKey {
    generation: [u64; PRODUCER_COUNT],
    topology: [u64; PRODUCER_COUNT],
    admission: [u64; PRODUCER_COUNT],
    occupancy: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct XModelMergeStamp {
    topology: XModelTopologyKey,
    vertices: [u64; PRODUCER_COUNT],
    materials: [u64; PRODUCER_COUNT],
    draws: [u64; PRODUCER_COUNT],
    producer_revision: [u64; PRODUCER_COUNT],
    fpv_world: [u32; 16],
    fpv_lighting: u32,
    fpv_scene_light: u8,
    fpv_probe: u8,
    fpv_visible: bool,
    fpv_drawgun: Option<i32>,
    fpv_colour: bool,
    sky_eye: Option<[u32; 3]>,
}

impl XModelMergeStamp {
    fn concat_draws_changed(self, other: &Self) -> bool {
        self.draws != other.draws
            || self.materials != other.materials
            || self.fpv_world != other.fpv_world
            || self.fpv_lighting != other.fpv_lighting
            || self.fpv_scene_light != other.fpv_scene_light
            || self.fpv_probe != other.fpv_probe
            || self.fpv_visible != other.fpv_visible
            || self.fpv_drawgun != other.fpv_drawgun
            || self.fpv_colour != other.fpv_colour
            || self.sky_eye != other.sky_eye
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PackedContentKey {
    topology: XModelTopologyKey,
    admitted: u8,
    rows: usize,
    vertices: [u64; PRODUCER_COUNT],
}

#[derive(Clone, Copy)]
struct ProducerSlot<'a> {
    admit: u8,
    generation: u64,
    revisions: render_gpu::contracts::SourceRevisions,
    producer_revision: u64,
    geom: XModelGeometrySource<'a>,
}

macro_rules! producer_slot {
    ($admit:expr, $plan:expr, $decoded_n:expr) => {
        producer_slot!(
            $admit,
            $plan,
            $decoded_n,
            packed_source_rows($plan.packed_vertices())
        )
    };
    ($admit:expr, $plan:expr, $decoded_n:expr, $packed_rows:expr) => {
        ProducerSlot {
            admit: $admit,
            generation: $plan.generation,
            revisions: $plan.revisions,
            producer_revision: $plan.revision,
            geom: XModelGeometrySource {
                decoded_n: $decoded_n,
                indices: $plan.indices(),
                surface_ranges: $plan.surface_ranges(),
                materials: $plan.materials(),
                packed_rows: $packed_rows,
            },
        }
    };
}

#[derive(Clone, Copy)]
pub struct XModelProducers<'a> {
    pub fpv: &'a FpvDrawPlan,
    pub bodies: &'a RemoteBodyDrawPlan,
    pub scripts: &'a ScriptModelDrawPlan,
    pub missiles: &'a MissileDrawPlan,
    pub items: &'a ItemDrawPlan,
    pub fx_models: &'a FxModelDrawPlan,
    pub dynents: &'a DynEntDrawPlan,
}

impl<'a> XModelProducers<'a> {
    fn slots(
        self,
        sky: Option<&'a super::sky::SkyModelDrawPlan>,
    ) -> [ProducerSlot<'a>; PRODUCER_COUNT] {
        let sky_slot = ProducerSlot {
            admit: ADMIT_SKY,
            generation: sky.map_or(0, |s| s.generation),
            revisions: sky.map_or_else(render_gpu::contracts::SourceRevisions::default, |s| {
                s.revisions
            }),
            producer_revision: 0,
            geom: sky.map_or(
                XModelGeometrySource {
                    decoded_n: 0,
                    indices: &[],
                    surface_ranges: &[],
                    materials: &[],
                    packed_rows: None,
                },
                |s| XModelGeometrySource {
                    decoded_n: s.geometry.smodel_vertex_count as usize,
                    indices: s.geometry.indices(),
                    surface_ranges: s.geometry.surface_ranges(),
                    materials: &s.geometry.materials,
                    packed_rows: s.geometry.packed_share.as_ref().map(|rows| rows.as_slice()),
                },
            ),
        };
        [
            producer_slot!(ADMIT_DYNENT, self.dynents, self.dynents.vertices().len()),
            producer_slot!(ADMIT_BODY, self.bodies, self.bodies.decoded_n(), None),
            producer_slot!(ADMIT_FPV, self.fpv, self.fpv.decoded_n()),
            producer_slot!(ADMIT_SCRIPT, self.scripts, self.scripts.vertex_count()),
            producer_slot!(ADMIT_MISSILE, self.missiles, self.missiles.vertices().len()),
            producer_slot!(ADMIT_ITEM, self.items, self.items.vertices().len()),
            producer_slot!(ADMIT_FX, self.fx_models, self.fx_models.vertices().len()),
            sky_slot,
        ]
    }

    fn merge_stamp(
        self,
        slots: &[ProducerSlot<'_>; PRODUCER_COUNT],
        scene: Option<&crate::GfxScene>,
        sky: SkyInput<'_>,
    ) -> XModelMergeStamp {
        let fpv_colour = fpv_scene_colour(self.fpv, scene);
        let mut occupancy = DefaultHasher::new();
        fpv_colour.hash(&mut occupancy);
        for d in self.bodies.draws() {
            scene_ent_admitted(scene, d.scene_entnum).hash(&mut occupancy);
        }
        for d in self.scripts.draws() {
            script_draw_admitted(scene, d).hash(&mut occupancy);
        }
        for d in self.missiles.draws() {
            scene_ent_admitted(scene, d.scene_entnum).hash(&mut occupancy);
        }
        for d in self.items.draws() {
            scene_ent_admitted(scene, d.scene_entnum).hash(&mut occupancy);
        }
        (!self.fx_models.draws().is_empty()).hash(&mut occupancy);
        (!self.dynents.draws().is_empty()).hash(&mut occupancy);
        XModelMergeStamp {
            topology: XModelTopologyKey {
                generation: slots.map(|s| s.generation),
                topology: slots.map(|s| s.revisions.topology),
                admission: slots.map(|s| s.revisions.admission),
                occupancy: occupancy.finish(),
            },
            vertices: slots.map(|s| s.revisions.vertices),
            materials: slots.map(|s| s.revisions.materials),
            draws: slots.map(|s| s.revisions.draws),
            producer_revision: slots.map(|s| s.producer_revision),
            fpv_world: self.fpv.world_from_local.to_cols_array().map(f32::to_bits),
            fpv_lighting: self.fpv.lighting_handle,
            fpv_scene_light: self.fpv.scene_light_index,
            fpv_probe: self.fpv.reflection_probe_index,
            fpv_visible: self.fpv.visible,
            fpv_drawgun: self.fpv.drawgun,
            fpv_colour,
            sky_eye: sky.map(|(_, eye, _)| [eye.x.to_bits(), eye.y.to_bits(), eye.z.to_bits()]),
        }
    }

    fn collect_draws(
        self,
        scene: Option<&crate::GfxScene>,
        sky: SkyInput<'_>,
        include_dynents: bool,
    ) -> ([Vec<XModelSurfaceDraw>; PRODUCER_COUNT], u32) {
        let mut next_body_object = XMODEL_OBJECT_ID_BODY_BASE;
        let body_draws = self
            .bodies
            .draws()
            .iter()
            .filter(|d| scene_ent_admitted(scene, d.scene_entnum))
            .map(|d| {
                let object_id = next_body_object;
                next_body_object = next_body_object.saturating_add(1);
                skinned_surface_draw(
                    d.surface,
                    d.material,
                    d.world_from_local,
                    d.lighting_handle,
                    object_id,
                    d.scene_light_index,
                    d.reflection_probe_index,
                    false,
                    d.scene_entnum,
                    d.scene_entnum,
                )
            })
            .collect();
        let fpv_draws = if fpv_scene_colour(self.fpv, scene) {
            self.fpv
                .draws()
                .iter()
                .map(|d| {
                    skinned_surface_draw(
                        d.surface,
                        d.material,
                        self.fpv.world_from_local,
                        self.fpv.lighting_handle,
                        XMODEL_OBJECT_ID_VIEWMODEL,
                        self.fpv.scene_light_index,
                        self.fpv.reflection_probe_index,
                        d.is_scope,
                        Some(crate::SCENE_VIEWMODEL_ENTNUM),
                        None,
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        let (fx_draws, fx_exhausted) = dense_fx_object_ids(
            self.fx_models.draws(),
            self.dynents.draws().iter().map(|d| d.object_id).max(),
        );
        (
            [
                if include_dynents {
                    self.dynents.draws().to_vec()
                } else {
                    Vec::new()
                },
                body_draws,
                fpv_draws,
                self.scripts
                    .draws()
                    .iter()
                    .copied()
                    .filter(|d| script_draw_admitted(scene, d))
                    .collect(),
                self.missiles
                    .draws()
                    .iter()
                    .copied()
                    .filter(|d| scene_ent_admitted(scene, d.scene_entnum))
                    .collect(),
                self.items
                    .draws()
                    .iter()
                    .copied()
                    .filter(|d| scene_ent_admitted(scene, d.scene_entnum))
                    .collect(),
                fx_draws,
                sky.map(|(s, eye, view)| s.draws_at(eye, view).collect())
                    .unwrap_or_default(),
            ],
            fx_exhausted,
        )
    }

    pub fn merge_into(
        self,
        merged: &mut XModelDrawPlan,
        scene: Option<&crate::GfxScene>,
        sky: SkyInput<'a>,
    ) {
        let slots = self.slots(sky.map(|(s, _, _)| s));
        let stamp = self.merge_stamp(&slots, scene, sky);
        let mut coverage: [Vec<std::ops::Range<usize>>; 4] = Default::default();
        for (i, jobs) in [
            self.bodies.skin_jobs.as_slice(),
            self.fpv.skin_jobs.as_slice(),
            self.scripts.skin_jobs.as_slice(),
        ]
        .into_iter()
        .enumerate()
        {
            skin_output_ranges(jobs, slots[i + 1].geom.decoded_n, &mut coverage[i + 1]);
        }
        let dynent = slots[0];
        let dynent_key = (
            dynent.generation,
            dynent.revisions.vertices,
            dynent.geom.decoded_n,
        );
        if merged.dynent_skin_key != Some(dynent_key) {
            merged.dynent_skin_key = Some(dynent_key);
            merged.dynent_skin = dynent
                .geom
                .packed_rows
                .filter(|rows| !rows.is_empty() && rows.len() == dynent.geom.decoded_n)
                .map(|rows| {
                    let vertices = rows
                        .iter()
                        .map(|row| {
                            let mut vertex = PackedSkinVertex {
                                bones: [u32::MAX; 4],
                                ..Default::default()
                            };
                            for (word, bytes) in
                                vertex.packed.iter_mut().zip(row.as_chunks::<4>().0)
                            {
                                *word = u32::from_le_bytes(*bytes);
                            }
                            vertex
                        })
                        .collect();
                    PackedSkinJob {
                        shape: PackedSkinShape::new(vertices),
                        bones: Arc::from([Mat4::IDENTITY.to_cols_array_2d()]),
                        ranges: Arc::from([SkinVertexRange {
                            start: 0,
                            count: rows.len() as u32,
                            rigid: true,
                        }]),
                        destination: 0,
                        offset: [0.0; 3],
                    }
                });
        }
        if merged.dynent_skin.is_some() {
            coverage[0].push(0..dynent.geom.decoded_n);
        }
        let coverage_changed = merged.skin_coverage != coverage;
        if merged.last_input == Some(stamp) && !coverage_changed {
            publish_skin_jobs(
                merged,
                self.fpv,
                self.bodies,
                self.scripts,
                self.dynents.vertices().len(),
            );
            return;
        }
        let retain_dynents = merged.last_input.is_some_and(|p| {
            p.topology.generation[0] == stamp.topology.generation[0]
                && p.topology.topology[0] == stamp.topology.topology[0]
                && p.topology.admission[0] == stamp.topology.admission[0]
                && p.draws[0] == stamp.draws[0]
                && p.materials[0] == stamp.materials[0]
                && p.producer_revision[0] == stamp.producer_revision[0]
        }) && merged.last_admitted & ADMIT_DYNENT != 0;
        if merged.last_topology == Some(stamp.topology) {
            let prev = merged.last_input;
            if coverage_changed || prev.is_none_or(|p| p.vertices != stamp.vertices) {
                let prev_packed = merged.packed_share.take();
                let mut packed = PackedVertexAssembly::default();
                let mut packed_ok = true;
                packed.clear();
                let mut base = 0;
                for (i, s) in slots.iter().enumerate() {
                    if merged.last_admitted & s.admit != 0 {
                        append_packed_source(
                            &mut packed,
                            &mut packed_ok,
                            s.geom.packed_rows,
                            s.geom.decoded_n,
                            s.geom.indices,
                            base,
                            coverage.get(i).map_or(&[][..], Vec::as_slice),
                        );
                        base += s.geom.decoded_n;
                    }
                }
                merged.publish_packed(prev_packed, packed_ok, packed, &stamp, coverage_changed);
            }
            if prev.is_none_or(|p| p.concat_draws_changed(&stamp)) {
                merged.revision = merged.revision.wrapping_add(1);
                let mut range_base = 0u32;
                if retain_dynents {
                    merged.draws.truncate(self.dynents.draws().len());
                    merged.materials.truncate(slots[0].geom.materials.len());
                    range_base = slots[0].geom.surface_ranges.len() as u32;
                } else {
                    merged.draws.clear();
                    merged.materials.clear();
                }
                let (slot_draws, fx_exhausted) = self.collect_draws(scene, sky, !retain_dynents);
                merged.fx_object_id_exhausted = fx_exhausted;
                for (slot, draws) in slots.iter().zip(slot_draws) {
                    if draws.is_empty() {
                        continue;
                    }
                    let mat_base = merged.materials.len() as u32;
                    merged.materials.extend_from_slice(slot.geom.materials);
                    for mut d in draws {
                        d.surface = d.surface.saturating_add(range_base);
                        d.material = d.material.saturating_add(mat_base);
                        merged.draws.push(d);
                    }
                    range_base = range_base.saturating_add(slot.geom.surface_ranges.len() as u32);
                }
            }
            merged.last_input = Some(stamp);
            merged.skin_coverage = coverage;
            publish_skin_jobs(
                merged,
                self.fpv,
                self.bodies,
                self.scripts,
                self.dynents.vertices().len(),
            );
            return;
        }

        let prev_packed = merged.packed_share.take();
        let prev_index = merged.index_share.take();
        let prev_range = merged.range_share.take();
        let mut packed = PackedVertexAssembly::default();
        packed.clear();
        let indices = merged.index_banks.take_write();
        let ranges = merged.range_banks.take_write();
        let retained = retain_dynents.then(|| {
            merged.draws.truncate(self.dynents.draws().len());
            merged.materials.truncate(slots[0].geom.materials.len());
            (
                std::mem::take(&mut merged.draws),
                std::mem::take(&mut merged.materials),
            )
        });
        merged.clear();
        if let Some((draws, materials)) = retained {
            merged.draws = draws;
            merged.materials = materials;
        }
        merged.indices = indices;
        merged.surface_ranges = ranges;
        merged.indices.clear();
        merged.surface_ranges.clear();

        let mut packed_ok = true;
        let mut admitted = 0u8;
        let (slot_draws, fx_exhausted) = self.collect_draws(scene, sky, !retain_dynents);
        merged.fx_object_id_exhausted = fx_exhausted;
        for (i, (slot, draws)) in slots.iter().zip(slot_draws).enumerate() {
            if slot.geom.append(
                merged,
                &mut packed,
                &mut packed_ok,
                draws,
                coverage.get(i).map_or(&[][..], Vec::as_slice),
                i == 0 && retain_dynents,
            ) {
                admitted |= slot.admit;
            }
        }
        merged.last_admitted = admitted;
        merged.publish_packed(prev_packed, packed_ok, packed, &stamp, coverage_changed);
        merged.publish_topology_shares(prev_index, prev_range);
        merged.last_input = Some(stamp);
        merged.last_topology = Some(stamp.topology);
        merged.skin_coverage = coverage;
        publish_skin_jobs(
            merged,
            self.fpv,
            self.bodies,
            self.scripts,
            self.dynents.vertices().len(),
        );
    }
}

fn publish_skin_jobs(
    merged: &mut XModelDrawPlan,
    fpv: &FpvDrawPlan,
    bodies: &RemoteBodyDrawPlan,
    scripts: &ScriptModelDrawPlan,
    dynent_vertices: usize,
) {
    merged.skin_jobs.clear();
    if merged.last_admitted & ADMIT_DYNENT != 0
        && let Some(job) = &merged.dynent_skin
    {
        merged.skin_jobs.push(job.clone());
    }
    let mut base = if merged.last_admitted & ADMIT_DYNENT != 0 {
        dynent_vertices
    } else {
        0
    };
    for (admit, count, jobs) in [
        (ADMIT_BODY, bodies.decoded_n(), bodies.skin_jobs.as_slice()),
        (ADMIT_FPV, fpv.decoded_n(), fpv.skin_jobs.as_slice()),
        (
            ADMIT_SCRIPT,
            scripts.vertex_count(),
            scripts.skin_jobs.as_slice(),
        ),
    ] {
        if merged.last_admitted & admit == 0 {
            continue;
        }
        for job in jobs {
            let mut job = job.clone();
            job.destination = u32::try_from(base)
                .expect("xmodel vertex base fits u32")
                .checked_add(job.destination)
                .expect("xmodel skin destination fits u32");
            merged.skin_jobs.push(job);
        }
        base = base
            .checked_add(count)
            .expect("xmodel vertex base overflow");
    }
    let Some(shape) = merged.rigid_shape.clone() else {
        return;
    };
    let mut covered = Vec::new();
    skin_output_ranges(&merged.skin_jobs, merged.decoded_n, &mut covered);
    let mut ranges = Vec::new();
    let mut cursor = merged.rigid_shape_base;
    for range in covered
        .into_iter()
        .chain(std::iter::once(merged.decoded_n..merged.decoded_n))
    {
        if cursor < range.start {
            ranges.push(SkinVertexRange {
                start: (cursor - merged.rigid_shape_base) as u32,
                count: (range.start - cursor) as u32,
                rigid: true,
            });
        }
        cursor = cursor.max(range.end);
    }
    if !ranges.is_empty() {
        merged.skin_jobs.push(PackedSkinJob {
            shape,
            bones: Arc::from([glam::Mat4::IDENTITY.to_cols_array_2d()]),
            ranges: ranges.into(),
            destination: merged.rigid_shape_base as u32,
            offset: [0.0; 3],
        });
    }
}

fn dense_fx_object_ids(
    draws: &[XModelSurfaceDraw],
    max_non_fx: Option<u16>,
) -> (Vec<XModelSurfaceDraw>, u32) {
    let mut next = match max_non_fx {
        Some(max_id) => max_id
            .checked_add(1)
            .map(|id| id.max(XMODEL_OBJECT_ID_FX_BASE)),
        None => Some(XMODEL_OBJECT_ID_FX_BASE),
    };
    let (mut previous_source, mut current, mut exhausted) = (None, None, 0u32);
    let mut dense = Vec::with_capacity(draws.len());
    for draw in draws {
        if previous_source != Some(draw.object_id) {
            previous_source = Some(draw.object_id);
            current = next;
            next = next.and_then(|id| id.checked_add(1));
        }
        let Some(object_id) = current else {
            exhausted = exhausted.saturating_add(1);
            continue;
        };
        dense.push(XModelSurfaceDraw { object_id, ..*draw });
    }
    (dense, exhausted)
}

#[allow(clippy::too_many_arguments)]
fn skinned_surface_draw(
    surface: u32,
    material: u32,
    world_from_local: Mat4,
    lighting_handle: u32,
    object_id: u16,
    scene_light_index: u8,
    reflection_probe_index: u8,
    is_scope: bool,
    scene_entnum: Option<u32>,
    body_client: Option<u32>,
) -> XModelSurfaceDraw {
    XModelSurfaceDraw {
        surface,
        material,
        world_from_local,
        lighting_handle,
        pending_lighting: None,
        object_id,
        scene_light_index,
        reflection_probe_index,
        packed_lighting: None,
        is_scope,
        scene_entnum,
        body_client,
        caster_bound: None,
    }
}

fn packed_source_rows(
    payload: &asset_world::PackedVertexPayload,
) -> Option<&[[u8; asset_iw4::size::GFX_PACKED_VERTEX]]> {
    match payload {
        asset_world::PackedVertexPayload::Iw4(rows) => Some(rows),
        _ => None,
    }
}

fn append_packed_source(
    packed: &mut PackedVertexAssembly,
    packed_ok: &mut bool,
    payload: Option<&[[u8; asset_iw4::size::GFX_PACKED_VERTEX]]>,
    decoded_count: usize,
    indices: &[u32],
    base: usize,
    skin: &[std::ops::Range<usize>],
) {
    if !*packed_ok || decoded_count == 0 {
        return;
    }
    match payload {
        Some(vertices) if vertices.len() == decoded_count => {
            let mut cursor = 0;
            for range in skin
                .iter()
                .chain(std::iter::once(&(decoded_count..decoded_count)))
            {
                packed.append(base + cursor, &vertices[cursor..range.start]);
                cursor = range.end;
            }
            packed.vertex_count += decoded_count;
        }
        // A GPU-only producer has no CPU rows. Every indexed vertex
        // must be covered by a job; holes that no index references need no upload.
        None if indices.iter().all(|&index| {
            let index = index as usize;
            let slot = skin.partition_point(|range| range.end <= index);
            index < decoded_count && skin.get(slot).is_some_and(|range| range.start <= index)
        }) =>
        {
            packed.vertex_count += decoded_count;
        }
        _ => {
            *packed_ok = false;
            packed.clear();
        }
    }
}

#[derive(Clone, Copy)]
struct XModelGeometrySource<'a> {
    decoded_n: usize,
    indices: &'a [u32],
    surface_ranges: &'a [(u32, u32)],
    materials: &'a [SmodelPassMaterial],
    packed_rows: Option<&'a [[u8; asset_iw4::size::GFX_PACKED_VERTEX]]>,
}

impl XModelGeometrySource<'_> {
    fn append(
        self,
        merged: &mut XModelDrawPlan,
        packed: &mut PackedVertexAssembly,
        packed_ok: &mut bool,
        draws: Vec<XModelSurfaceDraw>,
        skin: &[std::ops::Range<usize>],
        retained: bool,
    ) -> bool {
        if draws.is_empty() && !retained {
            return false;
        }
        let vert_base = merged.decoded_n as u32;
        let index_base = merged.indices.len() as u32;
        let range_base = merged.surface_ranges.len() as u32;
        let mat_base = merged.materials.len() as u32;
        merged.decoded_n = merged.decoded_n.saturating_add(self.decoded_n);
        merged.indices.reserve(self.indices.len());
        merged
            .indices
            .extend(self.indices.iter().map(|&i| i.saturating_add(vert_base)));
        merged.surface_ranges.extend(
            self.surface_ranges
                .iter()
                .map(|&(s, c)| (s.saturating_add(index_base), c)),
        );
        if !retained {
            merged.materials.extend_from_slice(self.materials);
        }
        for mut d in draws {
            d.surface = d.surface.saturating_add(range_base);
            d.material = d.material.saturating_add(mat_base);
            merged.draws.push(d);
        }
        append_packed_source(
            packed,
            packed_ok,
            self.packed_rows,
            self.decoded_n,
            self.indices,
            vert_base as usize,
            skin,
        );
        true
    }
}

pub fn apply_resolved_xmodel_lighting(
    anim: &mut crate::presentation_anim::RenderAnimState,
    scene_state: &crate::scene::RenderSceneState,
) {
    let resolved = &scene_state.resolved_model_lighting;
    let _ = anim.script_model_draw_plan.finalize_lighting(resolved);
    anim.item_draw_plan.finalize_lighting(resolved);
    anim.missile_draw_plan.finalize_lighting(resolved);
    anim.dyn_ent_draw_plan.finalize_lighting(resolved);
    anim.fpv_draw_plan.finalize_lighting(resolved);
}

pub fn apply_resolved_fx_model_lighting(
    fx: &mut crate::presentation_fx::RenderFxState,
    scene_state: &crate::scene::RenderSceneState,
) {
    fx.model_draw_plan
        .finalize_lighting(&scene_state.resolved_model_lighting);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(count: u32) -> PackedSkinJob {
        PackedSkinJob {
            shape: PackedSkinShape::new(vec![PackedSkinVertex::default(); count as usize]),
            bones: Arc::from([Mat4::IDENTITY.to_cols_array_2d()]),
            ranges: Arc::from([SkinVertexRange {
                start: 0,
                count,
                rigid: true,
            }]),
            destination: 0,
            offset: [0.; 3],
        }
    }

    #[test]
    fn dynent_prefix_stays_fixed_and_skin_destinations_match_merged_indices() {
        let mut dynents = DynEntDrawPlan::default();
        let mut bodies = RemoteBodyDrawPlan::default();
        let mut fpv = FpvDrawPlan::default();
        let mut scripts = ScriptModelDrawPlan::default();
        let missiles = MissileDrawPlan::default();
        let items = ItemDrawPlan::default();
        let fx_models = FxModelDrawPlan::default();
        let draw = skinned_surface_draw(0, 0, Mat4::IDENTITY, 1, 0x600, 0, 0, false, None, None);
        let row = [0u8; asset_iw4::size::GFX_PACKED_VERTEX];
        dynents.rows.vertices = vec![
            render_gpu::contracts::SmodelVertex {
                position: [0.; 3],
                normal: [0.; 3],
                color: [0.; 4],
                uv0: [0.; 2]
            };
            3
        ];
        dynents.rows.packed_vertices = asset_world::PackedVertexPayload::Iw4(vec![row; 3]);
        dynents.rows.indices = vec![0, 1, 2];
        dynents.rows.surface_ranges = vec![(0, 3)];
        dynents.draws.push(draw);
        fpv.visible = true;
        fpv.lighting_handle = 1;
        fpv.decoded_n = 2;
        fpv.indices = vec![0, 1];
        fpv.surface_ranges = vec![(0, 2)];
        fpv.draws.push(crate::presentation_anim::FpvSurfaceDraw {
            surface: 0,
            material: 0,
            is_scope: false,
        });
        fpv.skin_jobs.push(job(2));
        scripts.rows.packed_vertices = asset_world::PackedVertexPayload::Iw4(vec![row; 4]);
        scripts.rows.indices = vec![0, 3];
        scripts.rows.surface_ranges = vec![(0, 2)];
        scripts.draws.push(draw);
        scripts.skin_jobs.push(job(4));
        let mut scene = crate::GfxScene::default();
        scene.clear();
        scene.scene_dobj_index[crate::SCENE_VIEWMODEL_ENTNUM as usize] = 0;
        let mut merged = XModelDrawPlan::default();
        let mut dynent_shape = None;
        for body_n in [2, 5] {
            bodies.decoded_n = body_n;
            bodies.indices = vec![0, body_n as u32 - 1];
            bodies.surface_ranges = vec![(0, 2)];
            bodies.draws = vec![crate::presentation_anim::RemoteBodySurfaceDraw {
                surface: 0,
                material: 0,
                world_from_local: Mat4::IDENTITY,
                lighting_handle: 1,
                scene_light_index: 0,
                reflection_probe_index: 0,
                scene_entnum: None,
            }];
            bodies.skin_jobs = vec![job(body_n as u32)];
            bodies
                .revisions
                .set_topology_from(&bodies.indices, &bodies.surface_ranges, body_n);
            XModelProducers {
                fpv: &fpv,
                bodies: &bodies,
                scripts: &scripts,
                missiles: &missiles,
                items: &items,
                fx_models: &fx_models,
                dynents: &dynents,
            }
            .merge_into(&mut merged, Some(&scene), None);
            assert_eq!(
                merged.index_rows(),
                &[
                    0,
                    1,
                    2,
                    3,
                    3 + body_n as u32 - 1,
                    3 + body_n as u32,
                    4 + body_n as u32,
                    5 + body_n as u32,
                    8 + body_n as u32
                ]
            );
            assert_eq!(
                merged
                    .skin_jobs
                    .iter()
                    .map(|j| j.destination)
                    .collect::<Vec<_>>(),
                vec![0, 3, 3 + body_n as u32, 5 + body_n as u32]
            );
            let shape = merged.skin_jobs[0].shape.id();
            assert_eq!(*dynent_shape.get_or_insert(shape), shape);
            assert!(
                merged
                    .exact_packed_vertices()
                    .unwrap()
                    .covers_indexed_vertices(merged.index_rows(), &merged.skin_jobs)
            );
        }
    }
}
