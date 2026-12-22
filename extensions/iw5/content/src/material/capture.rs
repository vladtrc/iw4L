use crate::material::iw5_tech_map as tech_map;
use asset_material::material_catalog::{
    LinkKind, decode_reference_shader_argument as owned_shader_argument,
    read_material_state_bits as read_state_bits,
};
use asset_material::*;
use ext_iw5_fastfile::{AssetType as Iw5, Ptr, ZoneStream};
use fastfile_iw4::AssetType;

pub trait NativeMaterialCatalog {
    fn iw5_loaded(&mut self, s: &ZoneStream<'_>, ty: Iw5, slot: Ptr, insert_slot: Option<Ptr>);
    fn iw5_alias(&mut self, ty: Iw5, slot: Ptr, target: Ptr);
}

impl NativeMaterialCatalog for MaterialCatalog {
    fn iw5_loaded(&mut self, s: &ZoneStream<'_>, ty: Iw5, slot: Ptr, insert_slot: Option<Ptr>) {
        let (map, index) = match ty {
            Iw5::Image => (
                LinkKind::Image,
                s.latest_image().and_then(|g| {
                    self.capture_native_image(
                        g,
                        |p| s.cstr(p).ok(),
                        |o, l| s.source_slice(o, l).ok(),
                    )
                }),
            ),
            Iw5::Material => (LinkKind::Material, capture_material(self, s)),
            Iw5::TechniqueSet => (LinkKind::Techset, capture_technique_set(self, s)),
            Iw5::VertexDecl => (LinkKind::VertexDecl, capture_vertex_decl(self, s)),
            Iw5::VertexShader => (
                LinkKind::VertexShader,
                capture_shader(self, s, AssetType::VertexShader),
            ),
            Iw5::PixelShader => (
                LinkKind::PixelShader,
                capture_shader(self, s, AssetType::PixelShader),
            ),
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

    fn iw5_alias(&mut self, ty: Iw5, slot: Ptr, target: Ptr) {
        let map = match ty {
            Iw5::Image => LinkKind::Image,
            Iw5::Material => LinkKind::Material,
            Iw5::TechniqueSet => LinkKind::Techset,
            Iw5::VertexDecl => LinkKind::VertexDecl,
            Iw5::VertexShader => LinkKind::VertexShader,
            Iw5::PixelShader => LinkKind::PixelShader,
            _ => return,
        };
        bind_captured_material_alias(self, map, link_address(slot), link_address(target));
    }
}

fn capture_material(catalog: &mut MaterialCatalog, s: &ZoneStream<'_>) -> Option<usize> {
    let geometry = s.latest_material()?;
    let name = geometry
        .name
        .and_then(|p| s.cstr(p).ok())
        .map(AssetRef::decode)?;
    let Some(technique_set) = catalog.links_mut().take_techset() else {
        if !name.is_reference() {
            return None;
        }
        let ns = catalog.capture_ns();
        return catalog
            .materials
            .iter()
            .position(|m| m.namespace == ns && m.name.is_real() && m.name.same_name(&name));
    };
    let textures = capture_material_textures(
        geometry.textures,
        geometry.texture_count,
        s.layout(ext_iw5_fastfile::size::MATERIAL_TEXTURE_DEF, 16),
        |p, o| p.at(o),
        |p, o| s.u8_at(p, o).ok(),
        |p, o| s.u32_at(p, o).ok(),
        |p| {
            catalog.links().resolve(
                LinkKind::Image,
                link_address(p.at(ext_iw5_fastfile::size::MATERIAL_TEXTURE_DEF_U_OFF)),
            )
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
    let header = geometry.header?;
    let info_game_flags = s.u8_at(header, s.layout(4, 8)).ok()?;
    let counts = s.layout(ext_iw5_fastfile::size::MATERIAL_TEXTURE_COUNT_OFF, 86);
    let state_flags = s.u8_at(header, counts + 3).ok()?;
    let camera_region = s.u8_at(header, counts + 4).ok()?;
    let native_state_bits_entry = geometry.state_bits_entry;
    Some(
        catalog.take_material_slot(AuthoredMaterial {
            name,
            namespace: catalog.capture_ns(),
            technique_set_edge: technique_set_edge(&technique_set.name),
            technique_set: technique_set.name,
            draw_surf: geometry.draw_surf,
            sort_key: geometry.sort_key,
            info_game_flags,
            texture_atlas: None,
            surface_type_bits: None,
            layered_surface_types: None,
            state_flags,
            camera_region,
            state_bits: read_state_bits(
                |offset| s.u32_at(geometry.state_bits?, offset).ok(),
                geometry.state_bits_count,
            ),
            state_bits_entry: native_state_bits_entry
                .as_ref()
                .map(tech_map::remap_state_bits_entry),
            native_state_bits_entry: native_state_bits_entry.map(|e| e.to_vec()),
            technique_table: technique_set.table.as_ref().map(Into::into),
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
    let graph = s.latest_technique_graph();
    let fallback = graph.and_then(|graph| {
        (geometry.occupancy != 0).then(|| {
            asset_material::capture_native_technique_graph! {
                catalog: catalog,
                geometry: geometry,
                graph: graph,
                link_address: link_address,
                slots_bits: tech_map::remap_occupancy_bits(geometry.occupancy),
                scanned_bits: tech_map::remap_occupancy_bits(geometry.occupancy_scanned),
                pass_count_by_slot: tech_map::remap_pass_count_by_slot(&geometry.pass_count_by_slot),
                flags_by_slot: tech_map::remap_technique_flags_by_slot(&geometry.technique_flags_by_slot),
                body_slot: |slot| tech_map::iw4_slot_to_iw5(slot),
                row_matches: |row, slot| tech_map::iw5_slot_to_iw4(usize::from(row.tech_slot)) == Some(slot),
                sampler_flags: |row| [row.custom_sampler_flags, 0],
                decode_arg: take_iw5_pass_argument,
                leftover_arg: |catalog, raw| {
                    let iw5_type = u16::from_le_bytes([raw[0], raw[1]]);
                    let index = u16::from_le_bytes([raw[4], raw[5]]);
                    catalog.note_argument_gap(asset_core::FamilyId::new("iw5"), format!("t{iw5_type}i{index}"));
                }
            }
        })
    });
    Some(capture_native_technique_set(
        catalog,
        "IW5",
        name,
        false,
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
        .map(AssetRef::decode)?;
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
    let name = geometry
        .name
        .and_then(|p| s.cstr(p).ok())
        .map(AssetRef::decode)
        .unwrap_or_else(|| AssetRef::Real(String::new()));
    Some(capture_native_vertex_decl(
        catalog,
        asset_material::runtime::IW4_VERTEX_LAYOUT,
        name,
        geometry.stream_count,
        geometry.has_optional_source,
        &geometry.routing,
    ))
}

fn take_iw5_pass_argument(
    raw: [u8; 8],
    literal_words: [u32; 4],
    literal_present: bool,
) -> Option<OwnedShaderArgument> {
    let argument_type = tech_map::remap_shader_arg_type(u16::from_le_bytes([raw[0], raw[1]]))?;
    remap_owned_shader_argument(
        owned_shader_argument(argument_type, raw, literal_words, literal_present),
        |iw5| {
            tech_map::remap_code_const_index(iw5).or_else(|| tech_map::leftover_iw5_code_bank(iw5))
        },
        |destination, index| {
            tech_map::remap_code_texture_index(index)
                .map(|index| OwnedShaderArgument::CodePixelSampler { destination, index })
        },
    )
}

fn link_address(pointer: Ptr) -> MaterialLinkAddress {
    MaterialLinkAddress::new(
        pointer.block,
        pointer.offset,
        ext_iw5_fastfile::block_is_aliasable(pointer.block),
    )
}
