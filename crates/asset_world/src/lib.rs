mod region_collision;
pub use region_collision::crop_collision;
mod region;
pub use region::WorldRegion;
mod atlas_layer;
mod portal_trim;
pub use portal_trim::{GeneratedSurfaceCells, PortalClearance, PortalDoorTrim, PortalTrimBox};
pub mod capture;
pub mod caster;
mod clip_collision;
mod compass_map;
mod createart;
mod draw_policy;
mod dyn_ents;
mod glass_catalog;
mod map_declarations;
mod map_entities;
pub mod model_mesh;
pub mod native_world;
mod vision;
pub mod world_draw;
pub mod world_mesh;

pub use asset_core::*;
pub use asset_transport::ZoneMemory;
pub use atlas_layer::{
    AtlasDoorPair, AtlasDoorway, AtlasLayer, AtlasLayerError, AtlasLayerLighting, PortalDoorModel,
    PortalDoorReplacement,
};
pub use capture::{
    MaterialSortTrigger, SurfaceMaterialStampError, WorldCapture, stamp_packed_surface_materials,
    world_capture_from_casters,
};
pub use caster::SurfaceCastsSunShadow;
pub use clip_collision::*;
pub use compass_map::*;
pub use createart::*;
pub use draw_policy::*;
pub use dyn_ents::*;
pub use glass_catalog::*;
pub use map_declarations::{MapDeclarations, stack_literals as iw5_stack_literals};
pub use map_entities::*;
pub use model_mesh::*;
pub use vision::*;
pub use world_draw::*;
pub use world_mesh::*;

mod brush_pose;
pub use brush_pose::brush_model_pose;

mod path_nodes;
pub use path_nodes::{capture_path_nodes, capture_path_visibility};

mod model_transform;
pub use model_transform::ModelTransform;

mod static_draws;
pub use static_draws::{NO_MATERIAL, StaticDrawRow, static_draw_rows};

#[derive(serde::Serialize, serde::Deserialize)]
struct ClipMetadata<'a> {
    brushes: std::borrow::Cow<'a, [ClipBrush]>,
    nodes: std::borrow::Cow<'a, [ClipBspNode]>,
    leaves: std::borrow::Cow<'a, [ClipBspLeaf]>,
    leafbrushes: std::borrow::Cow<'a, [u16]>,
    tri_material_index: std::borrow::Cow<'a, [u16]>,
    materials: std::borrow::Cow<'a, [ClipMapMaterial]>,
    cmodels: std::borrow::Cow<'a, [ClipCmodel]>,
    aabb_trees: std::borrow::Cow<'a, [clipmap_iw4::ClipAabbNode]>,
    partitions: std::borrow::Cow<'a, [clipmap_iw4::ClipPartition]>,
    borders: std::borrow::Cow<'a, [clipmap_iw4::ClipBorder]>,
}

impl serde::Serialize for ClipCollision {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use asset_transport::cooked_bundle::BorrowedCookedRows as Rows;
        use std::borrow::Cow::Borrowed as B;
        let m = &self.mesh;
        let meta = ClipMetadata {
            brushes: B(&self.brushes),
            nodes: B(&self.nodes),
            leaves: B(&self.leaves),
            leafbrushes: B(&self.leafbrushes),
            tri_material_index: B(&self.tri_material_index),
            materials: B(&self.materials),
            cmodels: B(&self.cmodels),
            aabb_trees: B(&m.aabb_trees),
            partitions: B(&m.partitions),
            borders: B(&m.borders),
        };
        serde::Serialize::serialize(
            &(
                self.source_family,
                self.coverage,
                meta,
                &self.trigger_models,
                &self.static_models,
                Rows(m.verts.as_slice()),
                Rows(m.tri_indices.as_slice()),
                Rows(m.tri_edge_is_walkable.as_slice()),
                Rows(m.tri_surface_flags.as_slice()),
                Rows(m.tri_content_flags.as_slice()),
                Rows(m.aabb_roots.as_slice()),
            ),
            s,
        )
    }
}

impl<'de> serde::Deserialize<'de> for ClipCollision {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use asset_transport::cooked_bundle::CookedRows as R;
        use clipmap_iw4::SharedRows as S;
        type Row<'a> = (
            Option<asset_core::FamilyId>,
            CollisionCoverage,
            ClipMetadata<'a>,
            Vec<Vec<MapTriggerHull>>,
            Vec<ClipPlacedStaticModel>,
            R<[f32; 3]>,
            R<u16>,
            R<u8>,
            R<u32>,
            R<u32>,
            R<u16>,
        );
        let (
            source_family,
            coverage,
            meta,
            trigger_models,
            static_models,
            verts,
            tri_indices,
            walkable,
            surf_flags,
            cont_flags,
            aabb_roots,
        ) = Row::deserialize(d)?;
        Ok(Self {
            source_family,
            coverage,
            trigger_models,
            static_models,
            brushes: meta.brushes.into_owned(),
            nodes: meta.nodes.into_owned(),
            leaves: meta.leaves.into_owned(),
            leafbrushes: meta.leafbrushes.into_owned(),
            tri_material_index: meta.tri_material_index.into_owned(),
            materials: meta.materials.into_owned(),
            cmodels: meta.cmodels.into_owned(),
            mesh: std::sync::Arc::new(clipmap_iw4::ClipMeshTables {
                verts: S::from_shared(verts),
                tri_indices: S::from_shared(tri_indices),
                tri_edge_is_walkable: S::from_shared(walkable),
                tri_surface_flags: S::from_shared(surf_flags),
                tri_content_flags: S::from_shared(cont_flags),
                aabb_roots: S::from_shared(aabb_roots),
                aabb_trees: meta.aabb_trees.into_owned(),
                partitions: meta.partitions.into_owned(),
                borders: meta.borders.into_owned(),
            }),
        })
    }
}
