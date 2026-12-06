use crate::TextureData;
use crate::asset_graph::{AssetRef, AssetRefCensus};
use fastfile_iw4::{AssetType, Ptr};
use std::collections::BTreeMap;
use std::sync::Arc;

pub const TS_2D: u8 = 0;
pub const TS_COLOR_MAP: u8 = 2;

pub const TS_NORMAL_MAP: u8 = 5;
pub const TS_SPECULAR_MAP: u8 = 8;
pub const TS_WATER_MAP: u8 = 0x0B;


#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageVariantId {
    pub payload: u64,
    pub usage: u32,
}

#[derive(Clone, Debug)]
pub struct AuthoredImage {
    pub namespace: crate::FamilyId,
    pub name: AssetRef,
    pub map_type: u8,
    pub semantic: u8,
    pub category: u8,
    pub use_srgb_reads: bool,
    pub width: u16,
    pub height: u16,
    pub depth: u16,
    pub level_count: u8,
    pub format: u32,
    pub payload: Arc<Vec<u8>>,
    pub decoded: Option<Arc<TextureData>>,
    pub common_owned: bool,
    pub decoded_variant: Option<ImageVariantId>,
    pub decoded_by: Option<u64>,

    pub pending_decode: Option<u64>,
}

impl AuthoredImage {
    pub(super) fn accepts_decoded_from(&self, source: &Self) -> bool {
        if self.map_type != source.map_type
            || self.semantic != source.semantic
            || self.category != source.category
            || self.use_srgb_reads != source.use_srgb_reads
            || self.width != source.width
            || self.height != source.height
            || self.depth != source.depth
            || self.level_count != source.level_count
            || self.format != source.format
            || self.payload != source.payload
        {
            return false;
        }
        match (self.decoded_variant, source.decoded_variant) {
            (Some(expected), Some(actual)) => expected == actual,
            (None, None) => !self.payload.is_empty(),
            _ => false,
        }
    }

    pub(super) fn take_decoded_from(&mut self, source: &mut Self) {
        self.decoded = source.decoded.take();
        self.decoded_variant = source.decoded_variant;
        self.decoded_by = source.decoded_by;
        self.common_owned = source.common_owned;
    }
}

#[derive(Clone, Debug, Default)]
pub struct StandInTextures {
    pub color: Option<(String, Arc<TextureData>, bool)>,
    pub normal: Option<(String, Arc<TextureData>, bool)>,
    pub specular: Option<(String, Arc<TextureData>, bool)>,
}

#[derive(Clone, Debug, Hash)]
pub struct MaterialTextureBinding {
    pub name_hash: u32,

    pub name_start: u8,
    pub name_end: u8,
    pub sampler_state: u8,
    pub semantic: u8,
    pub image: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct MaterialConstant {
    pub name_hash: u32,
    pub name: [u8; 12],
    pub literal: [f32; 4],
}

#[derive(Clone, Debug)]
pub struct AuthoredShader {
    pub namespace: crate::FamilyId,
    pub name: AssetRef,
    pub kind: AssetType,

    pub program: Arc<Vec<u8>>,
}

impl AuthoredShader {
    pub const fn is_vertex(&self) -> bool {
        matches!(self.kind, AssetType::VertexShader)
    }

    pub const fn is_pixel(&self) -> bool {
        matches!(self.kind, AssetType::PixelShader)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AuthoredVertexDecl {
    pub layout: crate::VertexLayout,
    pub name: AssetRef,
    pub stream_count: u8,
    pub has_optional_source: u8,
    pub routing: [[u8; 2]; asset_iw4::vertex_decl::ROUTING_COUNT],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AssetPointerIdentity {
    pub block: u8,
    pub offset: u32,
}

impl From<Ptr> for AssetPointerIdentity {
    fn from(pointer: Ptr) -> Self {
        Self {
            block: pointer.block,
            offset: pointer.offset,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MaterialLinkAddress {
    pub identity: AssetPointerIdentity,
    pub aliasable: bool,
}
impl MaterialLinkAddress {
    pub const fn new(block: u8, offset: u32, aliasable: bool) -> Self {
        Self {
            identity: AssetPointerIdentity { block, offset },
            aliasable,
        }
    }
}
impl From<Ptr> for MaterialLinkAddress {
    fn from(pointer: Ptr) -> Self {
        Self::new(
            pointer.block,
            pointer.offset,
            fastfile_iw4::block_is_aliasable(pointer.block),
        )
    }
}
impl From<MaterialLinkAddress> for AssetPointerIdentity {
    fn from(address: MaterialLinkAddress) -> Self {
        address.identity
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OwnedShaderRef {
    pub pointer_identity: AssetPointerIdentity,
    pub shader: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum OwnedShaderArgument {
    MaterialVertexConstant {
        destination: u16,
        name_hash: u32,
    },
    LiteralVertexConstant {
        destination: u16,
        words: Option<[u32; 4]>,
    },
    MaterialPixelSampler {
        destination: u16,
        name_hash: u32,
    },
    CodeVertexConstant {
        destination: u16,
        index: u16,
        first_row: u8,
        row_count: u8,
    },
    CodePixelSampler {
        destination: u16,
        index: u32,
    },
    CodePixelConstant {
        destination: u16,
        index: u16,
        first_row: u8,
        row_count: u8,
    },
    MaterialPixelConstant {
        destination: u16,
        name_hash: u32,
    },

    LiteralPixelConstant {
        destination: u16,
        words: Option<[u32; 4]>,
    },
    Unknown {
        argument_type: u16,
        raw: [u8; 8],
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OwnedMaterialPass {
    pub pass_index: u8,
    pub vertex_decl_identity: AssetPointerIdentity,

    pub vertex_decl: Option<usize>,
    pub vertex_shader: OwnedShaderRef,
    pub pixel_shader: OwnedShaderRef,
    pub per_prim_arg_count: u8,
    pub per_obj_arg_count: u8,
    pub stable_arg_count: u8,

    pub custom_sampler_flags: u8,

    pub t5_custom_sampler_flags: u8,
    pub arguments: Vec<OwnedShaderArgument>,
    pub arguments_truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OwnedTechnique {
    pub source_selection: Option<render_material::SourceTechniqueSelection>,
    pub flags: u16,
    pub passes: Vec<OwnedMaterialPass>,
    pub body_scanned: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OwnedTechniqueGraph {
    pub slots: Vec<Option<OwnedTechnique>>,
    pub rows_truncated: u16,
    pub arguments_truncated: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TechniqueTable {
    pub slots: u64,

    pub scanned: u64,

    pub technique0_flags: u8,

    pub model_lighting_const: Option<bool>,

    pub max_pass_count: u16,

    pub pass_count_by_slot: [u8; asset_iw4::size::TECHNIQUE_SLOT_COUNT],

    pub graph: Option<Arc<OwnedTechniqueGraph>>,
}

impl Default for TechniqueTable {
    fn default() -> Self {
        Self {
            slots: 0,
            scanned: 0,
            technique0_flags: 0,
            model_lighting_const: None,
            max_pass_count: 0,
            pass_count_by_slot: [0; asset_iw4::size::TECHNIQUE_SLOT_COUNT],
            graph: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrossGameReason {
    FeatureVariantDonor,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrossGameTechsetResolution {
    pub want_namespace: crate::FamilyId,
    pub want_name: String,
    pub got_namespace: crate::FamilyId,
    pub got_name: String,
    pub reason: CrossGameReason,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TechniqueSetFacts {
    pub namespace: crate::FamilyId,
    pub name: AssetRef,

    pub zone: crate::ZoneOwner,

    pub table: Option<TechniqueTable>,

    pub has_source_techniques: bool,

    pub fallback_table: Option<TechniqueTable>,

    pub world_vert_format: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TechsetKey<'a> {
    pub namespace: crate::FamilyId,
    pub name: &'a str,
}

impl<'a> TechsetKey<'a> {
    pub fn new(namespace: crate::FamilyId, name: &'a str) -> Self {
        Self { namespace, name }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TechsetResolve<'a> {
    Hit {
        index: usize,
        facts: &'a TechniqueSetFacts,
    },

    GraphMissing {
        index: usize,
    },

    Foreign {
        got: crate::FamilyId,
        index: usize,
    },
    Missing,
}

/// Per-material draw-key facts. Shader graphs belong exclusively to the
/// technique-set catalog; material rows never clone or rebase those graphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MaterialTechniqueFlags {
    pub slots: u64,
    pub technique0_flags: u8,
}

impl From<&TechniqueTable> for MaterialTechniqueFlags {
    fn from(table: &TechniqueTable) -> Self {
        Self {
            slots: table.slots,
            technique0_flags: table.technique0_flags,
        }
    }
}

#[derive(Clone, Debug)]
pub struct AuthoredMaterial {
    pub name: AssetRef,

    pub namespace: crate::FamilyId,
    pub technique_set: AssetRef,

    pub technique_set_edge: crate::AssetEdge<crate::TechniqueSetSpace>,
    pub draw_surf: u64,
    pub sort_key: u8,

    pub info_game_flags: u8,

    pub texture_atlas: Option<[u8; 2]>,

    pub surface_type_bits: Option<u32>,
    pub layered_surface_types: Option<u32>,

    pub state_flags: u8,

    pub camera_region: u8,

    pub state_bits: Vec<[u32; 2]>,

    pub state_bits_entry: Option<[u8; asset_iw4::size::TECHNIQUE_SLOT_COUNT]>,

    pub native_state_bits_entry: Option<Vec<u8>>,

    pub technique_table: Option<MaterialTechniqueFlags>,

    pub route: Option<asset_iw4::MaterialDrawRoute>,
    pub textures: Vec<MaterialTextureBinding>,
    pub constants: Vec<MaterialConstant>,

    pub zone: crate::asset_graph::ZoneOwner,
}

impl AuthoredMaterial {
    pub fn state_bits_agreement<T: PartialEq>(
        &self,
        decode: impl Fn([u32; 2]) -> T,
    ) -> asset_iw4::ColorPassAgreement<T> {
        asset_iw4::color_pass_agreement(
            self.state_bits_entry.as_ref(),
            &self.state_bits,
            self.route.map(|route| route.technique_slots),
            decode,
        )
    }

    pub fn agreed_draw_mode(&self) -> Option<crate::MaterialDrawMode> {
        self.state_bits_agreement(crate::MaterialDrawMode::from_state_bits)
            .agreed()
    }

    pub fn agreed_alpha_test_cutoff(&self) -> Option<Option<f32>> {
        self.state_bits_agreement(crate::alpha_test_cutoff_from_state_bits)
            .agreed()
    }

    pub fn is_sky(&self) -> bool {
        matches!(
            self.route.map(|route| route.pass),
            Some(asset_iw4::MaterialPass::Sky(_))
        )
    }

    pub fn is_multiply(&self) -> bool {
        self.agreed_draw_mode() == Some(crate::MaterialDrawMode::Multiply)
    }

    pub fn is_shadowcaster(&self) -> bool {
        matches!(
            self.route.map(|route| route.pass),
            Some(asset_iw4::MaterialPass::ShadowOnly)
        )
    }

    pub fn takes_model_lighting(&self) -> Option<bool> {
        Some(self.route?.takes_model_lighting())
    }

    pub fn is_unlit(&self) -> Option<bool> {
        Some(matches!(
            self.route?.pass,
            asset_iw4::MaterialPass::Unlit | asset_iw4::MaterialPass::Sky(_)
        ))
    }

    pub fn cull_face(&self) -> Option<crate::MaterialCullFace> {
        self.state_bits_agreement(crate::cull_face_from_state_bits)
            .agreed()
    }

    pub fn color_map_transform(&self) -> crate::ColorMapTransform {
        match self.agreed_draw_mode() {
            Some(
                crate::MaterialDrawMode::Blend
                | crate::MaterialDrawMode::Additive
                | crate::MaterialDrawMode::Screen,
            ) => crate::ColorMapTransform::Unknown,
            None => match self.route.map(|route| route.pass) {
                Some(
                    asset_iw4::MaterialPass::Lit
                    | asset_iw4::MaterialPass::Unlit
                    | asset_iw4::MaterialPass::Sky(_),
                ) => crate::ColorMapTransform::Square,
                Some(asset_iw4::MaterialPass::ShadowOnly) | None => {
                    crate::ColorMapTransform::Unknown
                }
            },
            Some(_) => crate::ColorMapTransform::Square,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MaterialDefinitions {
    pub materials: Vec<AuthoredMaterial>,
    pub images: Vec<AuthoredImage>,
    pub shaders: Vec<AuthoredShader>,
    pub vertex_decls: Vec<AuthoredVertexDecl>,
    pub(super) techsets: Vec<TechniqueSetFacts>,

    pub capture_gaps: usize,

    pub argument_gaps: BTreeMap<crate::FamilyId, BTreeMap<String, u32>>,

    pub link_reused_materials: usize,
    pub link_reused_images: usize,

    pub cross_game_techset_resolutions: Vec<CrossGameTechsetResolution>,

    /// Zones whose materials sort after the retail 4096, like a foreign
    /// common's: the other maps of a projectile_flight atlas, drawn with the match.
    pub sort_leftover_zones: std::collections::BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MaterialImageMemory {
    pub images: usize,
    pub decoded_images: usize,
    pub payload_bytes: usize,
    pub decoded_bytes: usize,
}

impl MaterialImageMemory {
    pub const fn total_bytes(self) -> usize {
        self.payload_bytes + self.decoded_bytes
    }

    pub fn report_row(self, label: &str) -> String {
        format!(
            "{label}: images={} decoded={} payload={:.1}MiB decoded_pixels={:.1}MiB total={:.1}MiB",
            self.images,
            self.decoded_images,
            self.payload_bytes as f64 / (1024.0 * 1024.0),
            self.decoded_bytes as f64 / (1024.0 * 1024.0),
            self.total_bytes() as f64 / (1024.0 * 1024.0),
        )
    }
}

pub fn alternate_techset_name(family: crate::FamilyId, name: &str) -> String {
    crate::material_compile::compiler::compiler_for(family).map_or_else(
        || name.to_owned(),
        |compiler| compiler.alternate_techset_name(name),
    )
}

/// Immutable lookup used when publishing and compiling a complete catalog.
/// First-row semantics match the walk's linear resolver.
pub(crate) struct TechsetLookup<'a> {
    rows: &'a [TechniqueSetFacts],
    local: std::collections::HashMap<(crate::FamilyId, &'a str), usize>,
    real_with_table: std::collections::HashMap<&'a str, Vec<usize>>,
}

impl<'a> TechsetLookup<'a> {
    pub(crate) fn new(rows: &'a [TechniqueSetFacts]) -> Self {
        let mut local = std::collections::HashMap::new();
        let mut real_with_table = std::collections::HashMap::<_, Vec<_>>::new();
        for (index, row) in rows.iter().enumerate().filter(|(_, row)| row.name.is_real()) {
            local.entry((row.namespace, row.name.as_str())).or_insert(index);
            if row.table.is_some() {
                real_with_table.entry(row.name.as_str()).or_default().push(index);
            }
        }
        Self { rows, local, real_with_table }
    }

    pub(crate) fn resolve(&self, key: TechsetKey<'_>) -> TechsetResolve<'a> {
        resolve_techset(
            key,
            |name| self.local.get(&(key.namespace, name)).map(|&index| (index, &self.rows[index])),
            |name| self.real_with_table.get(name)?.iter().copied()
                .find(|&index| self.rows[index].namespace != key.namespace)
                .map(|index| (index, &self.rows[index])),
        )
    }
}

fn resolve_techset<'a>(
    key: TechsetKey<'_>,
    find_named: impl Fn(&str) -> Option<(usize, &'a TechniqueSetFacts)>,
    find_foreign: impl Fn(&str) -> Option<(usize, &'a TechniqueSetFacts)>,
) -> TechsetResolve<'a> {
    let want = AssetRef::bare_name(key.name);
    if want.is_empty() {
        return TechsetResolve::Missing;
    }
    if let Some((index, facts)) = find_named(want) {
        if facts.table.is_some() {
            return TechsetResolve::Hit { index, facts };
        }
        let stripped = alternate_techset_name(key.namespace, want);
        if stripped != want
            && let Some((index, facts)) = find_named(&stripped)
            && facts.table.is_some()
        {
            return TechsetResolve::Hit { index, facts };
        }
        return TechsetResolve::GraphMissing { index };
    }
    let stripped = alternate_techset_name(key.namespace, want);
    if stripped != want
        && let Some((index, facts)) = find_named(&stripped)
    {
        if facts.table.is_some() {
            return TechsetResolve::Hit { index, facts };
        }
        return TechsetResolve::GraphMissing { index };
    }
    if let Some((index, facts)) = find_foreign(want) {
        return TechsetResolve::Foreign {
            got: facts.namespace,
            index,
        };
    }
    TechsetResolve::Missing
}


impl MaterialDefinitions {
    pub fn note_argument_gap(&mut self, family: crate::FamilyId, key: String) {
        *self
            .argument_gaps
            .entry(family)
            .or_default()
            .entry(key)
            .or_default() += 1;
    }
    pub(super) fn resolve_technique_set_in<'a>(
        techsets: &'a [TechniqueSetFacts],
        key: TechsetKey<'_>,
    ) -> TechsetResolve<'a> {
        resolve_techset(
            key,
            |name| techsets.iter().enumerate().find(|(_, facts)| {
                facts.namespace == key.namespace && facts.name.is_real() && facts.name.as_str() == name
            }),
            |name| techsets.iter().enumerate().find(|(_, facts)| {
                facts.namespace != key.namespace && facts.name.is_real()
                    && facts.name.as_str() == name && facts.table.is_some()
            }),
        )
    }

    fn ref_census<'a>(names: impl Iterator<Item = &'a AssetRef>) -> AssetRefCensus {
        let mut census = AssetRefCensus::default();
        for name in names {
            census.push(name);
        }
        census
    }

    pub fn image_memory(&self) -> MaterialImageMemory {
        let mut census = MaterialImageMemory {
            images: self.images.len(),
            ..MaterialImageMemory::default()
        };
        for image in &self.images {
            census.payload_bytes += image.payload.len();
            if let Some(decoded) = image.decoded.as_ref() {
                census.decoded_images += 1;
                census.decoded_bytes += decoded.data.as_ref().map_or(0, |data| data.len());
            }
        }
        census
    }

    pub fn namespace_count(&self, ns: crate::FamilyId) -> usize {
        self.materials.iter().filter(|m| m.namespace == ns).count()
    }

    pub fn zone_of(&self, index: usize) -> crate::asset_graph::ZoneOwner {
        self.materials
            .get(index)
            .map(|material| material.zone)
            .unwrap_or(asset_core::ZoneOwner::UNKNOWN)
    }

    pub fn material_index_by_key(&self, key: &crate::MaterialKey) -> Option<crate::MaterialIndex> {
        self.material_index_by_ns(key.namespace, &key.name)
    }

    pub fn material_index_by_ns(
        &self,
        namespace: crate::FamilyId,
        name: &str,
    ) -> Option<crate::MaterialIndex> {
        let want = AssetRef::bare_name(name);
        if want.is_empty() {
            return None;
        }
        self.materials
            .iter()
            .position(|m| m.namespace == namespace && m.name.is_real() && m.name.as_str() == want)
            .map(crate::MaterialIndex::from_order)
    }

    pub fn image_index_by_key(&self, namespace: crate::FamilyId, name: &str) -> Option<usize> {
        let want = AssetRef::bare_name(name);
        if want.is_empty() {
            return None;
        }
        self.images.iter().position(|image| {
            image.namespace == namespace && image.name.is_real() && image.name.as_str() == want
        })
    }

    pub fn material_ref_census(&self) -> AssetRefCensus {
        Self::ref_census(self.materials.iter().map(|m| &m.name))
    }

    pub fn image_ref_census(&self) -> AssetRefCensus {
        Self::ref_census(self.images.iter().map(|image| &image.name))
    }

    pub fn shader_ref_census(&self) -> AssetRefCensus {
        Self::ref_census(self.shaders.iter().map(|shader| &shader.name))
    }

    pub fn vertex_decl_ref_census(&self) -> AssetRefCensus {
        Self::ref_census(self.vertex_decls.iter().map(|decl| &decl.name))
    }

    pub fn agreed_draw_mode_count(&self) -> usize {
        self.materials
            .iter()
            .filter(|material| material.agreed_draw_mode().is_some())
            .count()
    }

    pub fn lit_band_draw_mode_conflict_count(&self) -> usize {
        self.materials
            .iter()
            .filter(|material| {
                let Some(route) = material.route else {
                    return false;
                };
                if !matches!(route.pass, asset_iw4::MaterialPass::Lit)
                    || route.takes_model_lighting()
                {
                    return false;
                }
                asset_iw4::lit_band_decode_conflicts(
                    material.state_bits_entry.as_ref(),
                    &material.state_bits,
                    route.technique_slots,
                    crate::MaterialDrawMode::from_state_bits,
                )
            })
            .count()
    }

    pub fn unresolved_draw_mode_count(&self) -> usize {
        self.materials
            .iter()
            .filter(|material| material.agreed_draw_mode().is_none())
            .count()
    }

    pub fn technique_set_facts(&self) -> &[TechniqueSetFacts] {
        &self.techsets
    }

    pub fn resolve_technique_set(&self, key: TechsetKey<'_>) -> TechsetResolve<'_> {
        Self::resolve_technique_set_in(&self.techsets, key)
    }

    pub fn technique_set_edge_census(&self) -> crate::AssetEdgeCensus {
        let mut census = crate::AssetEdgeCensus::default();
        for material in &self.materials {
            census.push(material.technique_set_edge);
        }
        census
    }

    pub fn unrouted_material_count(&self) -> usize {
        self.materials
            .iter()
            .filter(|material| material.route.is_none())
            .count()
    }

    pub fn constant(material: &AuthoredMaterial, name: &str) -> Option<[f32; 4]> {
        material
            .constants
            .iter()
            .find(|constant| crate::material_constant_name(&constant.name) == name)
            .map(|constant| constant.literal)
    }

    pub fn material_animation(material: &AuthoredMaterial) -> [[f32; 4]; 4] {
        let uv_anim = Self::constant(material, "uvAnimParms").unwrap_or([0.0; 4]);
        let (Some(parms), Some(begin), Some(end)) = (
            Self::constant(material, "falloffParms"),
            Self::constant(material, "falloffBegin"),
            Self::constant(material, "falloffEndCo"),
        ) else {
            return [uv_anim, [0.0; 4], [0.0; 4], [0.0; 4]];
        };
        [uv_anim, parms, [begin[0], begin[1], begin[2], 1.0], end]
    }

    pub fn hud_image_name(&self, material: &AuthoredMaterial) -> Option<&str> {
        let named = |semantic: u8| {
            material
                .textures
                .iter()
                .find(|texture| texture.semantic == semantic && texture.image.is_some())
                .and_then(|texture| self.images.get(texture.image?))
                .map(|image| image.name.as_str())
                .filter(|name| !name.is_empty())
        };
        named(TS_2D).or_else(|| named(TS_COLOR_MAP))
    }

    pub fn color_binding_count(&self) -> usize {
        self.materials
            .iter()
            .filter(|material| {
                material
                    .textures
                    .iter()
                    .any(|texture| texture.semantic == TS_COLOR_MAP && texture.image.is_some())
            })
            .count()
    }

    pub fn normal_binding_count(&self) -> usize {
        self.materials
            .iter()
            .filter(|material| {
                material
                    .textures
                    .iter()
                    .any(|texture| texture.semantic == TS_NORMAL_MAP && texture.image.is_some())
            })
            .count()
    }

    pub fn alpha_test_count(&self) -> usize {
        self.materials
            .iter()
            .filter(|material| {
                material
                    .agreed_alpha_test_cutoff()
                    .is_some_and(|v| v.is_some())
            })
            .count()
    }

    pub fn blend_count(&self) -> usize {
        self.materials
            .iter()
            .filter(|material| {
                matches!(
                    material.agreed_draw_mode(),
                    Some(crate::MaterialDrawMode::Blend)
                )
            })
            .count()
    }

    pub fn multiply_count(&self) -> usize {
        self.materials
            .iter()
            .filter(|material| material.is_multiply())
            .count()
    }

    pub fn sky_count(&self) -> usize {
        self.materials
            .iter()
            .filter(|material| material.is_sky())
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexed_techsets_preserve_first_real_row_and_foreign_resolution() {
        let iw4 = crate::FamilyId::IW4;
        let other = crate::FamilyId::new("test_other");
        let row = |namespace, name: &str, present: bool| TechniqueSetFacts {
            namespace,
            name: AssetRef::decode(name),
            zone: crate::ZoneOwner::UNKNOWN,
            table: present.then(TechniqueTable::default),
            has_source_techniques: false,
            fallback_table: None,
            world_vert_format: 0,
        };
        let rows = [
            row(iw4, ",a", true),
            row(other, "a", true),
            row(iw4, "a", false),
            row(iw4, "a", true),
            row(iw4, "b", true),
            row(other, "c", false),
        ];
        let lookup = TechsetLookup::new(&rows);
        for family in [iw4, other] {
            for name in ["a", ",a", "b", "c", "missing", ""] {
                let key = TechsetKey::new(family, name);
                assert_eq!(lookup.resolve(key), MaterialDefinitions::resolve_technique_set_in(&rows, key));
            }
        }
        assert!(matches!(lookup.resolve(TechsetKey::new(iw4, "a")), TechsetResolve::GraphMissing { index: 2 }));
        assert!(matches!(lookup.resolve(TechsetKey::new(other, "b")), TechsetResolve::Foreign { index: 4, .. }));
    }

    #[test]
    fn material_draw_flags_do_not_own_technique_graphs() {
        let graph = Arc::new(OwnedTechniqueGraph {
            slots: vec![None; asset_iw4::size::TECHNIQUE_SLOT_COUNT],
            rows_truncated: 0,
            arguments_truncated: 0,
        });
        let table = TechniqueTable {
            slots: 3,
            technique0_flags: 0x20,
            graph: Some(Arc::clone(&graph)),
            ..Default::default()
        };
        let flags = MaterialTechniqueFlags::from(&table);
        assert_eq!(flags.slots, 3);
        assert_eq!(flags.technique0_flags, 0x20);
        assert_eq!(Arc::strong_count(&graph), 2);
        let mut copied = table.clone();
        assert!(Arc::ptr_eq(copied.graph.as_ref().unwrap(), &graph));
        Arc::make_mut(copied.graph.as_mut().unwrap()).rows_truncated = 1;
        assert_eq!(table.graph.as_ref().unwrap().rows_truncated, 0);
    }
}
