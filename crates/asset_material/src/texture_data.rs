use wgpu_types::{
    Extent3d, FilterMode, MipmapFilterMode, SamplerDescriptor, TextureDataOrder, TextureDescriptor,
    TextureDimension, TextureFormat, TextureUsages, TextureViewDescriptor,
};

/// Decoded CPU texels and their WebGPU layout. No asset server or ECS ownership.
#[derive(Clone, Debug)]
pub struct TextureData {
    pub data: Option<Vec<u8>>,
    pub data_order: TextureDataOrder,
    pub texture_descriptor: TextureDescriptor<Option<&'static str>, &'static [TextureFormat]>,
    pub sampler: Option<SamplerDescriptor<Option<&'static str>>>,
    pub texture_view_descriptor: Option<TextureViewDescriptor<Option<&'static str>>>,
    /// Keep the CPU copy after upload, for consumers that still read it.
    pub retain_cpu: bool,
}

impl TextureData {
    pub fn new(
        size: Extent3d,
        dimension: TextureDimension,
        data: Vec<u8>,
        format: TextureFormat,
        retain_cpu: bool,
    ) -> Self {
        if format.block_dimensions() == (1, 1)
            && let Some(pixel_size) = format.block_copy_size(None)
        {
            debug_assert_eq!(
                size.width as usize
                    * size.height as usize
                    * size.depth_or_array_layers as usize
                    * pixel_size as usize,
                data.len(),
                "Pixel data, size and format have to match"
            );
        }
        let mut texture = Self::new_uninit(size, dimension, format, retain_cpu);
        texture.data = Some(data);
        texture
    }

    pub fn new_uninit(
        size: Extent3d,
        dimension: TextureDimension,
        format: TextureFormat,
        retain_cpu: bool,
    ) -> Self {
        Self {
            data: None,
            data_order: TextureDataOrder::default(),
            texture_descriptor: TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension,
                format,
                usage: TextureUsages::TEXTURE_BINDING
                    | TextureUsages::COPY_DST
                    | TextureUsages::COPY_SRC,
                view_formats: &[],
            },
            sampler: None,
            texture_view_descriptor: None,
            retain_cpu,
        }
    }

    pub fn width(&self) -> u32 {
        self.texture_descriptor.size.width
    }

    pub fn height(&self) -> u32 {
        self.texture_descriptor.size.height
    }
}

pub fn linear_sampler() -> SamplerDescriptor<Option<&'static str>> {
    SamplerDescriptor {
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        mipmap_filter: MipmapFilterMode::Linear,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_is_cpu_owned_with_explicit_layout() {
        let size = Extent3d {
            width: 2,
            height: 1,
            depth_or_array_layers: 1,
        };
        let texture = TextureData::new(
            size,
            TextureDimension::D2,
            vec![255; 8],
            TextureFormat::Rgba8Unorm,
            true,
        );
        assert_eq!((texture.width(), texture.height()), (2, 1));
        assert_eq!(texture.data.as_deref(), Some(&[255; 8][..]));
        assert_eq!(texture.texture_descriptor.mip_level_count, 1);
        assert!(texture.retain_cpu);
        assert!(texture.sampler.is_none());
        assert_eq!(linear_sampler().mipmap_filter, MipmapFilterMode::Linear);
    }
}
