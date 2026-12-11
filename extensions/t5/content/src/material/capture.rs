use crate::material::{t5_code_remap as code_remap, t5_tech_map as tech_map};
use asset_material::material_catalog::{
    LinkKind, decode_reference_shader_argument as owned_shader_argument,
    read_material_state_bits as read_state_bits,
};
use asset_material::*;
use ext_t5_fastfile::{AssetType as T5, NestedShaderKind, Ptr, ZoneStream};
use fastfile_iw4::AssetType;

pub trait NativeMaterialCatalog {
    fn t5_loaded(&mut self, s: &ZoneStream<'_>, ty: T5, slot: Ptr, insert_slot: Option<Ptr>);
    fn t5_alias(&mut self, ty: T5, slot: Ptr, target: Ptr);
    fn t5_nested_shader(&mut self, s: &ZoneStream<'_>, kind: NestedShaderKind, slot: Ptr);
    fn t5_nested_shader_alias(&mut self, kind: NestedShaderKind, slot: Ptr, target: Ptr);
    fn t5_nested_vertex_decl(&mut self, s: &ZoneStream<'_>, slot: Ptr);
    fn t5_nested_vertex_decl_alias(&mut self, slot: Ptr, target: Ptr);
}

impl NativeMaterialCatalog for MaterialCatalog {
    fn t5_loaded(&mut self, s: &ZoneStream<'_>, ty: T5, slot: Ptr, insert_slot: Option<Ptr>) {
        let (map, index) = match ty {
            T5::Image => (
                LinkKind::Image,
                s.latest_image().and_then(|g| {
                    self.capture_native_image(
                        g,
                        |p| s.cstr(p).ok(),
                        |o, l| s.source_slice(o, l).ok(),
                    )
                }),
            ),
            T5::Material => (LinkKind::Material, capture_material(self, s)),
            T5::TechniqueSet => (LinkKind::Techset, capture_technique_set(self, s)),
            _ => return,
        };
        bind_captured_material(
            self,
            map,
            link_address(slot),
            insert_slot.map(link_address),
            index,
        );
    }

    fn t5_alias(&mut self, ty: T5, slot: Ptr, target: Ptr) {
        let map = match ty {
            T5::Image => LinkKind::Image,
            T5::Material => LinkKind::Material,
            T5::TechniqueSet => LinkKind::Techset,
            _ => return,
        };
        bind_captured_material_alias(self, map, link_address(slot), link_address(target));
    }

    fn t5_nested_shader(&mut self, s: &ZoneStream<'_>, kind: NestedShaderKind, slot: Ptr) {
        let (asset_kind, link_kind) = match kind {
            NestedShaderKind::Vertex => (AssetType::VertexShader, LinkKind::VertexShader),
            NestedShaderKind::Pixel => (AssetType::PixelShader, LinkKind::PixelShader),
        };
        let index = capture_shader(self, s, asset_kind);
        let header = s.latest_shader().and_then(|g| g.header).map(link_address);
        bind_captured_material(self, link_kind, link_address(slot), header, index);
    }

    fn t5_nested_shader_alias(&mut self, kind: NestedShaderKind, slot: Ptr, target: Ptr) {
        let links = match kind {
            NestedShaderKind::Vertex => LinkKind::VertexShader,
            NestedShaderKind::Pixel => LinkKind::PixelShader,
        };
        self.links_mut()
            .bind_alias(links, link_address(slot), link_address(target));
    }

    fn t5_nested_vertex_decl(&mut self, s: &ZoneStream<'_>, slot: Ptr) {
        let index = capture_vertex_decl(self, s);
        let header = s
            .latest_vertex_decl()
            .and_then(|g| g.header)
            .map(link_address);
        bind_captured_material(
            self,
            LinkKind::VertexDecl,
            link_address(slot),
            header,
            index,
        );
    }

    fn t5_nested_vertex_decl_alias(&mut self, slot: Ptr, target: Ptr) {
        self.links_mut().bind_alias(
            LinkKind::VertexDecl,
            link_address(slot),
            link_address(target),
        );
    }
}

fn capture_material(catalog: &mut MaterialCatalog, s: &ZoneStream<'_>) -> Option<usize> {
    let geometry = s.latest_material()?;
    let name = geometry
        .name
        .and_then(|p| s.cstr(p).ok())
        .map(AssetRef::decode)?;
    if name.is_reference() {
        let namespace = catalog.capture_ns();
        return catalog.materials.iter().position(|material| {
            material.namespace == namespace
                && material.name.is_real()
                && material.name.same_name(&name)
        });
    }
    let technique_set = catalog.links_mut().take_techset()?;
    let textures = capture_material_textures(
        geometry.textures,
        geometry.texture_count,
        16,
        |p, o| p.at(o),
        |p, o| s.u8_at(p, o).ok(),
        |p, o| s.u32_at(p, o).ok(),
        |p| {
            catalog
                .links()
                .resolve(LinkKind::Image, link_address(p.at(12)))
        },
    )?;
    let constants = capture_material_constants(
        geometry.constants,
        geometry.constant_count,
        |p, o| p.at(o),
        |p, o| s.u8_at(p, o).ok(),
        |p, o| s.u32_at(p, o).ok(),
        |p, o| s.f32_at(p, o).ok(),
    )?;
    Some(
        catalog.take_material_slot(AuthoredMaterial {
            name,
            namespace: catalog.capture_ns(),
            technique_set_edge: technique_set_edge(&technique_set.name),
            technique_set: technique_set.name,
            draw_surf: geometry.draw_surf,
            sort_key: geometry.sort_key,
            info_game_flags: geometry.info_game_flags,
            texture_atlas: Some(geometry.texture_atlas),
            surface_type_bits: Some(geometry.surface_type_bits),
            layered_surface_types: Some(geometry.layered_surface_types),
            state_flags: geometry.state_flags,
            camera_region: geometry.camera_region,
            state_bits: t5_colour_keeps_prepass_depth(
                geometry.state_bits_entry.as_ref(),
                read_state_bits(
                    |offset| s.u32_at(geometry.state_bits?, offset).ok(),
                    geometry.state_bits_count,
                ),
            ),
            state_bits_entry: geometry
                .state_bits_entry
                .as_ref()
                .map(tech_map::remap_native_state_bits_entry),
            native_state_bits_entry: geometry.state_bits_entry.map(|e| e.to_vec()),
            technique_table: None,
            route: None,
            textures,
            constants,
            zone: catalog.capture_zone(),
        }),
    )
}

fn capture_technique_set(catalog: &mut MaterialCatalog, s: &ZoneStream<'_>) -> Option<usize> {
    let geometry = s.latest_technique_set()?;
    let name = geometry
        .name
        .and_then(|p| s.cstr(p).ok())
        .map(AssetRef::decode)
        .unwrap_or_else(|| AssetRef::Real(String::new()));
    let has_source_techniques = ext_t5_fastfile::occupancy_any(&geometry.technique_slots);
    let graph = s.latest_technique_graph();
    let fallback = graph.and_then(|graph| {
        has_source_techniques.then(|| {
            asset_material::capture_native_technique_graph! {
                catalog: catalog,
                geometry: geometry,
                graph: graph,
                link_address: link_address,
                slots_bits: tech_map::remap_occupancy_bits(&geometry.technique_slots),
                scanned_bits: tech_map::remap_occupancy_bits(&geometry.technique_slots_scanned),
                pass_count_by_slot: tech_map::remap_pass_count_by_slot(&geometry.pass_count_by_slot),
                flags_by_slot: tech_map::remap_technique_flags_by_slot(&geometry.technique_flags_by_slot),
                body_slot: |slot| tech_map::iw4_slot_to_t5(slot),
                row_matches: |row, slot| tech_map::iw4_slot_to_t5(slot) == Some(usize::from(row.tech_slot)),
                sampler_flags: |row| [
                    code_remap::remap_t5_custom_sampler_flags(row.custom_sampler_flags),
                    row.custom_sampler_flags,
                ],
                decode_arg: take_t5_pass_argument,
                leftover_arg: |catalog, raw| {
                    let dest = u16::from_le_bytes([raw[2], raw[3]]);
                    let index = u16::from_le_bytes([raw[4], raw[5]]);
                    let name = code_remap::t5_code_const_name(index).unwrap_or("?");
                    catalog.note_argument_gap(asset_core::FamilyId::new("t5"), format!("d{dest}i{index}:{name}"));
                }
            }
        })
    });
    Some(capture_native_technique_set(
        catalog,
        "T5",
        name,
        has_source_techniques,
        geometry.world_vert_format,
        graph.map(|g| (g.rows_truncated, g.arguments_truncated)),
        fallback,
    ))
}

fn capture_shader(
    catalog: &mut MaterialCatalog,
    s: &ZoneStream<'_>,
    kind: AssetType,
) -> Option<usize> {
    let geometry = s.latest_shader()?;
    let name = geometry
        .name
        .and_then(|p| s.cstr(p).ok())
        .map(AssetRef::decode)
        .unwrap_or_else(|| AssetRef::Real(String::new()));
    capture_native_shader(
        catalog,
        name,
        kind,
        geometry.program,
        geometry.program_words,
        |p, o| s.u32_at(p, o).ok(),
    )
}

fn capture_vertex_decl(catalog: &mut MaterialCatalog, s: &ZoneStream<'_>) -> Option<usize> {
    let geometry = s.latest_vertex_decl()?;
    Some(capture_native_vertex_decl(
        catalog,
        crate::material::vertex_layout::LAYOUT,
        AssetRef::default(),
        geometry.stream_count,
        geometry.has_optional_source,
        &geometry.routing,
    ))
}

fn t5_colour_keeps_prepass_depth(
    entry: Option<&[u8; ext_t5_fastfile::TECHNIQUE_SLOT_COUNT]>,
    mut table: Vec<[u32; 2]>,
) -> Vec<[u32; 2]> {
    let prepass_writes_depth = entry
        .map(|entry| usize::from(entry[0]))
        .and_then(|row| table.get(row))
        .is_some_and(|bits| bits[1] & asset_iw4::GFXS1_DEPTHWRITE != 0);
    if !prepass_writes_depth {
        return table;
    }
    for bits in &mut table {
        let unblended = matches!(
            asset_material::MaterialDrawMode::from_state_bits(*bits),
            asset_material::MaterialDrawMode::Opaque
                | asset_material::MaterialDrawMode::AlphaTest { .. }
        );
        if unblended && bits[1] & asset_iw4::GFXS1_DEPTHTEST_DISABLE == 0 {
            bits[1] |= asset_iw4::GFXS1_DEPTHWRITE;
        }
    }
    table
}

fn link_address(pointer: Ptr) -> MaterialLinkAddress {
    MaterialLinkAddress::new(
        pointer.block,
        pointer.offset,
        ext_t5_fastfile::block_is_aliasable(pointer.block),
    )
}

fn take_t5_pass_argument(
    raw: [u8; 8],
    literal_words: [u32; 4],
    literal_present: bool,
) -> Option<OwnedShaderArgument> {
    let argument_type = u16::from_le_bytes([raw[0], raw[1]]);
    remap_owned_shader_argument(
        owned_shader_argument(argument_type, raw, literal_words, literal_present),
        code_remap::remap_t5_code_const_source,
        |destination, index| {
            if (0x1d..=0x20).contains(&index) {
                Some(OwnedShaderArgument::MaterialPixelSampler {
                    destination,
                    name_hash: code_remap::terrain_scorch_binding_hash((index - 0x1d) as usize),
                })
            } else {
                code_remap::remap_code_texture_index(index)
                    .map(|index| OwnedShaderArgument::CodePixelSampler { destination, index })
            }
        },
    )
}
