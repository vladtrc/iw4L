/// CPU-side indexed triangle geometry. No window, graphics API, or ECS types.
#[derive(Clone, Debug, Default)]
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

#[cfg(test)]
mod tests {
    use super::TriangleMesh;

    #[test]
    fn triangle_indices_are_checked_against_positions() {
        let mut mesh = TriangleMesh {
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            indices: vec![0, 1, 2],
            ..TriangleMesh::default()
        };
        assert!(mesh.indices_in_range());
        mesh.indices[2] = 3;
        assert!(!mesh.indices_in_range());
        mesh.indices[2] = u32::MAX;
        assert!(!mesh.indices_in_range());
    }

    #[test]
    fn default_mesh_has_no_indices() {
        let mesh = TriangleMesh::default();
        assert!(mesh.positions.is_empty());
        assert!(mesh.indices.is_empty());
        assert!(mesh.indices_in_range());
    }
}
