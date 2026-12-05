use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use frame::render_runtime::NativeRenderRegistration;
use lighting_iw4::{
    MODEL_LIGHTING_ATLAS_DEPTH, MODEL_LIGHTING_TILE_BYTES, MODEL_LIGHTING_TILE_DIM,
};
use render_scene::{NativeDevice, NativeQueue};
use wgpu::{Extent3d, Origin3d, TexelCopyBufferLayout, TexelCopyTextureInfo, TextureAspect};

#[derive(Resource, Default)]
pub struct ModelLightingTileUploads {
    pub tiles: Vec<ModelLightingTileUpload>,
}

pub struct ModelLightingTileUpload {
    pub image: render_scene::TextureHandle,
    pub origin: (u32, u32),
    pub texels: [u8; MODEL_LIGHTING_TILE_BYTES],
}

pub(super) fn register(app: &mut App) {
    let Some(render_app) = NativeRenderRegistration::get(app) else {
        return;
    };
    render_app.init_resource::<ModelLightingTileUploads>();
}

/// Native atlas handles retain the allocation until all submitted frame writes retire.
fn upload_model_lighting_tiles(
    mut uploads: ResMut<ModelLightingTileUploads>,
    device: Res<NativeDevice>,
    queue: Res<NativeQueue>,
) {
    const ROW_BYTES: u32 = (MODEL_LIGHTING_TILE_DIM * 4) as u32;
    const DIM: u32 = MODEL_LIGHTING_TILE_DIM as u32;
    for tile in uploads.tiles.drain(..) {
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

pub(super) fn prepare_frame(world: &mut bevy_ecs::prelude::World) {
    world
        .run_system_cached(upload_model_lighting_tiles)
        .expect("native upload model lighting tiles");
}
