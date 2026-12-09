use crate::prepare::scene::world::WorldSmodelLightingSample;
use lighting_iw4::{
    MODEL_LIGHTING_ATLAS_DEPTH, MODEL_LIGHTING_ATLAS_WIDTH, MODEL_LIGHTING_TILE_DIM,
    ModelLightingAtlasDims, ModelLightingTileIndex,
};

fn smodel_lighting_enabled() -> bool {
    !matches!(
        std::env::var("IW4L_SMODEL_LIGHTING").as_deref(),
        Ok("0") | Ok("false") | Ok("off") | Ok("no")
    )
}

/// Immutable authored-slot lighting handles, installed with the world.
pub struct WorldSmodelLighting {
    pub packed_lighting: Vec<Option<[u8; 4]>>,
    pub handles: Vec<u16>,
    pub lit_slots: Vec<bool>,
}

impl WorldSmodelLighting {
    pub fn new(slot_count: usize, samples: &[WorldSmodelLightingSample]) -> Self {
        let mut packed_lighting = vec![None; slot_count];
        for sample in samples {
            if let Some(slot) = packed_lighting.get_mut(sample.authored_slot) {
                *slot = Some(sample.packed_lighting);
            }
        }
        Self {
            packed_lighting,
            handles: vec![0; slot_count],
            lit_slots: vec![false; slot_count],
        }
    }

    pub(crate) fn bake_atlas(
        &mut self,
        dims: ModelLightingAtlasDims,
        samples: &[WorldSmodelLightingSample],
    ) -> Vec<u8> {
        let width = MODEL_LIGHTING_ATLAS_WIDTH as usize;
        let height = dims.image_height as usize;
        let depth = MODEL_LIGHTING_ATLAS_DEPTH as usize;
        let tile_dim = MODEL_LIGHTING_TILE_DIM;
        let mut texels = vec![0; width * height * depth * 4];
        let mut next = 1u16; // preserve entry zero for the host fallback
        for sample in samples {
            let slot = sample.authored_slot;
            if !self.lit_slots.get(slot).copied().unwrap_or(false) {
                continue;
            }
            let handle = if self.handles[slot] == 0 {
                let entry = next;
                assert!(
                    u32::from(entry) < dims.smodel_entry_limit,
                    "resident static lighting atlas exhausted"
                );
                next = next
                    .checked_add(1)
                    .expect("static lighting handle overflow");
                self.handles[slot] = next;
                next
            } else {
                self.handles[slot]
            };
            let entry = ModelLightingTileIndex::from_handle(handle).expect("resident tile");
            let (x, y) = entry.texel_origin();
            let tile = render_gpu::contracts::model_lighting_atlas::model_lighting_tile_texels(
                &sample.tile_rgba,
            );
            for z in 0..depth {
                for row in 0..tile_dim {
                    let src = (z * tile_dim + row) * tile_dim * 4;
                    let dst = ((z * height + y as usize + row) * width + x as usize) * 4;
                    texels[dst..dst + tile_dim * 4].copy_from_slice(&tile[src..src + tile_dim * 4]);
                }
            }
        }
        texels
    }

    #[inline]
    pub fn packed_lighting_for_slot(&self, slot: usize) -> Option<[u8; 4]> {
        self.packed_lighting.get(slot).copied().flatten()
    }
}

pub(crate) fn prepare_smodel_lighting(
    samples: &[WorldSmodelLightingSample],
    slot_count: usize,
) -> Option<WorldSmodelLighting> {
    if !smodel_lighting_enabled() || samples.is_empty() {
        return None;
    }
    Some(WorldSmodelLighting::new(slot_count, samples))
}

pub(crate) fn slot_has_lighting_sample(lighting: &WorldSmodelLighting, index: usize) -> bool {
    lighting.packed_lighting_for_slot(index).is_some()
}

pub(crate) fn surfaces_take_model_lighting(
    surface_materials: impl IntoIterator<Item = Option<assets::MaterialIndex>>,
    materials: &crate::assemble::drawsurf::RuntimeMaterialCatalog,
) -> bool {
    surface_materials.into_iter().any(|material| {
        material
            .and_then(|id| materials.derived(id))
            .is_some_and(|m| m.uses_model_lighting_const || m.takes_model_lighting)
    })
}

pub(crate) fn slot_is_lit_candidate(
    lighting: &WorldSmodelLighting,
    index: usize,
    surfaces_take_model_lighting: bool,
) -> bool {
    surfaces_take_model_lighting && slot_has_lighting_sample(lighting, index)
}
