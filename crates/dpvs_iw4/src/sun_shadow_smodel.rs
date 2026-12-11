pub const STATIC_MODEL_FLAG_NO_CAST_SHADOW: u8 = 0x10;

#[derive(Clone, Copy, Debug)]
pub struct GfxStaticModelDrawInstShadow {
    pub flags: u8,

    pub cull_dist: u16,

    pub origin: [f32; 3],
}

#[inline]
fn origin_dist_sq(origin: [f32; 3], lod_origin: [f32; 3]) -> f32 {
    let dx = origin[0] - lod_origin[0];
    let dy = origin[1] - lod_origin[1];
    let dz = origin[2] - lod_origin[2];
    dx * dx + dy * dy + dz * dz
}

#[must_use]
pub fn smodel_cull_dist_hides(cull_dist: u16, dist_sq: f32, lod_scale: Option<f32>) -> bool {
    if cull_dist == 0 {
        return false;
    }
    let cull = f32::from(cull_dist);
    let scaled_sq = match lod_scale {
        Some(s) => dist_sq * s * s,
        None => dist_sq,
    };
    cull * cull <= scaled_sq
}

pub fn sun_shadow_smodel_admits(
    inst: &GfxStaticModelDrawInstShadow,
    eye: Option<[f32; 3]>,
    lod_scale: Option<f32>,
) -> bool {
    inst.flags & STATIC_MODEL_FLAG_NO_CAST_SHADOW == 0
        && eye.is_none_or(|eye| {
            !smodel_cull_dist_hides(inst.cull_dist, origin_dist_sq(inst.origin, eye), lod_scale)
        })
}

pub fn sun_shadow_smodel_slots<'a>(
    vis: [&'a [u8]; 2],
    insts: &'a [GfxStaticModelDrawInstShadow],
    lod_origin: Option<[f32; 3]>,
    lod_scale: Option<f32>,
) -> impl Iterator<Item = (usize, [bool; 2])> + 'a {
    let len = vis[0]
        .len()
        .max(vis[1].len())
        .min(usize::from(u16::MAX) + 1);
    insts
        .iter()
        .take(len)
        .enumerate()
        .filter_map(move |(i, inst)| {
            let visible = vis.map(|partition| partition.get(i).is_some_and(|&v| v != 0));
            ((visible[0] || visible[1]) && sun_shadow_smodel_admits(inst, lod_origin, lod_scale))
                .then_some((i, visible))
        })
}
