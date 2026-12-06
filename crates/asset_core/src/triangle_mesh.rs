/// CPU-side indexed triangle geometry. No window, graphics API, or ECS types.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct TriangleMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Option<Vec<[f32; 3]>>,
    pub tangents: Option<Vec<[f32; 4]>>,
    pub colors: Option<Vec<[f32; 4]>>,
    pub uv0: Option<Vec<[f32; 2]>>,
    pub uv1: Option<Vec<[f32; 2]>>,
    pub indices: Vec<u32>,
}

impl TriangleMesh {
    /// Whether every index is within the position array. Empty geometry is
    /// allowed here; callers decide whether it can be submitted.
    pub fn indices_in_range(&self) -> bool {
        self.indices
            .iter()
            .all(|&index| (index as usize) < self.positions.len())
    }
}
