pub use asset_model::{half_to_f32, unpack_packed_tex_coords};
pub(crate) use asset_model::{normalize_or_up, unpack_color, unpack_unit_vec};

#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct WorldMeshStats {
    pub vertices: usize,
    pub triangles: usize,
    pub surfaces: usize,

    pub skipped_surfaces: usize,

    pub sky_surfaces: usize,

    pub sky_material: Option<usize>,

    pub unrouted_surfaces: usize,

    pub undecided_state_bits_surfaces: usize,

    pub min: [f32; 3],
    pub max: [f32; 3],

    pub bounds: Option<[f32; 6]>,
}

#[derive(Debug)]
pub enum WorldMeshError {
    InvalidAabbChildrenOffset {
        offset: i32,
        stride: i32,
    },
    ConflictingVertexLayer {
        vertex: usize,
    },

    NoGeometry,

    NegativeBoundsHalf {
        table: BoundsTable,
        index: usize,
        axis: usize,
        half: f32,
    },
    Zone(fastfile_iw4::ZoneError),
    Source {
        family: asset_core::FamilyId,
        detail: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundsTable {
    AabbNode { cell: usize },

    Surface,

    SmodelInst,
}

impl std::fmt::Display for BoundsTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BoundsTable::AabbNode { cell } => write!(f, "cell {cell} GfxAabbTree node"),
            BoundsTable::Surface => write!(f, "surface bounds"),
            BoundsTable::SmodelInst => write!(f, "GfxStaticModelInst"),
        }
    }
}

impl std::fmt::Display for WorldMeshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WorldMeshError::InvalidAabbChildrenOffset { offset, stride } => {
                write!(
                    f,
                    "AABB child byte displacement {offset} is not a multiple of source stride {stride}"
                )
            }
            WorldMeshError::ConflictingVertexLayer { vertex } => {
                write!(f, "T5 vertex {vertex} has conflicting layer records")
            }
            WorldMeshError::NoGeometry => write!(f, "zone has no GfxWorld geometry"),
            WorldMeshError::NegativeBoundsHalf {
                table,
                index,
                axis,
                half,
            } => write!(
                f,
                "{table} {index}: half[{axis}] = {half} is negative — the lane read \
                 this box in the wrong representation (mid/half vs mins/maxs)"
            ),
            WorldMeshError::Zone(e) => write!(f, "reading world geometry: {e}"),
            WorldMeshError::Source { family, detail } => {
                write!(f, "reading {} world geometry: {detail}", family.as_str())
            }
        }
    }
}

impl std::error::Error for WorldMeshError {}

impl From<fastfile_iw4::ZoneError> for WorldMeshError {
    fn from(e: fastfile_iw4::ZoneError) -> Self {
        Self::Zone(e)
    }
}
