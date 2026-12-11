use super::models::NativeMapXModelCatalog;
use super::tables::is_cac_table;
use crate::material::capture::NativeMaterialCatalog;
use crate::model::catalogues::{BodyMeshBuildCapture, FpvMeshBuildCapture};
use crate::weapons::weapon_catalog::NativeWeaponCapture;
use asset_anim::XAnimBuild;
use asset_game::{FxCatalog, ImpactFxCatalog, WeaponCatalog};
use asset_material::MaterialCatalog;
use asset_model::BodyMeshBuild;
use asset_model::{FpvMeshBuild, WorldWeaponBuild};
use asset_transport::StageHandle;
use assets::MapXModelCatalog;
use assets::ScriptSources;
use std::collections::{BTreeMap, HashMap};

#[derive(Default)]
pub struct CommonWalkSink {
    pub shell_only: bool,
    pub shell_startup: bool,
    pub shell_anims: assets::ShellAnimationNames,
    pub character_models: Option<std::collections::BTreeSet<String>>,
    pub character_bodies: BodyMeshBuild,
    pub scripts: ScriptSources,
    pub scene_models: asset_world::MapXModelSceneCatalog,
    pub walked: usize,
    pub stage: Option<StageHandle>,
    pub materials: MaterialCatalog,
    pub weapons: WeaponCatalog,
    pub fpv_meshes: FpvMeshBuild,
    pub world_weapons: WorldWeaponBuild,
    pub projectile_meshes: asset_model::ProjectileMeshBuild,
    pub xanims: XAnimBuild,
    pub player_anim_sources: asset_anim::PlayerAnimSources,
    pub fx: FxCatalog,
    pub fx_models: asset_game::FxModelCatalog,
    pub impact_fx: ImpactFxCatalog,
    pub tracers: asset_game::TracerCatalog,
    strings_t5: ext_t5_fastfile::ScriptStrings,
    xmodel_names_t5: HashMap<ext_t5_fastfile::Ptr, ext_t5_fastfile::Ptr>,
    material_names_t5: HashMap<ext_t5_fastfile::Ptr, ext_t5_fastfile::Ptr>,
    pub teamsets: HashMap<String, asset_game::MapTeamSettings>,
    pub stats_tables: BTreeMap<String, asset_game::CapturedStringTable>,
    pub sound: Option<asset_audio::ZoneSoundCapture>,
}

#[derive(Default)]
pub struct MaterialPopulationSink {
    pub walked: usize,
    pub stage: Option<StageHandle>,
    pub materials: MaterialCatalog,

    pub stats_tables: BTreeMap<String, asset_game::CapturedStringTable>,
    pub scripts: ScriptSources,

    pub sound: Option<asset_audio::ZoneSoundCapture>,
}

impl CommonWalkSink {
    assets::lane_sink_progress!();
    assets::lane_capture_scope!(common);

    fn keep_stats_table(&mut self, table: asset_game::CapturedStringTable) {
        if is_cac_table(&table.name) {
            assets::shared_sink::keep_stats_table(&mut self.stats_tables, Some(table));
        }
    }
}

impl MaterialPopulationSink {
    assets::lane_sink_progress!();
    assets::lane_capture_scope!(zone: [materials], ns: [materials]);
}

impl ext_t5_fastfile::AssetSink for CommonWalkSink {
    fn set_script_strings(&mut self, strings: ext_t5_fastfile::ScriptStrings) {
        self.strings_t5 = strings;
    }

    fn load_asset(
        &mut self,
        s: &mut ext_t5_fastfile::ZoneStream<'_>,
        _index: usize,
        ty: ext_t5_fastfile::AssetType,
        slot: ext_t5_fastfile::Ptr,
    ) -> ext_t5_fastfile::Result<()> {
        let loaded = ext_t5_fastfile::load_asset_at_observed(s, ty, slot, self)?;
        if !self.shell_startup
            && self.character_models.is_none()
            && loaded
            && ty == ext_t5_fastfile::AssetType::Weapon
        {
            self.weapons.capture_t5(s, &self.strings_t5);
        }
        self.asset_walked();
        Ok(())
    }
}

macro_rules! t5_nested_material_links {
    () => {
        fn nested_shader(
            &mut self,
            s: &ext_t5_fastfile::ZoneStream<'_>,
            kind: ext_t5_fastfile::NestedShaderKind,
            slot: ext_t5_fastfile::Ptr,
        ) -> ext_t5_fastfile::Result<()> {
            self.materials.t5_nested_shader(s, kind, slot);
            Ok(())
        }

        fn nested_shader_alias(
            &mut self,
            kind: ext_t5_fastfile::NestedShaderKind,
            slot: ext_t5_fastfile::Ptr,
            target: ext_t5_fastfile::Ptr,
        ) -> ext_t5_fastfile::Result<()> {
            self.materials.t5_nested_shader_alias(kind, slot, target);
            Ok(())
        }

        fn nested_vertex_decl(
            &mut self,
            s: &ext_t5_fastfile::ZoneStream<'_>,
            slot: ext_t5_fastfile::Ptr,
        ) -> ext_t5_fastfile::Result<()> {
            self.materials.t5_nested_vertex_decl(s, slot);
            Ok(())
        }

        fn nested_vertex_decl_alias(
            &mut self,
            slot: ext_t5_fastfile::Ptr,
            target: ext_t5_fastfile::Ptr,
        ) -> ext_t5_fastfile::Result<()> {
            self.materials.t5_nested_vertex_decl_alias(slot, target);
            Ok(())
        }
    };
}

impl ext_t5_fastfile::AssetLinkSink for CommonWalkSink {
    fn capture_impact_fx(
        &mut self,
        s: &ext_t5_fastfile::ZoneStream<'_>,
        name: ext_t5_fastfile::Ptr,
        entries: ext_t5_fastfile::Ptr,
    ) -> ext_t5_fastfile::Result<()> {
        if self.shell_only {
            return Ok(());
        }
        crate::presentation::impact_fx::capture(&mut self.impact_fx, s, name, entries, &self.fx)
    }

    fn loaded(
        &mut self,
        stream: &ext_t5_fastfile::ZoneStream<'_>,
        ty: ext_t5_fastfile::AssetType,
        slot: ext_t5_fastfile::Ptr,
        insert_slot: Option<ext_t5_fastfile::Ptr>,
    ) -> ext_t5_fastfile::Result<()> {
        self.materials.t5_loaded(stream, ty, slot, insert_slot);
        if let Some(names) = &self.character_models {
            if ty == ext_t5_fastfile::AssetType::XModel
                && let Some(geometry) = stream.latest_xmodel()
                && let Some(name) = geometry.name.and_then(|p| stream.cstr(p).ok())
                && names.contains(name)
                && let Some(skel) = crate::model::capture::capture_xmodel_skel_t5(
                    stream,
                    &self.strings_t5,
                    geometry,
                    &self.materials,
                )
            {
                self.character_bodies
                    .insert_captured(skel, Some(&self.materials));
            }
            return Ok(());
        }

        if !self.shell_only && ty == ext_t5_fastfile::AssetType::Fx {
            self.fx
                .note_loaded(link_address(slot), insert_slot.map(link_address));
        }
        if !self.shell_startup
            && ty == ext_t5_fastfile::AssetType::XModel
            && let Some(geometry) = stream.latest_xmodel()
            && let Some(name) = geometry.name.and_then(|p| stream.cstr(p).ok())
        {
            let asset = crate::model::capture::capture_xmodel_skel_t5(
                stream,
                &self.strings_t5,
                geometry,
                &self.materials,
            )
            .map(|skel| {
                let skel = std::sync::Arc::new(skel);
                let ns = crate::ID;
                self.fpv_meshes
                    .capture_shared(Some(ns), &skel, &self.materials);
                self.world_weapons
                    .capture_shared(Some(ns), &skel, &self.materials);
                self.projectile_meshes
                    .capture_shared(ns, &skel, &self.materials);
                asset_world::MapXModelSceneAsset::Captured {
                    family: crate::ID,
                    skel,
                }
            })
            .unwrap_or(asset_world::MapXModelSceneAsset::Unavailable {
                reason: "T5 common XModel skeleton capture failed".to_owned(),
            });
            if !self.shell_only {
                self.scene_models
                    .insert(asset_world::MapXModelAssetKey(name.to_owned()), asset);
            }
        }
        Ok(())
    }

    fn alias(
        &mut self,
        ty: ext_t5_fastfile::AssetType,
        slot: ext_t5_fastfile::Ptr,
        target: ext_t5_fastfile::Ptr,
    ) -> ext_t5_fastfile::Result<()> {
        self.materials.t5_alias(ty, slot, target);
        if !self.shell_only && ty == ext_t5_fastfile::AssetType::Fx {
            self.fx.note_alias(link_address(slot), link_address(target));
        }
        if ty == ext_t5_fastfile::AssetType::Material {
            assets::shared_sink::alias_name(&mut self.material_names_t5, slot, target, true);
        }
        if ty == ext_t5_fastfile::AssetType::XModel {
            assets::shared_sink::alias_name(&mut self.xmodel_names_t5, slot, target, false);
        }
        Ok(())
    }

    assets::lane_name_callbacks!(
        ext_t5_fastfile::Ptr,
        material_names_t5,
        remember_material_name,
        material_name_ptr
    );

    assets::lane_name_callbacks!(
        ext_t5_fastfile::Ptr,
        xmodel_names_t5,
        remember_xmodel_name,
        xmodel_name_ptr
    );

    assets::lane_shell_xanim!(ext_t5_fastfile, strings_t5);

    fn capture_fx(
        &mut self,
        s: &ext_t5_fastfile::ZoneStream<'_>,
        geometry: ext_t5_fastfile::FxEffectDefGeometry,
    ) -> ext_t5_fastfile::Result<()> {
        if self.shell_only {
            return Ok(());
        }
        crate::presentation::fx_catalog::capture(
            &mut self.fx,
            s,
            geometry,
            &self.materials,
            &|slot| {
                let name = self.material_names_t5.get(&slot).copied().or_else(|| {
                    let ext_t5_fastfile::ZonePtr::Offset(target) = s.ptr_at(slot, 0).ok()? else {
                        return None;
                    };
                    self.material_names_t5
                        .get(&s.resolve_alias(target))
                        .copied()
                })?;
                s.cstr(s.resolve_alias(name)).ok().map(str::to_owned)
            },
        );
        Ok(())
    }

    t5_nested_material_links!();

    fn capture_raw_file(
        &mut self,
        name: &str,
        data: &[u8],
        zlib_compressed: bool,
    ) -> ext_t5_fastfile::Result<()> {
        if self.shell_only {
            return Ok(());
        }
        assets::shared_sink::capture_sound_raw_file(&mut self.sound, name, data, zlib_compressed);
        if let Some((key, icons)) = crate::presentation::teams::t5_settings_from_teamset_rawfile(
            name,
            data,
            zlib_compressed,
        ) {
            self.teamsets.insert(key, icons);
        }
        self.player_anim_sources
            .capture(crate::ID, name, data, zlib_compressed);
        self.scripts.capture(name, data, zlib_compressed);
        Ok(())
    }

    fn capture_string_table(
        &mut self,
        s: &ext_t5_fastfile::ZoneStream<'_>,
        header: ext_t5_fastfile::Ptr,
    ) -> ext_t5_fastfile::Result<()> {
        if let Some(table) = super::tables::capture(s, header) {
            if !self.shell_only {
                self.scripts.capture_table(&table);
            }
            if is_cac_table(&table.name) {
                self.keep_stats_table(table);
            }
        }
        Ok(())
    }

    crate::sound::forward_t5_sound!();
}

impl ext_t5_fastfile::AssetSink for MaterialPopulationSink {
    fn set_script_strings(&mut self, _strings: ext_t5_fastfile::ScriptStrings) {}

    assets::lane_load_asset!(ext_t5_fastfile);
}

impl ext_t5_fastfile::AssetLinkSink for MaterialPopulationSink {
    fn loaded(
        &mut self,
        stream: &ext_t5_fastfile::ZoneStream<'_>,
        ty: ext_t5_fastfile::AssetType,
        slot: ext_t5_fastfile::Ptr,
        insert_slot: Option<ext_t5_fastfile::Ptr>,
    ) -> ext_t5_fastfile::Result<()> {
        self.materials.t5_loaded(stream, ty, slot, insert_slot);
        Ok(())
    }

    fn alias(
        &mut self,
        ty: ext_t5_fastfile::AssetType,
        slot: ext_t5_fastfile::Ptr,
        target: ext_t5_fastfile::Ptr,
    ) -> ext_t5_fastfile::Result<()> {
        self.materials.t5_alias(ty, slot, target);
        Ok(())
    }

    t5_nested_material_links!();

    fn capture_raw_file(
        &mut self,
        name: &str,
        data: &[u8],
        zlib_compressed: bool,
    ) -> ext_t5_fastfile::Result<()> {
        assets::shared_sink::capture_sound_raw_file(&mut self.sound, name, data, zlib_compressed);
        self.scripts.capture(name, data, zlib_compressed);
        Ok(())
    }

    fn capture_string_table(
        &mut self,
        s: &ext_t5_fastfile::ZoneStream<'_>,
        header: ext_t5_fastfile::Ptr,
    ) -> ext_t5_fastfile::Result<()> {
        let table = super::tables::capture(s, header);
        if let Some(table) = &table {
            self.scripts.capture_table(table);
        }
        assets::shared_sink::keep_stats_table(
            &mut self.stats_tables,
            table.filter(|t| is_cac_table(&t.name)),
        );
        Ok(())
    }

    crate::sound::forward_t5_sound!();
}

fn link_address(p: ext_t5_fastfile::Ptr) -> asset_material::AssetPointerIdentity {
    asset_material::AssetPointerIdentity {
        block: p.block,
        offset: p.offset,
    }
}

#[derive(Default)]
pub struct ZoneWalkSink {
    pub scripts: assets::ScriptSources,
    pub walked: usize,
    pub stage: Option<StageHandle>,
    pub materials: MaterialCatalog,
    pub fx: FxCatalog,
    material_names_t5: HashMap<ext_t5_fastfile::Ptr, ext_t5_fastfile::Ptr>,
    pub fx_models: asset_game::FxModelCatalog,
    pub impact_fx: ImpactFxCatalog,
    pub tracers: asset_game::TracerCatalog,
    pub map_xmodels: MapXModelCatalog,
    pub bodies: BodyMeshBuild,
    pub fpv_meshes: FpvMeshBuild,
    pub xanims: XAnimBuild,
    pub compass: asset_world::MapCompassSource,
    pub script_sound: asset_audio::MapScriptSoundSource,
    pub t5_teamset: Option<String>,
    pub exp_fog: Option<asset_world::ExpFog>,
    pub createart_name: Option<String>,
    strings_t5: ext_t5_fastfile::ScriptStrings,
    pub sound: Option<asset_audio::ZoneSoundCapture>,
}

impl ZoneWalkSink {
    assets::lane_sink_progress!();
    assets::lane_capture_scope!(zone);
}
impl ext_t5_fastfile::AssetSink for ZoneWalkSink {
    fn set_script_strings(&mut self, strings: ext_t5_fastfile::ScriptStrings) {
        self.strings_t5 = strings;
    }

    assets::lane_load_asset!(ext_t5_fastfile);
}
impl ext_t5_fastfile::AssetLinkSink for ZoneWalkSink {
    fn capture_impact_fx(
        &mut self,
        s: &ext_t5_fastfile::ZoneStream<'_>,
        name: ext_t5_fastfile::Ptr,
        entries: ext_t5_fastfile::Ptr,
    ) -> ext_t5_fastfile::Result<()> {
        crate::presentation::impact_fx::capture(&mut self.impact_fx, s, name, entries, &self.fx)
    }

    fn capture_fx(
        &mut self,
        s: &ext_t5_fastfile::ZoneStream<'_>,
        geometry: ext_t5_fastfile::FxEffectDefGeometry,
    ) -> ext_t5_fastfile::Result<()> {
        crate::presentation::fx_catalog::capture(
            &mut self.fx,
            s,
            geometry,
            &self.materials,
            &|slot| {
                let name = self.material_names_t5.get(&slot).copied().or_else(|| {
                    let ext_t5_fastfile::ZonePtr::Offset(target) = s.ptr_at(slot, 0).ok()? else {
                        return None;
                    };
                    self.material_names_t5
                        .get(&s.resolve_alias(target))
                        .copied()
                })?;
                s.cstr(s.resolve_alias(name)).ok().map(str::to_owned)
            },
        );
        Ok(())
    }

    fn capture_destructible(
        &mut self,
        stream: &ext_t5_fastfile::ZoneStream<'_>,
        header: ext_t5_fastfile::Ptr,
    ) -> ext_t5_fastfile::Result<()> {
        self.map_xmodels
            .capture_t5_destructible(stream, header, &self.strings_t5, &self.fx)
    }

    fn loaded(
        &mut self,
        stream: &ext_t5_fastfile::ZoneStream<'_>,
        ty: ext_t5_fastfile::AssetType,
        slot: ext_t5_fastfile::Ptr,
        insert_slot: Option<ext_t5_fastfile::Ptr>,
    ) -> ext_t5_fastfile::Result<()> {
        self.materials.t5_loaded(stream, ty, slot, insert_slot);
        if ty == ext_t5_fastfile::AssetType::Fx {
            self.fx
                .note_loaded(link_address(slot), insert_slot.map(link_address));
        }
        if ty == ext_t5_fastfile::AssetType::XModel {
            assets::lane_map_model_capture!(
                self,
                capture_t5,
                strings_t5,
                stream,
                slot,
                insert_slot
            );
        }
        Ok(())
    }
    fn alias(
        &mut self,
        ty: ext_t5_fastfile::AssetType,
        slot: ext_t5_fastfile::Ptr,
        target: ext_t5_fastfile::Ptr,
    ) -> ext_t5_fastfile::Result<()> {
        self.materials.t5_alias(ty, slot, target);
        if ty == ext_t5_fastfile::AssetType::Material {
            assets::shared_sink::alias_name(&mut self.material_names_t5, slot, target, true);
        }
        if ty == ext_t5_fastfile::AssetType::Fx {
            self.fx.note_alias(link_address(slot), link_address(target));
        }
        if ty == ext_t5_fastfile::AssetType::XModel {
            self.map_xmodels.alias(
                asset_material::AssetPointerIdentity {
                    block: slot.block,
                    offset: slot.offset,
                },
                asset_material::AssetPointerIdentity {
                    block: target.block,
                    offset: target.offset,
                },
            );
        }
        Ok(())
    }

    assets::lane_name_callbacks!(
        ext_t5_fastfile::Ptr,
        material_names_t5,
        remember_material_name,
        material_name_ptr
    );

    fn capture_raw_file(
        &mut self,
        name: &str,
        data: &[u8],
        zlib_compressed: bool,
    ) -> ext_t5_fastfile::Result<()> {
        assets::shared_sink::capture_sound_raw_file(&mut self.sound, name, data, zlib_compressed);
        self.compass.capture(name, data, zlib_compressed);
        if let Some(text) = asset_world::decode_rawfile_text(data, zlib_compressed) {
            self.script_sound.capture(name, text.as_bytes(), false);
        }
        assets::shared_sink::capture_createart(
            &mut self.createart_name,
            &mut self.exp_fog,
            name,
            data,
            zlib_compressed,
        );
        if let Some(teamset) =
            crate::presentation::teams::t5_teamset_from_rawfile(name, data, zlib_compressed)
        {
            self.t5_teamset = Some(teamset);
        }
        self.scripts.capture(name, data, zlib_compressed);
        Ok(())
    }

    fn capture_string_table(
        &mut self,
        s: &ext_t5_fastfile::ZoneStream<'_>,
        header: ext_t5_fastfile::Ptr,
    ) -> ext_t5_fastfile::Result<()> {
        if let Some(table) = super::tables::capture(s, header) {
            self.scripts.capture_table(&table);
        }
        Ok(())
    }

    fn capture_xanim(
        &mut self,
        s: &ext_t5_fastfile::ZoneStream<'_>,
        geometry: ext_t5_fastfile::XAnimPartsGeometry,
    ) -> ext_t5_fastfile::Result<()> {
        crate::anim::capture::capture(&mut self.xanims, s, &self.strings_t5, geometry);
        Ok(())
    }

    t5_nested_material_links!();

    crate::sound::forward_t5_sound!();
}
