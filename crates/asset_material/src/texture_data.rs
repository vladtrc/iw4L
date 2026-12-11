use asset_transport::cooked_bundle::{MappedCache, ProductReference};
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
    Mapped(MappedCache),
}

#[derive(Clone, Debug)]
pub struct SharedTexels(TexelBacking);

impl Default for SharedTexels {
    fn default() -> Self {
        Vec::new().into()
    }
}

impl SharedTexels {
    pub fn from_cooked(rows: asset_transport::cooked_bundle::CookedRows<u8>) -> Self {
        if let Some(mapped) = rows.mapped() {
            Self(TexelBacking::Mapped(mapped.clone()))
        } else {
            rows.as_slice().to_vec().into()
        }
    }

    pub(crate) fn from_mapped(map: MappedCache, offset: usize) -> Option<Self> {
        Some(Self(TexelBacking::Mapped(map.view(offset..map.len())?)))
    }
}

impl From<Vec<u8>> for SharedTexels {
    fn from(buf: Vec<u8>) -> Self {
        Self(TexelBacking::Owned(Arc::new(buf)))
    }
}

impl AsRef<[u8]> for SharedTexels {
    fn as_ref(&self) -> &[u8] {
        self
    }
}

impl std::ops::Deref for SharedTexels {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match &self.0 {
            TexelBacking::Owned(buf) => buf,
            TexelBacking::Mapped(map) => map,
        }
    }
}

impl std::ops::DerefMut for SharedTexels {
    fn deref_mut(&mut self) -> &mut [u8] {
        if !matches!(self.0, TexelBacking::Owned(_)) {
            self.0 = TexelBacking::Owned(Arc::new(self.to_vec()));
        }
        let TexelBacking::Owned(buf) = &mut self.0 else {
            unreachable!()
        };
        Arc::make_mut(buf).as_mut_slice()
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
        if bytes.is_empty() {
            return serde::Serialize::serialize(&None::<ProductReference>, s);
        }
        let reference = if let TexelBacking::Mapped(map) = &self.0
            && let Some(reference) =
                ProductReference::mapped(map, asset_transport::ReferenceDomain::Texels)
        {
            reference
        } else {
            ProductReference::content_addressed(asset_transport::ReferenceDomain::Texels, bytes)
                .map_err(serde::ser::Error::custom)?
        };
        serde::Serialize::serialize(&Some(reference), s)
    }
}

impl<'de> serde::Deserialize<'de> for SharedTexels {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Some(reference) = <Option<ProductReference> as serde::Deserialize>::deserialize(d)?
        else {
            return Ok(Self::default());
        };
        let mapped = reference
            .open(asset_transport::ReferenceDomain::Texels)
            .map_err(serde::de::Error::custom)?;
        Ok(Self(TexelBacking::Mapped(mapped)))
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
            return Err(serde::ser::Error::custom(
                "texture has unsupported additional view formats",
            ));
        }
        let metadata = TextureMetadata {
            order: self.data_order,
            descriptor: self
                .texture_descriptor
                .map_label_and_view_formats(|_| (), |_| ()),
            sampler: self.sampler.as_ref().map(|row| row.map_label(|_| ())),
            view: self
                .texture_view_descriptor
                .as_ref()
                .map(|row| row.map_label(|_| ())),
            retain_cpu: self.retain_cpu,
            high_mip_cache_key: self.high_mip_cache_key.clone(),
        };
        serde::Serialize::serialize(&(metadata, &self.data), s)
    }
}
impl<'de> serde::Deserialize<'de> for TextureData {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // SharedTexels serializes as Option<ProductReference>; keep that
        // reference until choosing the runtime mip residency policy. A full
        // golden/cook snapshot must not force full-resolution gameplay upload.
        let (metadata, reference) = <(TextureMetadata, Option<Option<ProductReference>>) as serde::Deserialize>::deserialize(d)?;
        let mut image = Self {
            data: None,
            data_order: metadata.order,
            texture_descriptor: metadata
                .descriptor
                .map_label_and_view_formats(|_| None, |_| &[] as &'static [TextureFormat]),
            sampler: metadata.sampler.map(|row| row.map_label(|_| None)),
            texture_view_descriptor: metadata.view.map(|row| row.map_label(|_| None)),
            retain_cpu: metadata.retain_cpu,
            high_mip_cache_key: metadata.high_mip_cache_key,
        };
        image.data = match reference {
            None => None,
            Some(None) => Some(SharedTexels::default()),
            Some(Some(reference)) => {
                let desc = &image.texture_descriptor;
                let max_dim = crate::material_images::snapshot_tail_max_dim();
                let selected = asset_transport::iwpack::selected_pack_active();
                let size = desc.size.width.max(desc.size.height);
                // An offline snapshot can itself have been cooked at tail
                // resolution. Honor the runtime policy in both directions;
                // a full-resolution request must not depend on later scene
                // visibility or asynchronous promotion.
                let grow = selected
                    && (max_dim == 0 || size < max_dim)
                    && image.high_mip_cache_key.is_some();
                if grow {
                    let key = image.high_mip_cache_key.as_deref().expect("tail key");
                    let expanded = crate::material_images::snapshot_mip_texture(
                        key,
                        desc.format,
                        image.sampler.clone(),
                    )
                    .ok_or_else(|| serde::de::Error::custom("missing snapshot mip chain"))?;
                    let expanded_desc = &expanded.texture_descriptor;
                    let shift = expanded_desc
                        .mip_level_count
                        .checked_sub(desc.mip_level_count)
                        .filter(|&shift| shift < 32)
                        .ok_or_else(|| {
                            serde::de::Error::custom("invalid snapshot mip expansion levels")
                        })?;
                    if desc.size.width != (expanded_desc.size.width >> shift).max(1)
                        || desc.size.height != (expanded_desc.size.height >> shift).max(1)
                        || desc.dimension != TextureDimension::D2
                        || desc.size.depth_or_array_layers != 1
                    {
                        return Err(serde::de::Error::custom(
                            "snapshot mip expansion layout mismatch",
                        ));
                    }
                    image.texture_descriptor.size = expanded_desc.size;
                    image.texture_descriptor.mip_level_count = expanded_desc.mip_level_count;
                    image.sampler = expanded.sampler;
                    image.high_mip_cache_key = expanded.high_mip_cache_key;
                    expanded.data
                } else if selected
                    && reference.range.kind.as_ref() == "mips"
                    && max_dim != 0
                    && desc.dimension == TextureDimension::D2
                    && desc.size.depth_or_array_layers == 1
                    && desc.mip_level_count > 1
                    && size > max_dim
                    && !image.retain_cpu
                    && image.texture_view_descriptor.is_none()
                    && image.high_mip_cache_key.is_none()
                    && let Some(tail) = crate::material_images::snapshot_mip_texture(
                        &reference.range.key,
                        desc.format,
                        image.sampler.clone(),
                    )
                    && tail.high_mip_cache_key.is_some()
                {
                    let tail_desc = &tail.texture_descriptor;
                    let shift = desc
                        .mip_level_count
                        .checked_sub(tail_desc.mip_level_count)
                        .filter(|&shift| shift > 0 && shift < 32)
                        .ok_or_else(|| {
                            serde::de::Error::custom("invalid snapshot mip tail levels")
                        })?;
                    if tail_desc.size.width != (desc.size.width >> shift).max(1)
                        || tail_desc.size.height != (desc.size.height >> shift).max(1)
                    {
                        return Err(serde::de::Error::custom(
                            "snapshot mip tail layout mismatch",
                        ));
                    }
                    image.texture_descriptor.size = tail_desc.size;
                    image.texture_descriptor.mip_level_count = tail_desc.mip_level_count;
                    image.sampler = tail.sampler;
                    image.high_mip_cache_key = tail.high_mip_cache_key;
                    tail.data
                } else {
                    let mapped = reference
                        .open(asset_transport::ReferenceDomain::Texels)
                        .map_err(serde::de::Error::custom)?;
                    Some(SharedTexels(TexelBacking::Mapped(mapped)))
                }
            }
        };
        Ok(image)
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
