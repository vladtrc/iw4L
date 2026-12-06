//! Validated shader source residency. Cooked sources retain the immutable
//! mapping instead of allocating a String for each admitted material port.
use asset_transport::cooked_bundle::CookedRows;
use std::sync::Arc;

#[derive(Clone)]
enum ShaderText {
    Native(Arc<d3d9_sm3::PassWgsl>),
    Cached { bytes: CookedRows<u8>, range: std::ops::Range<usize> },
}

#[derive(Clone)]
pub struct CompiledPassWgsl {
    text: ShaderText,
    pub attribute_count: usize,
    pub varying_count: usize,
    pub vertex_constant_len: usize,
    pub pixel_constant_len: usize,
    pub sampler_count: usize,
}

impl CompiledPassWgsl {
    pub fn from_native(module: Arc<d3d9_sm3::PassWgsl>) -> Self {
        Self {
            attribute_count: module.attribute_count,
            varying_count: module.varying_count,
            vertex_constant_len: module.vertex_constant_len,
            pixel_constant_len: module.pixel_constant_len,
            sampler_count: module.sampler_count,
            text: ShaderText::Native(module),
        }
    }

    pub fn from_cached(
        bytes: CookedRows<u8>,
        range: std::ops::Range<usize>,
        counts: [usize; 5],
    ) -> Option<Self> {
        std::str::from_utf8(bytes.get(range.clone())?).ok()?;
        Some(Self {
            text: ShaderText::Cached { bytes, range },
            attribute_count: counts[0],
            varying_count: counts[1],
            vertex_constant_len: counts[2],
            pixel_constant_len: counts[3],
            sampler_count: counts[4],
        })
    }

    pub fn source(&self) -> &str {
        match &self.text {
            ShaderText::Native(module) => &module.source,
            ShaderText::Cached { bytes, range } =>
                std::str::from_utf8(&bytes[range.clone()]).expect("validated immutable WGSL source"),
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
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use asset_transport::cooked_bundle::CookedBundle;

    #[test]
    fn compiled_shader_keeps_immutable_bundle_source() {
        let key = format!("test-shader-{}", std::process::id());
        let source = "fn test() {}";
        let bytes = format!("head{source}");
        CookedBundle::write_cached("shader_test", &key, 1, [(1, bytes.as_bytes())]).unwrap();
        let bundle = Arc::new(CookedBundle::open_cached("shader_test", &key, 1).unwrap());
        let rows = CookedRows::from_section(bundle.clone(), 1).unwrap();
        let module = CompiledPassWgsl::from_cached(rows, 4..bytes.len(), [1, 2, 3, 4, 5]).unwrap();
        let file = asset_transport::ensure_artifacts_dir().unwrap()
            .join("cache/shader_test").join(&key[..2]).join(&key);
        std::fs::remove_file(file).unwrap();
        drop(bundle);
        assert_eq!(module.source(), source);
        assert_eq!(module.clone().source().as_ptr(), module.source().as_ptr());
        assert_eq!(module.vertex_constant_len, 3);
    }
}
