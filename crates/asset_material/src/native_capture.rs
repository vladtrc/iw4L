//! Shared capture operations for native family adapters.
use crate::material_catalog::*;

pub fn capture_material_constants<P: Copy>(
    table: Option<P>,
    count: usize,
    at: impl Fn(P, usize) -> P,
    u8_at: impl Fn(P, usize) -> Option<u8>,
    u32_at: impl Fn(P, usize) -> Option<u32>,
    f32_at: impl Fn(P, usize) -> Option<f32>,
) -> Option<Vec<MaterialConstant>> {
    let mut constants = Vec::with_capacity(count);
    if let Some(table) = table {
        for i in 0..count {
            let constant = at(table, i * 32);
            let mut name = [0; 12];
            for (offset, byte) in name.iter_mut().enumerate() {
                *byte = u8_at(constant, 4 + offset)?;
            }
            constants.push(MaterialConstant {
                name_hash: u32_at(constant, 0)?,
                name,
                literal: [
                    f32_at(constant, 16)?,
                    f32_at(constant, 20)?,
                    f32_at(constant, 24)?,
                    f32_at(constant, 28)?,
                ],
            });
        }
    }
    Some(constants)
}

pub fn capture_pass_arguments(
    authored: impl ExactSizeIterator<Item = ([u8; 8], [u32; 4], bool)>,
    per_prim: u8,
    per_obj: u8,
    mut decode: impl FnMut([u8; 8], [u32; 4], bool) -> Option<OwnedShaderArgument>,
    mut leftover: impl FnMut([u8; 8]),
) -> (Vec<OwnedShaderArgument>, [u8; 3]) {
    let prim_n = usize::from(per_prim);
    let obj_n = usize::from(per_obj);
    let mut arguments = Vec::with_capacity(authored.len());
    let mut counts = [0u8; 3];
    for (index, (raw, words, present)) in authored.enumerate() {
        if let Some(owned) = decode(raw, words, present) {
            arguments.push(owned);
            let bucket = if index < prim_n {
                0
            } else if index < prim_n.saturating_add(obj_n) {
                1
            } else {
                2
            };
            counts[bucket] = counts[bucket].saturating_add(1);
        } else {
            leftover(raw);
        }
    }
    (arguments, counts)
}
pub fn capture_shader_ref(
    catalog: &MaterialCatalog,
    kind: LinkKind,
    address: MaterialLinkAddress,
) -> OwnedShaderRef {
    OwnedShaderRef {
        pointer_identity: address.into(),
        shader: catalog.links().resolve(kind, address),
    }
}

pub fn capture_shader_program<P: Copy>(
    shell_metadata: bool,
    program: Option<P>,
    words: usize,
    read: impl Fn(P, usize) -> Option<u32>,
) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    if !shell_metadata && let Some(program) = program {
        bytes.reserve(words * 4);
        for i in 0..words {
            bytes.extend_from_slice(&read(program, i * 4)?.to_le_bytes());
        }
    }
    Some(bytes)
}
pub fn capture_vertex_routing(
    source: &[[u8; 2]],
) -> [[u8; 2]; asset_iw4::vertex_decl::ROUTING_COUNT] {
    let mut routing = [[0u8; 2]; asset_iw4::vertex_decl::ROUTING_COUNT];
    for (slot, pair) in routing.iter_mut().zip(source) {
        *slot = *pair;
    }
    routing
}
pub fn capture_technique_slot(
    catalog: &mut MaterialCatalog,
    scanned: bool,
    flags: u16,
    body: Option<MaterialLinkAddress>,
    passes: Vec<OwnedMaterialPass>,
) -> Option<OwnedTechnique> {
    let technique = if scanned {
        Some(OwnedTechnique {
            source_selection: None,
            flags,
            passes,
            body_scanned: true,
        })
    } else {
        body.and_then(|body| catalog.links().technique(body))
    };
    if let (Some(body), Some(technique)) = (body, &technique) {
        catalog
            .links_mut()
            .remember_technique(body, technique.clone());
    }
    technique
}
pub fn captured_technique_table(
    slots_bits: u64,
    scanned_bits: u64,
    technique0_flags: u8,
    max_pass_count: u16,
    pass_count_by_slot: [u8; asset_iw4::size::TECHNIQUE_SLOT_COUNT],
    slots: Vec<Option<OwnedTechnique>>,
    rows_truncated: u16,
    arguments_truncated: u16,
) -> TechniqueTable {
    TechniqueTable {
        slots: slots_bits,
        scanned: scanned_bits,
        technique0_flags,
        model_lighting_const: Some(graph_slots_bind_model_lighting_const(&slots)),
        max_pass_count,
        pass_count_by_slot,
        graph: Some(std::sync::Arc::new(OwnedTechniqueGraph {
            slots,
            rows_truncated,
            arguments_truncated,
        })),
    }
}

pub fn capture_material_textures<P: Copy>(
    table: Option<P>,
    count: usize,
    stride: usize,
    at: impl Fn(P, usize) -> P,
    u8_at: impl Fn(P, usize) -> Option<u8>,
    u32_at: impl Fn(P, usize) -> Option<u32>,
    image: impl Fn(P) -> Option<usize>,
) -> Option<Vec<MaterialTextureBinding>> {
    let mut textures = Vec::with_capacity(count);
    if let Some(table) = table {
        for i in 0..count {
            let texture = at(table, i * stride);
            let semantic = u8_at(texture, 7)?;
            textures.push(MaterialTextureBinding {
                name_hash: u32_at(texture, 0)?,
                name_start: u8_at(texture, 4)?,
                name_end: u8_at(texture, 5)?,
                sampler_state: u8_at(texture, 6)?,
                semantic,
                image: (semantic != 11).then(|| image(texture)).flatten(),
            });
        }
    }
    Some(textures)
}

pub struct CapturedPassHeader {
    pub pass_index: u8,
    pub links: [MaterialLinkAddress; 3],
    pub argument_counts: [u8; 2],
    pub sampler_flags: [u8; 2],
    pub arguments_truncated: bool,
}
pub fn capture_material_pass(
    catalog: &mut MaterialCatalog,
    header: CapturedPassHeader,
    authored: impl ExactSizeIterator<Item = ([u8; 8], [u32; 4], bool)>,
    decode: impl FnMut([u8; 8], [u32; 4], bool) -> Option<OwnedShaderArgument>,
    mut leftover: impl FnMut(&mut MaterialCatalog, [u8; 8]),
) -> OwnedMaterialPass {
    let (arguments, [per_prim_arg_count, per_obj_arg_count, stable_arg_count]) =
        capture_pass_arguments(
            authored,
            header.argument_counts[0],
            header.argument_counts[1],
            decode,
            |raw| leftover(catalog, raw),
        );
    let [vertex_decl_slot, vertex_shader_slot, pixel_shader_slot] = header.links;
    OwnedMaterialPass {
        pass_index: header.pass_index,
        vertex_decl_identity: vertex_decl_slot.into(),
        vertex_decl: catalog
            .links()
            .resolve(LinkKind::VertexDecl, vertex_decl_slot),
        vertex_shader: capture_shader_ref(catalog, LinkKind::VertexShader, vertex_shader_slot),
        pixel_shader: capture_shader_ref(catalog, LinkKind::PixelShader, pixel_shader_slot),
        per_prim_arg_count,
        per_obj_arg_count,
        stable_arg_count,
        custom_sampler_flags: header.sampler_flags[0],
        t5_custom_sampler_flags: header.sampler_flags[1],
        arguments,
        arguments_truncated: header.arguments_truncated,
    }
}
pub fn capture_technique_slots(
    catalog: &mut MaterialCatalog,
    slots_bits: u64,
    scanned_bits: u64,
    flags: &[u16],
    body: impl Fn(usize) -> Option<MaterialLinkAddress>,
    mut passes: impl FnMut(&mut MaterialCatalog, usize) -> Vec<OwnedMaterialPass>,
) -> Vec<Option<OwnedTechnique>> {
    let mut slots = Vec::with_capacity(asset_iw4::size::TECHNIQUE_SLOT_COUNT);
    for (slot, &flags) in flags[..asset_iw4::size::TECHNIQUE_SLOT_COUNT]
        .iter()
        .enumerate()
    {
        if slots_bits & (1u64 << slot) == 0 {
            slots.push(None);
            continue;
        }
        let passes = passes(catalog, slot);
        slots.push(capture_technique_slot(
            catalog,
            scanned_bits & (1u64 << slot) != 0,
            flags,
            body(slot),
            passes,
        ));
    }
    slots
}

pub fn bind_captured_material(
    catalog: &mut MaterialCatalog,
    map: LinkKind,
    slot: MaterialLinkAddress,
    insert_slot: Option<MaterialLinkAddress>,
    index: Option<usize>,
) {
    let Some(index) = index else {
        catalog.note_capture_gap();
        return;
    };
    catalog.links_mut().bind_direct(map, slot, index);
    if let Some(insert_slot) = insert_slot {
        catalog.links_mut().bind_direct(map, insert_slot, index);
    }
}

pub fn bind_captured_material_alias(
    catalog: &mut MaterialCatalog,
    map: LinkKind,
    slot: MaterialLinkAddress,
    target: MaterialLinkAddress,
) {
    if matches!(map, LinkKind::Techset) {
        let selection = catalog
            .links()
            .resolve(LinkKind::Techset, target)
            .and_then(|index| catalog.technique_set_facts().get(index).cloned());
        catalog.links_mut().select_techset(selection);
    }
    catalog.links_mut().bind_alias(map, slot, target);
}

pub fn technique_set_edge<S: asset_core::IndexSpace>(
    name: &crate::AssetRef,
) -> crate::AssetEdge<S> {
    if name.is_empty() {
        crate::AssetEdge::Absent
    } else {
        crate::AssetEdge::Unresolved(crate::AssetEdgeReason::CatalogMiss)
    }
}

pub fn remap_owned_shader_argument(
    argument: OwnedShaderArgument,
    remap_const: impl FnOnce(u16) -> Option<u16>,
    remap_sampler: impl FnOnce(u16, u32) -> Option<OwnedShaderArgument>,
) -> Option<OwnedShaderArgument> {
    match argument {
        OwnedShaderArgument::CodeVertexConstant {
            destination,
            index,
            first_row,
            row_count,
        } => remap_const(index).map(|index| OwnedShaderArgument::CodeVertexConstant {
            destination,
            index,
            first_row,
            row_count,
        }),
        OwnedShaderArgument::CodePixelConstant {
            destination,
            index,
            first_row,
            row_count,
        } => remap_const(index).map(|index| OwnedShaderArgument::CodePixelConstant {
            destination,
            index,
            first_row,
            row_count,
        }),
        OwnedShaderArgument::CodePixelSampler { destination, index } => {
            remap_sampler(destination, index)
        }
        other => Some(other),
    }
}

pub fn capture_native_shader<P: Copy>(
    catalog: &mut MaterialCatalog,
    name: crate::AssetRef,
    kind: fastfile_iw4::AssetType,
    program: Option<P>,
    program_words: usize,
    read_u32: impl Fn(P, usize) -> Option<u32>,
) -> Option<usize> {
    let bytes = capture_shader_program(catalog.shell_metadata(), program, program_words, read_u32)?;
    Some(catalog.take_shader_slot(AuthoredShader {
        namespace: catalog.capture_ns(),
        name,
        kind,
        program: std::sync::Arc::new(bytes),
    }))
}

pub fn capture_native_vertex_decl(
    catalog: &mut MaterialCatalog,
    layout: crate::runtime::VertexLayout,
    name: crate::AssetRef,
    stream_count: u8,
    has_optional_source: u8,
    routing: &[[u8; 2]],
) -> usize {
    catalog.take_vertex_decl_slot(AuthoredVertexDecl {
        layout,
        name,
        stream_count,
        has_optional_source,
        routing: capture_vertex_routing(routing),
    })
}

pub fn capture_native_technique_set(
    catalog: &mut MaterialCatalog,
    label: &str,
    name: crate::AssetRef,
    has_source_techniques: bool,
    world_vert_format: u8,
    truncated: Option<(u16, u16)>,
    fallback_table: Option<TechniqueTable>,
) -> usize {
    if let Some((rows_truncated, arguments_truncated)) = truncated
        && (rows_truncated != 0 || arguments_truncated != 0)
    {
        diag::warn!(
            Zone,
            "{label} technique graph truncated for {name}: rows_truncated={rows_truncated} arguments_truncated={arguments_truncated}"
        );
    }
    catalog.take_techset_slot(TechniqueSetFacts {
        namespace: catalog.capture_ns(),
        name,
        zone: catalog.capture_zone(),
        table: None,
        has_source_techniques,
        fallback_table,
        world_vert_format,
    })
}

#[macro_export]
macro_rules! capture_native_technique_graph {
    (
        catalog: $catalog:expr,
        geometry: $geometry:expr,
        graph: $graph:expr,
        link_address: $link_address:ident,
        slots_bits: $slots_bits:expr,
        scanned_bits: $scanned_bits:expr,
        pass_count_by_slot: $pass_count_by_slot:expr,
        flags_by_slot: $flags_by_slot:expr,
        body_slot: |$bs:ident| $body_slot:expr,
        row_matches: |$row_m:ident, $slot_m:ident| $row_matches:expr,
        sampler_flags: |$row_sf:ident| $sampler_flags:expr,
        decode_arg: $decode_arg:expr,
        leftover_arg: |$cat_l:ident, $raw_l:ident| $leftover_arg:expr
    ) => {{
        let slots_bits = $slots_bits;
        let scanned_bits = $scanned_bits;
        let flags_by_slot = $flags_by_slot;
        let slots = $crate::capture_technique_slots(
            $catalog,
            slots_bits,
            scanned_bits,
            &flags_by_slot,
            |$bs| {
                ($body_slot)
                    .and_then(|s| $geometry.technique_body_by_slot.get(s).copied().flatten())
                    .map($link_address)
            },
            |catalog, $slot_m| {
                $graph
                    .iter_rows()
                    .filter(|$row_m| $row_matches)
                    .map(|$row_sf| {
                        $crate::capture_material_pass(
                            catalog,
                            $crate::CapturedPassHeader {
                                pass_index: $row_sf.pass_index,
                                links: [
                                    $link_address($row_sf.vertex_decl_slot),
                                    $link_address($row_sf.vertex_shader_slot),
                                    $link_address($row_sf.pixel_shader_slot),
                                ],
                                argument_counts: [
                                    $row_sf.per_prim_arg_count,
                                    $row_sf.per_obj_arg_count,
                                ],
                                sampler_flags: $sampler_flags,
                                arguments_truncated: $row_sf.arguments_truncated,
                            },
                            $graph
                                .arguments_for($row_sf)
                                .iter()
                                .map(|arg| (arg.raw, arg.literal_words, arg.literal_present)),
                            $decode_arg,
                            |$cat_l, $raw_l| $leftover_arg,
                        )
                    })
                    .collect()
            },
        );
        $crate::captured_technique_table(
            slots_bits,
            scanned_bits,
            $geometry.technique0_flags,
            $geometry.max_pass_count,
            $pass_count_by_slot,
            slots,
            $graph.rows_truncated,
            $graph.arguments_truncated,
        )
    }};
}
