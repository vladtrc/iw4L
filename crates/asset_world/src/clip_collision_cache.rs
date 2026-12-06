//! Cooked native collision tables. The bulk numeric rows are mmap-backed;
//! the small nested metadata is decoded from a versioned binary section.
use crate::{
    ClipBrush, ClipBspLeaf, ClipBspNode, ClipCmodel, ClipCollision, ClipCollisionError,
    ClipMapMaterial, COLLISION_ADAPTER_VERSION, build_clip_collision,
};
use asset_transport::cooked_bundle::{CookedBundle, CookedRows};
use clipmap_iw4::{ClipAabbNode, ClipBorder, ClipMeshTables, ClipPartition, SharedRows};
use fastfile_iw4::{ClipMapGeometry, ZoneStream};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, path::Path, sync::Arc};

const VERSION: u32 = 1;
const KIND: &str = "clip_geometry";

#[derive(Serialize, Deserialize)]
struct ClipMetadata<'a> {
    brushes: Cow<'a, [ClipBrush]>,
    nodes: Cow<'a, [ClipBspNode]>,
    leaves: Cow<'a, [ClipBspLeaf]>,
    leafbrushes: Cow<'a, [u16]>,
    tri_material_index: Cow<'a, [u16]>,
    materials: Cow<'a, [ClipMapMaterial]>,
    cmodels: Cow<'a, [ClipCmodel]>,
    aabb_trees: Cow<'a, [ClipAabbNode]>,
    partitions: Cow<'a, [ClipPartition]>,
    borders: Cow<'a, [ClipBorder]>,
}

fn cache_key(source: &Path) -> Option<String> {
    let meta = std::fs::metadata(source).ok()?;
    let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(asset_transport::cooked_vault::cooked_cas_key(KIND, &[
        source.to_string_lossy().as_bytes(), &meta.len().to_le_bytes(),
        &modified.as_nanos().to_le_bytes(), &COLLISION_ADAPTER_VERSION.to_le_bytes(),
    ]))
}

fn open(key: &str) -> Option<ClipCollision> {
    let bundle = Arc::new(CookedBundle::open_cached(KIND, key, VERSION)?);
    let metadata = bundle.section(1)?;
    use bincode::Options;
    let meta: ClipMetadata<'_> = bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(metadata.len() as u64)
        .reject_trailing_bytes()
        .deserialize(metadata).ok()?;
    fn rows<T: bytemuck::Pod + Send + Sync>(
        bundle: &Arc<CookedBundle>, id: u64,
    ) -> Option<SharedRows<T>> {
        Some(SharedRows::from_shared(CookedRows::<T>::from_section(bundle.clone(), id)?))
    }
    let mut clip = ClipCollision {
        brushes: meta.brushes.into_owned(),
        nodes: meta.nodes.into_owned(),
        leaves: meta.leaves.into_owned(),
        leafbrushes: meta.leafbrushes.into_owned(),
        tri_material_index: meta.tri_material_index.into_owned(),
        materials: meta.materials.into_owned(),
        cmodels: meta.cmodels.into_owned(),
        mesh: Arc::new(ClipMeshTables {
            verts: rows(&bundle, 2)?,
            tri_indices: rows(&bundle, 3)?,
            tri_edge_is_walkable: rows(&bundle, 4)?,
            tri_surface_flags: rows(&bundle, 5)?,
            tri_content_flags: rows(&bundle, 6)?,
            aabb_roots: rows(&bundle, 7)?,
            aabb_trees: meta.aabb_trees.into_owned(),
            partitions: meta.partitions.into_owned(),
            borders: meta.borders.into_owned(),
        }),
        ..Default::default()
    };
    clip.validate(asset_core::FamilyId::IW4).ok()?;
    Some(clip)
}

fn persist(key: &str, clip: &ClipCollision) -> Option<()> {
    let mesh = &clip.mesh;
    let meta = ClipMetadata {
        brushes: Cow::Borrowed(&clip.brushes),
        nodes: Cow::Borrowed(&clip.nodes),
        leaves: Cow::Borrowed(&clip.leaves),
        leafbrushes: Cow::Borrowed(&clip.leafbrushes),
        tri_material_index: Cow::Borrowed(&clip.tri_material_index),
        materials: Cow::Borrowed(&clip.materials),
        cmodels: Cow::Borrowed(&clip.cmodels),
        aabb_trees: Cow::Borrowed(&mesh.aabb_trees),
        partitions: Cow::Borrowed(&mesh.partitions),
        borders: Cow::Borrowed(&mesh.borders),
    };
    let meta = bincode::serialize(&meta).ok()?;
    CookedBundle::write_cached(KIND, key, VERSION, [
        (1, meta.as_slice()),
        (2, bytemuck::cast_slice(mesh.verts.as_slice())),
        (3, bytemuck::cast_slice(mesh.tri_indices.as_slice())),
        (4, mesh.tri_edge_is_walkable.as_slice()),
        (5, bytemuck::cast_slice(mesh.tri_surface_flags.as_slice())),
        (6, bytemuck::cast_slice(mesh.tri_content_flags.as_slice())),
        (7, bytemuck::cast_slice(mesh.aabb_roots.as_slice())),
    ]).ok()
}

/// Raw-zone fallback is restricted to a missing/stale cooked entry.
/// Static model links and trigger ownership are attached by the caller after
/// opening this base mesh, just as on the native extraction path.
pub fn build_clip_collision_cached(
    stream: &ZoneStream<'_>, geometry: ClipMapGeometry, source: &Path,
) -> Result<ClipCollision, ClipCollisionError> {
    let key = cache_key(source);
    if let Some(clip) = key.as_deref().and_then(open) {
        return Ok(clip);
    }
    let clip = build_clip_collision(stream, geometry)?;
    if let Some(key) = key {
        let _ = persist(&key, &clip);
    }
    Ok(clip)
}


impl serde::Serialize for ClipCollision {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use asset_transport::cooked_bundle::BorrowedCookedRows as Rows;
        let mesh = &self.mesh;
        let meta = ClipMetadata {
            brushes: Cow::Borrowed(&self.brushes),
            nodes: Cow::Borrowed(&self.nodes),
            leaves: Cow::Borrowed(&self.leaves),
            leafbrushes: Cow::Borrowed(&self.leafbrushes),
            tri_material_index: Cow::Borrowed(&self.tri_material_index),
            materials: Cow::Borrowed(&self.materials),
            cmodels: Cow::Borrowed(&self.cmodels),
            aabb_trees: Cow::Borrowed(&mesh.aabb_trees),
            partitions: Cow::Borrowed(&mesh.partitions),
            borders: Cow::Borrowed(&mesh.borders),
        };
        serde::Serialize::serialize(&(
            self.source_family, self.coverage, meta, &self.trigger_models, &self.static_models,
            Rows(mesh.verts.as_slice()), Rows(mesh.tri_indices.as_slice()),
            Rows(mesh.tri_edge_is_walkable.as_slice()), Rows(mesh.tri_surface_flags.as_slice()),
            Rows(mesh.tri_content_flags.as_slice()), Rows(mesh.aabb_roots.as_slice()),
        ), s)
    }
}
impl<'de> serde::Deserialize<'de> for ClipCollision {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        type Row<'a> = (
            Option<asset_core::FamilyId>, crate::CollisionCoverage, ClipMetadata<'a>,
            Vec<Vec<crate::MapTriggerHull>>, Vec<crate::ClipPlacedStaticModel>,
            CookedRows<[f32; 3]>, CookedRows<u16>, CookedRows<u8>,
            CookedRows<u32>, CookedRows<u32>, CookedRows<u16>,
        );
        let (source_family, coverage, meta, trigger_models, static_models, verts, tri_indices,
            tri_edge_is_walkable, tri_surface_flags, tri_content_flags, aabb_roots) = Row::deserialize(d)?;
        Ok(Self {
            source_family, coverage, trigger_models, static_models,
            brushes: meta.brushes.into_owned(),
            nodes: meta.nodes.into_owned(),
            leaves: meta.leaves.into_owned(),
            leafbrushes: meta.leafbrushes.into_owned(),
            tri_material_index: meta.tri_material_index.into_owned(),
            materials: meta.materials.into_owned(),
            cmodels: meta.cmodels.into_owned(),
            mesh: Arc::new(ClipMeshTables {
                verts: SharedRows::from_shared(verts),
                tri_indices: SharedRows::from_shared(tri_indices),
                tri_edge_is_walkable: SharedRows::from_shared(tri_edge_is_walkable),
                tri_surface_flags: SharedRows::from_shared(tri_surface_flags),
                tri_content_flags: SharedRows::from_shared(tri_content_flags),
                aabb_roots: SharedRows::from_shared(aabb_roots),
                aabb_trees: meta.aabb_trees.into_owned(),
                partitions: meta.partitions.into_owned(),
                borders: meta.borders.into_owned(),
            }),
        })
    }
}
