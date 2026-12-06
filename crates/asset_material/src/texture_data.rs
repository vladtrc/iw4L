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

impl serde::Serialize for SharedTexels {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let bytes: &[u8] = self;
        let key = blake3::hash(bytes).to_hex().to_string();
        if !bytes.is_empty() && asset_transport::cooked_bundle::MappedCache::open("texel_payload", &key).is_none() {
            asset_transport::cache_put("texel_payload", &key, bytes).map_err(serde::ser::Error::custom)?;
        }
        serde::Serialize::serialize(&(key, bytes.len() as u64), s)
    }
}
impl<'de> serde::Deserialize<'de> for SharedTexels {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (key, len) = <(String, u64) as serde::Deserialize>::deserialize(d)?;
        if len == 0 { return Ok(Self::default()); }
        let mapped = asset_transport::cooked_bundle::MappedCache::open("texel_payload", &key)
            .ok_or_else(|| serde::de::Error::custom("missing cooked texels"))?;
        if mapped.len() as u64 != len || blake3::hash(&mapped).to_hex().as_str() != key {
            return Err(serde::de::Error::custom("cooked texel checksum"));
        }
        Ok(Self { backing: TexelBacking::Mapped(mapped), offset: 0 })
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct TextureMetadata {
    order: TextureDataOrder,
    descriptor: TextureDescriptor<(), ()>,
    sampler: Option<SamplerDescriptor<()>>,
    view: Option<TextureViewDescriptor<()>>,
    retain_cpu: bool,
    high_mip_cache_key: Option<Arc<str>>,
}

impl serde::Serialize for TextureData {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if !self.texture_descriptor.view_formats.is_empty() {
            return Err(serde::ser::Error::custom("texture has unsupported additional view formats"));
        }
        let metadata = TextureMetadata {
            order: self.data_order,
            descriptor: self.texture_descriptor.map_label_and_view_formats(|_| (), |_| ()),
            sampler: self.sampler.as_ref().map(|row| row.map_label(|_| ())),
            view: self.texture_view_descriptor.as_ref().map(|row| row.map_label(|_| ())),
            retain_cpu: self.retain_cpu,
            high_mip_cache_key: self.high_mip_cache_key.clone(),
        };
        serde::Serialize::serialize(&(metadata, &self.data), s)
    }
}
impl<'de> serde::Deserialize<'de> for TextureData {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (metadata, data) = <(TextureMetadata, Option<SharedTexels>) as serde::Deserialize>::deserialize(d)?;
        Ok(Self {
            data,
            data_order: metadata.order,
            texture_descriptor: metadata.descriptor.map_label_and_view_formats(|_| None, |_| &[] as &'static [TextureFormat]),
            sampler: metadata.sampler.map(|row| row.map_label(|_| None)),
            texture_view_descriptor: metadata.view.map(|row| row.map_label(|_| None)),
            retain_cpu: metadata.retain_cpu,
            high_mip_cache_key: metadata.high_mip_cache_key,
        })
    }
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
