//! Single admission policy for the immutable product namespace.
//! Names are persisted on disk; the flags describe lifecycle and reference
//! domains without changing that wire representation.

#[derive(Clone, Copy)]
pub(crate) struct ProductPolicy(u8);

const LOAD: u8 = 1;
const ROWS: u8 = 2;
const TEXELS: u8 = 4;
const TEXT: u8 = 8;

impl ProductPolicy {
    pub(crate) fn release_after_load(self) -> bool {
        self.0 & LOAD != 0
    }
}

/// Every packed kind is registered exactly once. Unknown kinds remain loose
/// cache products and cannot become dependencies of serialized packed data.
pub(crate) fn policy(kind: &str) -> Option<ProductPolicy> {
    let flags = match kind {
        "source_manifest"
        | "pack_identity"
        | "mip_reject"
        | "localize"
        | "zone_envelope"
        | "audio_catalog"
        | "audio_bank"
        | "audio_stream"
        | "audio_stream_reject"
        | "prepared_model_geometry"
        | "iwd_named" => 0,
        "material_table" | "compiled_ports" | "loaded_world" | "common_products"
        | "startup_material" | "ui_menu_catalog" => LOAD,
        "world_geometry" => ROWS | TEXELS,
        "clip_geometry" | "light_grid" | "map_entities" | "static_draws" | "gpu_materials"
        | "iwd_image_index" | "iwd_sound_index" => ROWS,
        "typed_rows" => ROWS | TEXELS | TEXT,
        "mips" | "mip_tail" | "cubemap" | "texel_payload" => LOAD | TEXELS,
        _ => return None,
    };
    Some(ProductPolicy(flags))
}

/// The type of payload a serialized reference is permitted to resolve.
/// Both serialization and deserialization use the same closed policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferenceDomain {
    Rows,
    Texels,
    Text,
}

impl ReferenceDomain {
    pub fn allows(self, kind: &str) -> bool {
        let flag = match self {
            Self::Rows => ROWS,
            Self::Texels => TEXELS,
            Self::Text => TEXT,
        };
        policy(kind).is_some_and(|policy| policy.0 & flag != 0)
    }

    pub(crate) fn content_kind(self) -> &'static str {
        match self {
            Self::Rows | Self::Text => "typed_rows",
            Self::Texels => "texel_payload",
        }
    }
}
