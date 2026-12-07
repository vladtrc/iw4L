use crate::contracts::entries::{ShadowModelSpan, ShadowWorldSpan};

#[derive(Clone, Debug, Default)]
pub struct ShadowGeometryStreams {
    pub world: Vec<ShadowWorldSpan>,
    pub smodel: Vec<ShadowModelSpan>,
    pub xmodel: Vec<ShadowModelSpan>,

    pub world_draw_indices: Vec<u32>,
    pub xmodel_draw_indices: Vec<u32>,

    pub smodel_draw_indices: Vec<u32>,


    pub smodel_skinned: Vec<ShadowModelSpan>,
    pub smodel_skinned_draw_indices: Vec<u32>,

}

impl ShadowGeometryStreams {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.world.is_empty()
            && self.smodel.is_empty()
            && self.xmodel.is_empty()
            && self.smodel_skinned.is_empty()
    }
}
