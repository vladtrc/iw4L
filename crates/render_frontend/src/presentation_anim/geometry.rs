use render_gpu::contracts::SmodelVertex;

pub fn install_retained_packed(
    packed_ok: bool,
    packed: Vec<[u8; asset_iw4::size::GFX_PACKED_VERTEX]>,
    decoded_count: usize,
    empty: &'static str,
    missing: &'static str,
) -> asset_world::PackedVertexPayload {
    if packed_ok && packed.len() == decoded_count && !packed.is_empty() {
        asset_world::PackedVertexPayload::Iw4(packed)
    } else if decoded_count == 0 {
        asset_world::PackedVertexPayload::Unavailable {
            source_layout: empty,
        }
    } else {
        asset_world::PackedVertexPayload::Unavailable {
            source_layout: missing,
        }
    }
}

pub fn append_mesh(
    mesh: &asset_core::TriangleMesh,
    vertices: &mut Vec<SmodelVertex>,
    indices: &mut Vec<u32>,
) -> Option<(u32, u32)> {
    let positions = &mesh.positions;
    let normals = mesh.normals.as_deref();
    let uvs = mesh.uv0.as_deref();
    let colors = mesh.colors.as_deref();
    let mesh_indices = &mesh.indices;
    let count = mesh_indices.len();
    let n = positions.len();
    if n == 0 || count == 0 {
        return None;
    }
    if !mesh.indices_in_range() {
        return None;
    }

    let base = vertices.len() as u32;
    for (i, positions_entry) in positions[..n].iter().enumerate() {
        vertices.push(SmodelVertex {
            position: (*positions_entry),
            normal: normals
                .and_then(|a| a.get(i).copied())
                .unwrap_or([0.0, 0.0, 1.0]),
            color: colors.and_then(|a| a.get(i).copied()).unwrap_or([1.0; 4]),
            uv0: uvs.and_then(|a| a.get(i).copied()).unwrap_or([0.0; 2]),
        });
    }
    let index_start = indices.len() as u32;
    indices.extend(mesh_indices.iter().map(|&index| base + index));
    Some((index_start, count as u32))
}
