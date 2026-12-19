//! Validated shader source residency. Cooked sources retain the immutable
//! mapping instead of allocating a String for each admitted material port.
use asset_transport::cooked_bundle::{MappedCache, ProductReference};
use std::sync::{Arc, OnceLock};

#[derive(Clone)]
enum ShaderText {
    Native(Arc<d3d9_sm3::PassWgsl>),
    Mapped(MappedCache),
}

#[derive(Clone)]
pub struct CompiledPassWgsl {
    text: ShaderText,
    source_digest: [u8; 32],
    pub attribute_count: usize,
    pub varying_count: usize,
    pub vertex_constant_len: usize,
    pub pixel_constant_len: usize,
    pub sampler_count: usize,
    pub structured: bool,
}

impl CompiledPassWgsl {
    pub fn from_native(module: Arc<d3d9_sm3::PassWgsl>) -> Self {
        Self {
            attribute_count: module.attribute_count,
            varying_count: module.varying_count,
            vertex_constant_len: module.vertex_constant_len,
            pixel_constant_len: module.pixel_constant_len,
            sampler_count: module.sampler_count,
            structured: module.structured,
            source_digest: *blake3::hash(module.source.as_bytes()).as_bytes(),
            text: ShaderText::Native(module),
        }
    }

    fn from_reference(reference: &ShaderReference) -> Result<Self, String> {
        let bytes = reference
            .product
            .open(asset_transport::ReferenceDomain::Text)?;
        std::str::from_utf8(&bytes).map_err(|_| "invalid cooked WGSL source")?;
        let [
            attribute_count,
            varying_count,
            vertex_constant_len,
            pixel_constant_len,
            sampler_count,
        ] = reference.counts;
        Ok(Self {
            source_digest: *blake3::hash(&bytes).as_bytes(),
            text: ShaderText::Mapped(bytes),
            attribute_count,
            varying_count,
            vertex_constant_len,
            pixel_constant_len,
            sampler_count,
            structured: reference.structured,
        })
    }

    fn reference(&self) -> Result<ShaderReference, String> {
        let product = match &self.text {
            ShaderText::Mapped(bytes) => {
                ProductReference::mapped(bytes, asset_transport::ReferenceDomain::Text)
            }
            ShaderText::Native(_) => None,
        }
        .map_or_else(
            || {
                ProductReference::content_addressed(
                    asset_transport::ReferenceDomain::Text,
                    self.source().as_bytes(),
                )
            },
            Ok,
        )?;
        Ok(ShaderReference {
            product,
            counts: [
                self.attribute_count,
                self.varying_count,
                self.vertex_constant_len,
                self.pixel_constant_len,
                self.sampler_count,
            ],
            structured: self.structured,
        })
    }

    pub fn is_mapped(&self) -> bool {
        matches!(self.text, ShaderText::Mapped(_))
    }

    pub fn release_clean_pages(&self) {
        if let ShaderText::Mapped(bytes) = &self.text {
            bytes.release_clean_pages();
        }
    }

    pub fn source_digest(&self) -> [u8; 32] {
        self.source_digest
    }

    pub fn source(&self) -> &str {
        match &self.text {
            ShaderText::Native(module) => &module.source,
            ShaderText::Mapped(bytes) => {
                std::str::from_utf8(bytes).expect("validated immutable WGSL source")
            }
        }
    }
}

impl PartialEq for CompiledPassWgsl {
    fn eq(&self, other: &Self) -> bool {
        self.attribute_count == other.attribute_count
            && self.varying_count == other.varying_count
            && self.vertex_constant_len == other.vertex_constant_len
            && self.pixel_constant_len == other.pixel_constant_len
            && self.sampler_count == other.sampler_count
            && self.structured == other.structured
            && self.source() == other.source()
    }
}
impl Eq for CompiledPassWgsl {}

impl std::fmt::Debug for CompiledPassWgsl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompiledPassWgsl")
            .field("source_bytes", &self.source().len())
            .field("attribute_count", &self.attribute_count)
            .field("varying_count", &self.varying_count)
            .field("vertex_constant_len", &self.vertex_constant_len)
            .field("pixel_constant_len", &self.pixel_constant_len)
            .field("sampler_count", &self.sampler_count)
            .field("structured", &self.structured)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct ShaderReference {
    product: ProductReference,
    counts: [usize; 5],
    structured: bool,
}

impl serde::Serialize for CompiledPassWgsl {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serde::Serialize::serialize(
            &self.reference().map_err(serde::ser::Error::custom)?,
            serializer,
        )
    }
}
impl<'de> serde::Deserialize<'de> for CompiledPassWgsl {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let reference = ShaderReference::deserialize(deserializer)?;
        Self::from_reference(&reference).map_err(serde::de::Error::custom)
    }
}

/// A cooked optional shader variant is resolved only when the matching GPU
/// pipeline is admitted. Normal maps never fault unused exit-clip sources.
#[derive(Clone, Debug)]
pub struct CompiledShaderVariant {
    source: VariantSource,
    resolved: Arc<OnceLock<Arc<CompiledPassWgsl>>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum VariantSource {
    Native(Arc<CompiledPassWgsl>),
    Cooked(ShaderReference),
}

impl CompiledShaderVariant {
    pub fn new(module: CompiledPassWgsl) -> Self {
        Self {
            source: VariantSource::Native(Arc::new(module)),
            resolved: Arc::new(OnceLock::new()),
        }
    }

    pub fn release_clean_pages(&self) {
        if let Some(module) = self.resolved.get() {
            module.release_clean_pages();
        }
    }

    pub fn resolve(&self) -> Option<Arc<CompiledPassWgsl>> {
        match &self.source {
            VariantSource::Native(module) => Some(module.clone()),
            VariantSource::Cooked(reference) => {
                if let Some(module) = self.resolved.get() {
                    return Some(module.clone());
                }
                let module = Arc::new(CompiledPassWgsl::from_reference(reference).ok()?);
                let _ = self.resolved.set(module);
                self.resolved.get().cloned()
            }
        }
    }
}

impl PartialEq for CompiledShaderVariant {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
    }
}
impl Eq for CompiledShaderVariant {}

impl serde::Serialize for CompiledShaderVariant {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let reference = match &self.source {
            VariantSource::Native(module) => {
                module.reference().map_err(serde::ser::Error::custom)?
            }
            VariantSource::Cooked(reference) => reference.clone(),
        };
        // A reused loose cooked metadata product must record unused variants
        // too, so a later portal does not require the loose cache.
        if asset_transport::iwpack::recording() {
            reference
                .product
                .open(asset_transport::ReferenceDomain::Text)
                .map_err(serde::ser::Error::custom)?;
        }
        serde::Serialize::serialize(&reference, serializer)
    }
}
impl<'de> serde::Deserialize<'de> for CompiledShaderVariant {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let reference = ShaderReference::deserialize(deserializer)?;
        if asset_transport::iwpack::recording() {
            reference
                .product
                .open(asset_transport::ReferenceDomain::Text)
                .map_err(serde::de::Error::custom)?;
        }
        Ok(Self {
            source: VariantSource::Cooked(reference),
            resolved: Arc::new(OnceLock::new()),
        })
    }
}
