//! Static geometry draw records shared by the cooker and the GPU renderer.
use asset_transport::cooked_bundle::{CookedBundle, CookedRows};

const KIND: &str = "static_draws";
const VERSION: u32 = 1;
pub const NO_MATERIAL: u32 = u32::MAX;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct StaticDrawRow {
    pub aabb_min: [f32; 4],
    pub aabb_max: [f32; 4],
    pub sphere: [f32; 4],
    pub first_index: u32,
    pub index_count: u32,
    pub material_id: u32,
    pub technique_set_id: u32,
}
impl StaticDrawRow {
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        (self.aabb_max[3] > 0.0).then(|| {
            (
                self.aabb_min[..3].try_into().unwrap(),
                self.aabb_max[..3].try_into().unwrap(),
            )
        })
    }
    pub fn sphere_bounds(&self) -> Option<([f32; 3], f32)> {
        (self.aabb_max[3] > 0.0).then(|| (self.sphere[..3].try_into().unwrap(), self.sphere[3]))
    }
}

/// Both native vertex layouts start with a float3 position. The keyed rows
/// encode the exact uploaded geometry, not the looser source DPVS bounds.
/// Required immutable geometry product for cooker admission. A selected pack
/// never regenerates draw metadata from the vertex/index payloads.
pub fn static_draw_rows<const N: usize>(
    vertices: &[[u8; N]],
    indices: &[u32],
    ranges: &[(u32, u32)],
    material_ids: &[[u32; 2]],
) -> Result<CookedRows<StaticDrawRow>, String> {
    if ranges.is_empty() {
        return Ok(CookedRows::default());
    }
    let ids = |index: usize| material_ids.get(index).copied().unwrap_or([NO_MATERIAL; 2]);
    let mut hash = blake3::Hasher::new();
    hash.update(&VERSION.to_le_bytes());
    hash.update(&(N as u64).to_le_bytes());
    hash.update(&(vertices.len() as u64).to_le_bytes());
    hash.update(vertices.as_flattened());
    hash.update(&(indices.len() as u64).to_le_bytes());
    hash.update(bytemuck::cast_slice(indices));
    for (i, &(start, count)) in ranges.iter().enumerate() {
        for word in [start, count, ids(i)[0], ids(i)[1]] {
            hash.update(&word.to_le_bytes());
        }
    }
    let key = hash.finalize().to_hex();
    let open = || -> Option<CookedRows<StaticDrawRow>> {
        let bundle = CookedBundle::open_cached(KIND, &key, VERSION)?;
        let rows = CookedRows::<StaticDrawRow>::from_section(&bundle, 1)?;
        if rows.len() != ranges.len()
            || rows
                .iter()
                .zip(ranges)
                .enumerate()
                .any(|(i, (row, &(first, count)))| {
                    row.first_index != first
                        || row.index_count != count
                        || [row.material_id, row.technique_set_id] != ids(i)
                })
        {
            return None;
        }
        Some(rows)
    };
    if let Some(rows) = open() {
        return Ok(rows);
    }
    if asset_transport::iwpack::selected_pack_active() {
        return Err(format!(
            "selected iwpack is missing or has invalid static draws {key}; recook required"
        ));
    }
    let mut rows = Vec::with_capacity(ranges.len());
    for (i, &(start, count)) in ranges.iter().enumerate() {
        let [material_id, technique_set_id] = ids(i);
        let mut row = StaticDrawRow {
            first_index: start,
            index_count: count,
            material_id,
            technique_set_id,
            ..Default::default()
        };
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        let mut ok = count > 0;
        if ok {
            if let Some(end) = (start as usize).checked_add(count as usize)
                && let Some(slice) = indices.get(start as usize..end)
            {
                'verts: for &index in slice {
                    let Some(vertex) = vertices.get(index as usize) else {
                        ok = false;
                        break;
                    };
                    for axis in 0..3 {
                        let at = axis * 4;
                        let Some(bytes) = vertex.get(at..at + 4) else {
                            ok = false;
                            break 'verts;
                        };
                        let value = f32::from_le_bytes(bytes.try_into().unwrap());
                        if !value.is_finite() {
                            ok = false;
                            break 'verts;
                        }
                        lo[axis] = lo[axis].min(value);
                        hi[axis] = hi[axis].max(value);
                    }
                }
            } else {
                ok = false;
            }
        }
        if ok {
            let center: [f32; 3] = std::array::from_fn(|axis| (lo[axis] + hi[axis]) * 0.5);
            let radius = (0..3)
                .map(|axis| (hi[axis] - center[axis]).powi(2))
                .sum::<f32>()
                .sqrt();
            row.aabb_min = [lo[0], lo[1], lo[2], 0.0];
            row.aabb_max = [hi[0], hi[1], hi[2], 1.0];
            row.sphere = [center[0], center[1], center[2], radius];
        }
        rows.push(row);
    }
    if CookedBundle::write_cached(KIND, &key, VERSION, [(1, bytemuck::cast_slice(&rows))]).is_ok() {
        if let Some(mapped) = open() {
            return Ok(mapped);
        }
    }
    if asset_transport::iwpack::recording() {
        return Err(format!("could not publish static draw product {key}"));
    }
    Ok(rows.into())
}
