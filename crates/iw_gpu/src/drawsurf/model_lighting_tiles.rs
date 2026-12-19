use crate::contracts::{NativeDevice, NativeQueue};
use lighting_iw4::{MODEL_LIGHTING_ATLAS_DEPTH, MODEL_LIGHTING_TILE_DIM};
use wgpu::{Extent3d, Origin3d, TexelCopyBufferLayout, TexelCopyTextureInfo, TextureAspect};

#[derive(Default)]
pub(crate) struct ModelLightingTileUploads {
    tiles: Vec<crate::contracts::ModelLightingAtlasTileWrite>,
}

impl ModelLightingTileUploads {
    pub fn append(&mut self, writes: &mut crate::contracts::ModelLightingAtlasTileWrites) {
        self.tiles.append(&mut writes.tiles);
    }
    pub fn upload(&mut self, device: &NativeDevice, queue: &NativeQueue) {
        const ROW_BYTES: u32 = (MODEL_LIGHTING_TILE_DIM * 4) as u32;
        const DIM: u32 = MODEL_LIGHTING_TILE_DIM as u32;
        for tile in self.tiles.drain(..) {
            if !tile.image.belongs_to(device.wgpu_device()) {
                continue;
            }
            queue.write_texture(
                TexelCopyTextureInfo {
                    texture: &tile.image.texture,
                    mip_level: 0,
                    origin: Origin3d {
                        x: tile.origin.0,
                        y: tile.origin.1,
                        z: 0,
                    },
                    aspect: TextureAspect::All,
                },
                &tile.texels,
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(ROW_BYTES),
                    rows_per_image: Some(DIM),
                },
                Extent3d {
                    width: DIM,
                    height: DIM,
                    depth_or_array_layers: MODEL_LIGHTING_ATLAS_DEPTH,
                },
            );
        }
    }
}
