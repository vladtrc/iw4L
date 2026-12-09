use crate::contracts::TextureHandle;
use crate::resources::texture::{NativeTexture, TextureUpload};
use crate::resources::wgpu::{
    Device, Extent3d, Queue, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
    TextureViewDescriptor, TextureViewDimension,
};
use lighting_iw4::{
    MODEL_LIGHTING_ATLAS_DEPTH, MODEL_LIGHTING_ATLAS_WIDTH, MODEL_LIGHTING_TILE_BYTES,
    MODEL_LIGHTING_TILE_DIM, ModelLightingAtlasDims, ModelLightingTileIndex,
};

#[derive(Clone)]
pub struct WorldModelLightingAtlas {
    pub image: TextureHandle,
    pub dims: ModelLightingAtlasDims,
}

impl WorldModelLightingAtlas {
    pub fn new(
        device: &Device,
        queue: &Queue,
        dims: ModelLightingAtlasDims,
        data: Option<Vec<u8>>,
    ) -> Self {
        let image = NativeTexture::upload(
            device,
            queue,
            TextureUpload {
                descriptor: TextureDescriptor {
                    label: Some("model lighting atlas"),
                    size: Extent3d {
                        width: MODEL_LIGHTING_ATLAS_WIDTH,
                        height: dims.image_height,
                        depth_or_array_layers: MODEL_LIGHTING_ATLAS_DEPTH,
                    },
                    dimension: TextureDimension::D3,
                    format: TextureFormat::Rgba8Unorm,
                    mip_level_count: 1,
                    sample_count: 1,
                    usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                    view_formats: &[],
                },
                data,
                data_order: Default::default(),
                view: Some(TextureViewDescriptor {
                    dimension: Some(TextureViewDimension::D3),
                    ..Default::default()
                }),
                sampler: None,
                retain_cpu: false,
            },
        );
        Self { image, dims }
    }
}

pub fn model_lighting_tile_texels(
    tile: &[u8; MODEL_LIGHTING_TILE_BYTES],
) -> [u8; MODEL_LIGHTING_TILE_BYTES] {
    let Some(flat) = ml_tile_debug_colour() else {
        return *tile;
    };
    let mut painted = [0u8; MODEL_LIGHTING_TILE_BYTES];
    for texel in painted.as_chunks_mut::<4>().0 {
        texel.copy_from_slice(&flat);
    }
    painted
}

#[derive(Default)]
pub struct ModelLightingAtlasTileWrites {
    pub tiles: Vec<ModelLightingAtlasTileWrite>,
}

pub struct ModelLightingAtlasTileWrite {
    pub image: TextureHandle,
    pub origin: (u32, u32),
    pub texels: [u8; MODEL_LIGHTING_TILE_BYTES],
}

impl ModelLightingAtlasTileWrites {
    pub fn push(
        &mut self,
        image: &TextureHandle,
        entry: ModelLightingTileIndex,
        tile: &[u8; MODEL_LIGHTING_TILE_BYTES],
    ) -> bool {
        let origin = entry.texel_origin();
        let tile_dim = MODEL_LIGHTING_TILE_DIM as u32;
        if origin.0.saturating_add(tile_dim) > image.texture.width()
            || origin.1.saturating_add(tile_dim) > image.texture.height()
            || image.texture.depth_or_array_layers() != MODEL_LIGHTING_ATLAS_DEPTH
        {
            return false;
        }
        self.tiles.push(ModelLightingAtlasTileWrite {
            image: image.clone(),
            origin,
            texels: model_lighting_tile_texels(tile),
        });
        true
    }
}

fn ml_tile_debug_colour() -> Option<[u8; 4]> {
    use std::sync::OnceLock;
    static COLOUR: OnceLock<Option<[u8; 4]>> = OnceLock::new();
    *COLOUR.get_or_init(|| {
        let raw = std::env::var("IW4L_ML_TILE_DEBUG").ok()?;
        let mut parts = raw.split(',').map(|part| part.trim().parse::<u8>());
        let (Some(Ok(r)), Some(Ok(g)), Some(Ok(b))) = (parts.next(), parts.next(), parts.next())
        else {
            diag::warn!(
                World,
                "unparseable IW4L_ML_TILE_DEBUG={raw:?}; tiles unchanged"
            );
            return None;
        };
        diag::warn!(
            World,
            "model lighting tile A/B: every tile forced to {r},{g},{b},255"
        );
        Some([r, g, b, 255])
    })
}
