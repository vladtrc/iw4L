use std::sync::Arc;

use wgpu_types::{
    Extent3d, FilterMode, MipmapFilterMode, SamplerDescriptor, TextureDataOrder, TextureDescriptor,
    TextureDimension, TextureFormat, TextureUsages, TextureViewDescriptor,
};

/// Shared contiguous texels. Cooked hits borrow the immutable mapped payload;
/// transformations that genuinely change texels detach just that slice.
#[derive(Clone, Debug)]
enum TexelBacking {
    Owned(Arc<Vec<u8>>),
    Mapped(asset_transport::cooked_bundle::MappedCache),
    Cooked(asset_transport::cooked_bundle::CookedRows<u8>),
}

#[derive(Clone, Debug)]
pub struct SharedTexels {
    backing: TexelBacking,
    offset: usize,
}

impl Default for SharedTexels {
    fn default() -> Self { Vec::new().into() }
}

impl SharedTexels {
    pub fn from_cooked(rows: asset_transport::cooked_bundle::CookedRows<u8>) -> Self {
        Self { backing: TexelBacking::Cooked(rows), offset: 0 }
    }

    pub(crate) fn from_mapped(
        map: asset_transport::cooked_bundle::MappedCache,
        offset: usize,
    ) -> Option<Self> {
        (offset <= map.len()).then_some(Self { backing: TexelBacking::Mapped(map), offset })
    }
}

impl From<Vec<u8>> for SharedTexels {
    fn from(buf: Vec<u8>) -> Self {
        Self { backing: TexelBacking::Owned(Arc::new(buf)), offset: 0 }
    }
}

impl AsRef<[u8]> for SharedTexels {
    fn as_ref(&self) -> &[u8] { self }
}

impl std::ops::Deref for SharedTexels {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        let bytes: &[u8] = match &self.backing {
            TexelBacking::Owned(buf) => buf,
            TexelBacking::Mapped(map) => map,
            TexelBacking::Cooked(rows) => rows,
        };
        &bytes[self.offset..]
    }
}

impl std::ops::DerefMut for SharedTexels {
    fn deref_mut(&mut self) -> &mut [u8] {
        if !matches!(self.backing, TexelBacking::Owned(_)) {
            self.backing = TexelBacking::Owned(Arc::new(self.to_vec()));
            self.offset = 0;
        }
        let TexelBacking::Owned(buf) = &mut self.backing else { unreachable!() };
        &mut Arc::make_mut(buf)[self.offset..]
    }
}

/// Decoded CPU texels and their WebGPU layout. No asset server or ECS ownership.
#[derive(Clone, Debug)]
pub struct TextureData {
    pub data: Option<SharedTexels>,
    pub data_order: TextureDataOrder,
    pub texture_descriptor: TextureDescriptor<Option<&'static str>, &'static [TextureFormat]>,
    pub sampler: Option<SamplerDescriptor<Option<&'static str>>>,
    pub texture_view_descriptor: Option<TextureViewDescriptor<Option<&'static str>>>,
    /// Keep the CPU copy after upload, for consumers that still read it.
    pub retain_cpu: bool,
    /// When loaded as tail mips only (e.g. <= 128px), the `mips` disk-cache key
    /// that can be read on demand to promote this texture to full resolution.
    pub high_mip_cache_key: Option<Arc<str>>,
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
        texture.data = Some(data.into());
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
            high_mip_cache_key: None,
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
