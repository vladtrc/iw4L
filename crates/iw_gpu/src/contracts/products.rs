use crate::contracts::{RetainedDrawItem, ShadowGeometryStreams};
use asset_material::runtime::{MaterialDrawKey, MaterialGenerationId, MaterialRefusal, TechType};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SourceRevisions {
    pub topology: u64,

    pub vertices: u64,

    pub materials: u64,

    pub draws: u64,

    pub admission: u64,
}

impl SourceRevisions {
    pub fn set_topology_from(&mut self, indices: &[u32], ranges: &[(u32, u32)], decoded_n: usize) {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        decoded_n.hash(&mut hasher);
        indices.hash(&mut hasher);
        ranges.hash(&mut hasher);
        self.topology = hasher.finish();
    }

    pub fn bump_vertices(&mut self) {
        self.vertices = self.vertices.wrapping_add(1);
    }

    pub fn bump_materials(&mut self) {
        self.materials = self.materials.wrapping_add(1);
    }

    pub fn bump_surfaces(&mut self) {
        self.bump_vertices();
        self.bump_materials();
    }

    pub fn bump_draws(&mut self) {
        self.draws = self.draws.wrapping_add(1);
    }

    pub fn bump_admission(&mut self) {
        self.admission = self.admission.wrapping_add(1);
    }

    pub fn bump_packed_write(&mut self, revision: &mut u64) {
        self.bump_surfaces();
        self.bump_draws();
        *revision = revision.wrapping_add(1);
    }
}

/// Hands a rebuilt row list to the plan that owns it and answers the one
/// question its consumers have about it: did this rebuild change anything? The
/// comparison happens here, at the owner, once — not once per consumer per
/// frame — so `SourceRevisions` is the whole truth about the rows and nobody
/// downstream has to look at them to find out whether they moved.
///
/// `rebuilt` comes back empty with its allocation intact, ready for the next
/// frame; the rows it carried are now the published ones.
pub fn publish_rows<T: PartialEq>(published: &mut Vec<T>, rebuilt: &mut Vec<T>) -> bool {
    if published == rebuilt {
        rebuilt.clear();
        return false;
    }
    std::mem::swap(published, rebuilt);
    rebuilt.clear();
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FrameProductKind {
    Depth,
    FloatZ,
    SunShadow,
    SpotShadow,
    Colour,
    Emissive,
    Distortion,
    Light,
    TwoD,
}

impl FrameProductKind {
    pub const ALL: [Self; 9] = [
        Self::Depth,
        Self::FloatZ,
        Self::SunShadow,
        Self::SpotShadow,
        Self::Colour,
        Self::Emissive,
        Self::Distortion,
        Self::Light,
        Self::TwoD,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProductTarget {
    Core3dViewColour,

    ResolvedPostSun,

    SunShadowFallbackAtlas,

    SpotShadowMaps,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissingProductCause {
    MissingFrontendEmitter,
    MissingSunShadowProducer,
    MissingSpotShadowProducer,
    MissingDistortionSortKey,
    HostOwnedTwoD,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameProductStatus {
    ResolveReady {
        target: ProductTarget,
    },
    Ready {
        tech_type: TechType,
        target: ProductTarget,
    },
    Missing(MissingProductCause),
}

#[derive(Clone, Debug)]
pub struct SpotShadowFrameSlot {
    pub emitted: lighting_iw4::SpotShadowEmittedSlot,

    pub packed: Arc<ShadowGeometryStreams>,
}

#[derive(Clone, Debug)]
pub struct FrameMaterialRefusal {
    pub key: MaterialDrawKey,
    pub tech_type: TechType,
    pub cause: MaterialRefusal,
}

/// Family-neutral numeric model selection for resident sun candidates.
#[derive(Clone, Copy, Debug)]
pub struct ModelLodOwner {
    pub origin: [f32; 3],
    pub cull_origin: [f32; 3],
    pub cull_distance: u16,
    pub program: asset_core::LodProgram,
}

#[derive(Clone, Debug)]
pub struct ModelLodFrame {
    pub owners: Arc<Vec<ModelLodOwner>>,
    pub eye: Option<[f32; 3]>,
    pub scale_last: Option<f32>,
    pub revision: u64,
}

#[derive(Clone, Debug)]
pub struct FrameProduct {
    kind: FrameProductKind,
    pub generation_id: MaterialGenerationId,
    pub status: FrameProductStatus,
    pub ordered_draws: Vec<RetainedDrawItem>,
    pub camera_static: Option<Arc<FrameProduct>>,
    pub camera_material_rows:
        Vec<Result<asset_material::runtime::MaterialPassRows, MaterialRefusal>>,
    pub camera_code_owners: Vec<CameraCodeOwner>,
    pub camera_code_owner_ids: Vec<Option<u32>>,

    pub sun_near_n: usize,

    pub sun_packed: Option<Arc<[ShadowGeometryStreams; 2]>>,
    pub sun_static: Option<Arc<FrameProduct>>,
    pub sun_dynamic: Option<Arc<FrameProduct>>,
    pub sun_lod: Option<ModelLodFrame>,

    pub spot_slots: Vec<SpotShadowFrameSlot>,

    pub list_digest: u64,

    pub world_geometry_id: u64,

    pub draw_tech: Vec<TechType>,

    pub code_sampler_mask: u64,

    pub material_refusals: Vec<FrameMaterialRefusal>,

    pub has_codemesh: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct CameraCodeOwner {
    pub representative: u32,
    pub constant_mask: u128,
}

pub struct CameraProductRow<'a> {
    pub item: &'a RetainedDrawItem,
    pub tech: Option<TechType>,
    pub material: Option<&'a Result<asset_material::runtime::MaterialPassRows, MaterialRefusal>>,
    pub code_owner: Option<(FrameProductKind, u32)>,
    pub static_row: Option<(FrameProductKind, u32)>,
}

impl FrameProduct {
    pub fn kind(&self) -> FrameProductKind {
        self.kind
    }

    pub fn begin_fill(&mut self, cause: MissingProductCause) {
        self.status = FrameProductStatus::Missing(cause);
        self.ordered_draws.clear();
        self.camera_static = None;
        self.camera_material_rows.clear();
        self.camera_code_owners.clear();
        self.camera_code_owner_ids.clear();
        self.sun_near_n = 0;
        self.sun_packed = None;
        self.sun_static = None;
        self.sun_dynamic = None;
        self.sun_lod = None;
        self.spot_slots.clear();
        self.draw_tech.clear();
        self.list_digest = 0;
        self.world_geometry_id = 0;
        self.code_sampler_mask = 0;
        self.material_refusals.clear();
        self.has_codemesh = false;
    }

    fn camera_static_len(&self) -> usize {
        self.camera_static
            .as_ref()
            .map_or(0, |root| root.ordered_draws.len())
    }

    pub fn camera_draw_count(&self) -> usize {
        self.camera_static_len() + self.ordered_draws.len()
    }

    pub fn camera_row_at(&self, index: usize) -> Option<CameraProductRow<'_>> {
        let n = self.camera_static_len();
        let (table, row) = if index < n {
            (self.camera_static.as_ref()?.as_ref(), index)
        } else {
            (self, index - n)
        };
        Some(CameraProductRow {
            item: table.ordered_draws.get(row)?,
            tech: table.draw_tech.get(row).copied(),
            material: table.camera_material_rows.get(row),
            code_owner: table
                .camera_code_owner_ids
                .get(row)
                .copied()
                .flatten()
                .map(|id| (table.kind, id)),
            static_row: (index < n).then_some((table.kind, row as u32)),
        })
    }

    /// Stable merge of immutable and dynamic camera lanes, without copying
    /// static descriptors into the frame bank. The indices address the two
    /// underlying tables, independent of their interleaved render order.
    pub fn camera_rows(&self) -> impl Iterator<Item = (usize, &RetainedDrawItem)> {
        let root = self
            .camera_static
            .as_ref()
            .map_or(&[][..], |p| p.ordered_draws.as_slice());
        let dynamic = self.ordered_draws.as_slice();
        let (mut a, mut b) = (0, 0);
        std::iter::from_fn(move || {
            let take_root = match (root.get(a), dynamic.get(b)) {
                (Some(x), Some(y)) => (x.key, x.kind.order_tie()) <= (y.key, y.kind.order_tie()),
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => return None,
            };
            if take_root {
                let i = a;
                a += 1;
                Some((i, &root[i]))
            } else {
                let i = b;
                b += 1;
                Some((root.len() + i, &dynamic[i]))
            }
        })
    }

    pub fn camera_items(&self) -> impl Iterator<Item = &RetainedDrawItem> {
        self.camera_rows().map(|(_, item)| item)
    }

    pub fn sun_draw_count(&self) -> usize {
        self.ordered_draws
            .len()
            .saturating_add(
                self.sun_static
                    .as_ref()
                    .map_or(0, |root| root.ordered_draws.len().saturating_mul(2)),
            )
            .saturating_add(
                self.sun_dynamic
                    .as_ref()
                    .map_or(0, |dynamic| dynamic.ordered_draws.len().saturating_mul(2)),
            )
    }

    pub fn sun_items(&self, partition: usize) -> impl Iterator<Item = &RetainedDrawItem> {
        let near = self.sun_near_n.min(self.ordered_draws.len());
        let local = if partition == 0 {
            &self.ordered_draws[..near]
        } else {
            &self.ordered_draws[near..]
        };
        self.sun_static
            .iter()
            .flat_map(|root| root.ordered_draws.iter())
            .chain(local)
            .chain(
                self.sun_dynamic
                    .iter()
                    .flat_map(|dynamic| dynamic.ordered_draws.iter()),
            )
    }

    pub fn binds_code_texture(&self, index: u32) -> bool {
        index < 64 && self.code_sampler_mask & (1u64 << index) != 0
    }

    pub fn tech_type(&self) -> Option<TechType> {
        match self.status {
            FrameProductStatus::Ready { tech_type, .. } => Some(tech_type),
            FrameProductStatus::ResolveReady { .. } | FrameProductStatus::Missing(_) => None,
        }
    }
}

#[derive(Debug)]
pub struct FrameProductsSnapshot {
    pub frame_id: u64,
    products: [FrameProduct; 9],

    pub world_run_surfs: Vec<u16>,

    pub world_run_revision: u64,
    pub camera_payload_revision: [u64; 2],
    pub camera_lod: Option<ModelLodFrame>,
    pub camera_model_planes: Vec<[f32; 4]>,
}

impl FrameProductsSnapshot {
    pub fn empty() -> Self {
        Self {
            frame_id: 0,
            products: FrameProductKind::ALL.map(FrameProduct::missing),
            world_run_surfs: Vec::new(),
            world_run_revision: 0,
            camera_payload_revision: [0; 2],
            camera_lod: None,
            camera_model_planes: Vec::new(),
        }
    }

    pub fn product(&self, kind: FrameProductKind) -> &FrameProduct {
        &self.products[kind as usize]
    }

    pub fn products(&self) -> &[FrameProduct] {
        &self.products
    }

    pub fn swap_product(&mut self, product: &mut FrameProduct) {
        std::mem::swap(&mut self.products[product.kind as usize], product);
    }
}

impl FrameProduct {
    pub fn missing(kind: FrameProductKind) -> Self {
        let cause = match kind {
            FrameProductKind::Colour => MissingProductCause::MissingFrontendEmitter,
            FrameProductKind::SunShadow => MissingProductCause::MissingSunShadowProducer,
            FrameProductKind::SpotShadow => MissingProductCause::MissingSpotShadowProducer,
            FrameProductKind::TwoD => MissingProductCause::HostOwnedTwoD,
            _ => MissingProductCause::MissingFrontendEmitter,
        };
        FrameProduct {
            kind,
            generation_id: MaterialGenerationId::default(),
            status: FrameProductStatus::Missing(cause),
            ordered_draws: Vec::new(),
            camera_static: None,
            camera_material_rows: Vec::new(),
            camera_code_owners: Vec::new(),
            camera_code_owner_ids: Vec::new(),
            sun_near_n: 0,
            sun_packed: None,
            sun_static: None,
            sun_dynamic: None,
            sun_lod: None,
            spot_slots: Vec::new(),
            list_digest: 0,
            world_geometry_id: 0,
            draw_tech: Vec::new(),
            code_sampler_mask: 0,
            material_refusals: Vec::new(),
            has_codemesh: false,
        }
    }
}
