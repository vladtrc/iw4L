use super::models::NativeMapXModelCatalog;
use super::tables::is_cac_table;
use crate::material::capture::NativeMaterialCatalog;
use crate::model::catalogues::{BodyMeshBuildCapture, FpvMeshBuildCapture};
use crate::weapons::weapon_catalog::NativeWeaponCapture;
use asset_anim::XAnimBuild;
use asset_game::{FxCatalog, WeaponCatalog};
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
    pub scene_models: asset_world::MapXModelSceneCatalog,
    pub shared_surfaces: asset_model::SharedXModelSurfaces,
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
    pub tracers: asset_game::TracerCatalog,
    strings_iw5: ext_iw5_fastfile::ScriptStrings,
    iw5_surfaces: HashMap<
        ext_iw5_fastfile::Ptr,
        (Option<ext_iw5_fastfile::Ptr>, Option<ext_iw5_fastfile::Ptr>),
    >,
    xmodel_names_iw5: HashMap<ext_iw5_fastfile::Ptr, ext_iw5_fastfile::Ptr>,
    material_names_iw5: HashMap<ext_iw5_fastfile::Ptr, ext_iw5_fastfile::Ptr>,
    fx_names_iw5: HashMap<ext_iw5_fastfile::Ptr, String>,
    fx_aliases_iw5: HashMap<ext_iw5_fastfile::Ptr, ext_iw5_fastfile::Ptr>,
    last_fx_name_iw5: Option<String>,
    pub light_def_table: usize,
    pub light_def_bodies: usize,
    pub stats_tables: BTreeMap<String, asset_game::CapturedStringTable>,
    pub film_visions:
        BTreeMap<String, Result<asset_world::FilmVision, asset_world::FilmVisionParseError>>,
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

impl ext_iw5_fastfile::AssetSink for CommonWalkSink {
    fn set_script_strings(&mut self, strings: ext_iw5_fastfile::ScriptStrings) {
        self.strings_iw5 = strings;
    }

    fn load_asset(
        &mut self,
        s: &mut ext_iw5_fastfile::ZoneStream<'_>,
        _index: usize,
        ty: ext_iw5_fastfile::AssetType,
        slot: ext_iw5_fastfile::Ptr,
    ) -> ext_iw5_fastfile::Result<()> {
        let loaded = ext_iw5_fastfile::load_asset_at_observed(s, ty, slot, self)?;
        if ty == ext_iw5_fastfile::AssetType::LightDef {
            assets::lane_count_light_def!(self, loaded);
        }
        if !self.shell_startup && loaded && ty == ext_iw5_fastfile::AssetType::Weapon {
            let fx_name_at_slot =
                |slot| resolve_fx_name(&self.fx_names_iw5, &self.fx_aliases_iw5, slot);
            self.weapons
                .capture_iw5(s, &self.strings_iw5, &fx_name_at_slot);
        }
        self.asset_walked();
        Ok(())
    }
}

fn resolve_fx_name(
    names: &HashMap<ext_iw5_fastfile::Ptr, String>,
    aliases: &HashMap<ext_iw5_fastfile::Ptr, ext_iw5_fastfile::Ptr>,
    mut slot: ext_iw5_fastfile::Ptr,
) -> Option<String> {
    for _ in 0..8 {
        if let Some(name) = names.get(&slot) {
            return Some(name.clone());
        }
        slot = *aliases.get(&slot)?;
    }
    None
}

fn forward_loaded(
    sound: &mut Option<asset_audio::ZoneSoundCapture>,
    materials: &mut MaterialCatalog,
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    ty: ext_iw5_fastfile::AssetType,
    slot: ext_iw5_fastfile::Ptr,
    insert_slot: Option<ext_iw5_fastfile::Ptr>,
) {
    if let Some(sound) = sound.as_mut()
        && let Some(capture) = sound.native_mut::<crate::sound::Iw5SoundCapture>()
    {
        let result =
            ext_iw5_fastfile::AssetLinkSink::loaded(capture, stream, ty, slot, insert_slot);
        sound.guard(result);
    }
    materials.iw5_loaded(stream, ty, slot, insert_slot);
}

fn forward_alias(
    sound: &mut Option<asset_audio::ZoneSoundCapture>,
    materials: &mut MaterialCatalog,
    ty: ext_iw5_fastfile::AssetType,
    slot: ext_iw5_fastfile::Ptr,
    target: ext_iw5_fastfile::Ptr,
) {
    if let Some(sound) = sound.as_mut()
        && let Some(capture) = sound.native_mut::<crate::sound::Iw5SoundCapture>()
    {
        let result = ext_iw5_fastfile::AssetLinkSink::alias(capture, ty, slot, target);
        sound.guard(result);
    }
    materials.iw5_alias(ty, slot, target);
}

macro_rules! iw5_surface_links {
    () => {
        fn remember_xmodel_surfaces(
            &mut self,
            slot: ext_iw5_fastfile::Ptr,
            surfaces: Option<ext_iw5_fastfile::Ptr>,
            name: Option<ext_iw5_fastfile::Ptr>,
        ) {
            self.iw5_surfaces.insert(slot, (surfaces, name));
        }

        fn xmodel_surfaces(
            &self,
            slot: ext_iw5_fastfile::Ptr,
        ) -> (Option<ext_iw5_fastfile::Ptr>, Option<ext_iw5_fastfile::Ptr>) {
            self.iw5_surfaces
                .get(&slot)
                .copied()
                .unwrap_or((None, None))
        }
    };
}

impl ext_iw5_fastfile::AssetLinkSink for CommonWalkSink {
    iw5_surface_links!();

    fn capture_fx(
        &mut self,
        stream: &ext_iw5_fastfile::ZoneStream<'_>,
        geometry: ext_iw5_fastfile::FxEffectDefGeometry,
    ) -> ext_iw5_fastfile::Result<()> {
        self.last_fx_name_iw5 = geometry
            .name
            .and_then(|ptr| stream.cstr(ptr).ok())
            .map(str::to_owned);
        if self.shell_only {
            return Ok(());
        }
        crate::presentation::fx_catalog::capture(&mut self.fx, stream, geometry, &self.materials)
    }

    fn capture_attachment(
        &mut self,
        stream: &ext_iw5_fastfile::ZoneStream<'_>,
        geometry: &ext_iw5_fastfile::AttachmentGeometry,
    ) -> ext_iw5_fastfile::Result<()> {
        if self.shell_startup {
            return Ok(());
        }
        let fx_name_at_slot =
            |slot| resolve_fx_name(&self.fx_names_iw5, &self.fx_aliases_iw5, slot);
        crate::weapons::weapon_catalog::attachments::capture(
            self.weapons.attachment_data_mut(),
            stream,
            geometry,
            &fx_name_at_slot,
        );
        Ok(())
    }

    fn loaded(
        &mut self,
        stream: &ext_iw5_fastfile::ZoneStream<'_>,
        ty: ext_iw5_fastfile::AssetType,
        slot: ext_iw5_fastfile::Ptr,
        insert_slot: Option<ext_iw5_fastfile::Ptr>,
    ) -> ext_iw5_fastfile::Result<()> {
        forward_loaded(
            &mut self.sound,
            &mut self.materials,
            stream,
            ty,
            slot,
            insert_slot,
        );
        if ty == ext_iw5_fastfile::AssetType::Fx
            && let Some(name) = self.last_fx_name_iw5.take()
        {
            self.fx_names_iw5.insert(slot, name.clone());
            if let Some(insert_slot) = insert_slot {
                self.fx_names_iw5.insert(insert_slot, name);
            }
        }
        if !self.shell_startup
            && ty == ext_iw5_fastfile::AssetType::XModel
            && let Some(geometry) = stream.latest_xmodel()
            && let Some(name) = geometry.name.and_then(|p| stream.cstr(p).ok())
        {
            if self.shell_only
                && !matches!(
                    asset_model::classify_model(crate::ID, name),
                    Some(asset_model::ModelKind::Fpv | asset_model::ModelKind::WorldWeapon)
                )
            {
                return Ok(());
            }
            let asset = crate::model::capture::capture_xmodel_skel_iw5(
                stream,
                &self.strings_iw5,
                geometry,
                &self.materials,
            )
            .map(|skel| {
                let skel = self.shared_surfaces.share_geometry(skel);
                if !self.shell_only {
                    crate::model::capture::retain_surfaces(
                        &mut self.shared_surfaces,
                        stream,
                        geometry,
                        skel.clone(),
                    );
                }
                let ns = Some(crate::ID);
                self.fpv_meshes.capture_shared(ns, &skel, &self.materials);
                self.world_weapons
                    .capture_shared(ns, &skel, &self.materials);
                asset_world::MapXModelSceneAsset::Captured {
                    family: crate::ID,
                    skel,
                }
            })
            .unwrap_or(asset_world::MapXModelSceneAsset::Unavailable {
                reason: "IW5 common XModel skeleton capture failed".to_owned(),
            });
            if !self.shell_only {
                self.scene_models
                    .insert(asset_world::MapXModelAssetKey(name.to_owned()), asset);
            }
        }
        Ok(())
    }

    assets::lane_shell_xanim!(ext_iw5_fastfile, strings_iw5);

    fn alias(
        &mut self,
        ty: ext_iw5_fastfile::AssetType,
        slot: ext_iw5_fastfile::Ptr,
        target: ext_iw5_fastfile::Ptr,
    ) -> ext_iw5_fastfile::Result<()> {
        forward_alias(&mut self.sound, &mut self.materials, ty, slot, target);
        if ty == ext_iw5_fastfile::AssetType::XModelSurfs
            && let Some(surfaces) = self.iw5_surfaces.get(&target).copied()
        {
            self.iw5_surfaces.insert(slot, surfaces);
        }
        if ty == ext_iw5_fastfile::AssetType::Fx {
            self.fx_aliases_iw5.insert(slot, target);
        }
        if ty == ext_iw5_fastfile::AssetType::Material {
            assets::shared_sink::alias_name(&mut self.material_names_iw5, slot, target, true);
        }
        if ty == ext_iw5_fastfile::AssetType::XModel {
            assets::shared_sink::alias_name(&mut self.xmodel_names_iw5, slot, target, false);
        }
        Ok(())
    }

    assets::lane_name_callbacks!(
        ext_iw5_fastfile::Ptr,
        material_names_iw5,
        remember_material_name,
        material_name_ptr
    );

    assets::lane_name_callbacks!(
        ext_iw5_fastfile::Ptr,
        xmodel_names_iw5,
        remember_xmodel_name,
        xmodel_name_ptr
    );

    fn capture_string_table(
        &mut self,
        s: &ext_iw5_fastfile::ZoneStream<'_>,
        header: ext_iw5_fastfile::Ptr,
    ) -> ext_iw5_fastfile::Result<()> {
        if let Some(table) = super::tables::capture(s, header) {
            self.keep_stats_table(table);
        }
        Ok(())
    }

    fn capture_raw_file(
        &mut self,
        name: &str,
        data: &[u8],
        zlib_compressed: bool,
    ) -> ext_iw5_fastfile::Result<()> {
        if self.shell_only {
            return Ok(());
        }
        assets::shared_sink::capture_sound_raw_file(&mut self.sound, name, data, zlib_compressed);
        self.player_anim_sources
            .capture(crate::ID, name, data, zlib_compressed);
        assets::shared_sink::capture_film_vision(
            &mut self.film_visions,
            name,
            data,
            zlib_compressed,
        );
        Ok(())
    }

    crate::sound::forward_iw5_sound!();
}

impl ext_iw5_fastfile::AssetSink for MaterialPopulationSink {
    fn set_script_strings(&mut self, _strings: ext_iw5_fastfile::ScriptStrings) {}

    assets::lane_load_asset!(ext_iw5_fastfile);
}

impl ext_iw5_fastfile::AssetLinkSink for MaterialPopulationSink {
    fn loaded(
        &mut self,
        stream: &ext_iw5_fastfile::ZoneStream<'_>,
        ty: ext_iw5_fastfile::AssetType,
        slot: ext_iw5_fastfile::Ptr,
        insert_slot: Option<ext_iw5_fastfile::Ptr>,
    ) -> ext_iw5_fastfile::Result<()> {
        forward_loaded(
            &mut self.sound,
            &mut self.materials,
            stream,
            ty,
            slot,
            insert_slot,
        );
        Ok(())
    }

    fn alias(
        &mut self,
        ty: ext_iw5_fastfile::AssetType,
        slot: ext_iw5_fastfile::Ptr,
        target: ext_iw5_fastfile::Ptr,
    ) -> ext_iw5_fastfile::Result<()> {
        forward_alias(&mut self.sound, &mut self.materials, ty, slot, target);
        Ok(())
    }

    fn capture_raw_file(
        &mut self,
        name: &str,
        data: &[u8],
        zlib_compressed: bool,
    ) -> ext_iw5_fastfile::Result<()> {
        assets::shared_sink::capture_sound_raw_file(&mut self.sound, name, data, zlib_compressed);
        Ok(())
    }

    fn capture_string_table(
        &mut self,
        s: &ext_iw5_fastfile::ZoneStream<'_>,
        header: ext_iw5_fastfile::Ptr,
    ) -> ext_iw5_fastfile::Result<()> {
        assets::shared_sink::keep_stats_table(
            &mut self.stats_tables,
            super::tables::capture(s, header),
        );
        Ok(())
    }

    crate::sound::forward_iw5_sound!();
}

#[derive(Default)]
pub struct ZoneWalkSink {
    pub walked: usize,
    pub stage: Option<StageHandle>,
    pub materials: MaterialCatalog,
    pub fx: FxCatalog,
    pub fx_models: asset_game::FxModelCatalog,
    pub tracers: asset_game::TracerCatalog,
    pub map_xmodels: MapXModelCatalog,
    pub bodies: BodyMeshBuild,
    pub fpv_meshes: FpvMeshBuild,
    pub xanims: XAnimBuild,
    pub xmodel_coll: asset_world::XModelCollCatalog,
    pub compass: asset_world::MapCompassSource,
    pub script_sound: asset_audio::MapScriptSoundSource,
    pub iw5_map: asset_world::MapDeclarations,
    pub exp_fog: Option<asset_world::ExpFog>,
    pub film_visions:
        BTreeMap<String, Result<asset_world::FilmVision, asset_world::FilmVisionParseError>>,
    pub createart_name: Option<String>,
    pub light_def_table: usize,
    pub light_def_bodies: usize,
    strings_iw5: ext_iw5_fastfile::ScriptStrings,
    iw5_surfaces: HashMap<
        ext_iw5_fastfile::Ptr,
        (Option<ext_iw5_fastfile::Ptr>, Option<ext_iw5_fastfile::Ptr>),
    >,
    pub sound: Option<asset_audio::ZoneSoundCapture>,
}

impl ZoneWalkSink {
    assets::lane_sink_progress!();
    assets::lane_capture_scope!(zone);
}
impl ext_iw5_fastfile::AssetSink for ZoneWalkSink {
    fn set_script_strings(&mut self, strings: ext_iw5_fastfile::ScriptStrings) {
        self.strings_iw5 = strings;
    }

    fn load_asset(
        &mut self,
        s: &mut ext_iw5_fastfile::ZoneStream<'_>,
        _index: usize,
        ty: ext_iw5_fastfile::AssetType,
        slot: ext_iw5_fastfile::Ptr,
    ) -> ext_iw5_fastfile::Result<()> {
        let loaded = ext_iw5_fastfile::load_asset_at_observed(s, ty, slot, self)?;
        if ty == ext_iw5_fastfile::AssetType::LightDef {
            assets::lane_count_light_def!(self, loaded);
        }
        self.asset_walked();
        Ok(())
    }
}
impl ext_iw5_fastfile::AssetLinkSink for ZoneWalkSink {
    fn capture_fx(
        &mut self,
        stream: &ext_iw5_fastfile::ZoneStream<'_>,
        geometry: ext_iw5_fastfile::FxEffectDefGeometry,
    ) -> ext_iw5_fastfile::Result<()> {
        crate::presentation::fx_catalog::capture(&mut self.fx, stream, geometry, &self.materials)
    }

    iw5_surface_links!();

    fn loaded(
        &mut self,
        stream: &ext_iw5_fastfile::ZoneStream<'_>,
        ty: ext_iw5_fastfile::AssetType,
        slot: ext_iw5_fastfile::Ptr,
        insert_slot: Option<ext_iw5_fastfile::Ptr>,
    ) -> ext_iw5_fastfile::Result<()> {
        forward_loaded(
            &mut self.sound,
            &mut self.materials,
            stream,
            ty,
            slot,
            insert_slot,
        );
        if ty == ext_iw5_fastfile::AssetType::XModel {
            assets::lane_map_model_capture!(
                self,
                capture_iw5,
                strings_iw5,
                stream,
                slot,
                insert_slot
            );
            crate::world::collision::capture_xmodel_collision(
                &mut self.xmodel_coll,
                stream,
                slot,
                insert_slot,
            );
        }
        Ok(())
    }

    fn capture_xanim(
        &mut self,
        s: &ext_iw5_fastfile::ZoneStream<'_>,
        geometry: ext_iw5_fastfile::XAnimPartsGeometry,
    ) -> ext_iw5_fastfile::Result<()> {
        crate::anim::capture::capture(&mut self.xanims, s, &self.strings_iw5, geometry);
        Ok(())
    }

    fn alias(
        &mut self,
        ty: ext_iw5_fastfile::AssetType,
        slot: ext_iw5_fastfile::Ptr,
        target: ext_iw5_fastfile::Ptr,
    ) -> ext_iw5_fastfile::Result<()> {
        forward_alias(&mut self.sound, &mut self.materials, ty, slot, target);
        if ty == ext_iw5_fastfile::AssetType::XModelSurfs
            && let Some(surfaces) = self.iw5_surfaces.get(&target).copied()
        {
            self.iw5_surfaces.insert(slot, surfaces);
        }
        if ty == ext_iw5_fastfile::AssetType::XModel {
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
            self.xmodel_coll.alias_captured(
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

    fn capture_script_file(
        &mut self,
        name: &str,
        stack: &[u8],
        bytecode: &[u8],
    ) -> ext_iw5_fastfile::Result<()> {
        self.script_sound.capture_iw5(name, stack, bytecode);
        self.compass.capture_material(name, || {
            let stack = asset_transport::inflate_zlib(stack).ok()?;
            iw5_minimap_literal(&stack).map(str::to_owned)
        });
        self.iw5_map.capture(name, stack);
        Ok(())
    }

    fn capture_raw_file(
        &mut self,
        name: &str,
        data: &[u8],
        zlib_compressed: bool,
    ) -> ext_iw5_fastfile::Result<()> {
        assets::shared_sink::capture_sound_raw_file(&mut self.sound, name, data, zlib_compressed);
        assets::shared_sink::capture_film_vision(
            &mut self.film_visions,
            name,
            data,
            zlib_compressed,
        );
        self.compass.capture(name, data, zlib_compressed);
        assets::shared_sink::capture_createart(
            &mut self.createart_name,
            &mut self.exp_fog,
            name,
            data,
            zlib_compressed,
        );
        Ok(())
    }

    crate::sound::forward_iw5_sound!();
}

// Compiled IW5 map scripts keep the minimap name only as a stack
// literal; the call itself is a token id, so the literal's prefix is the
// anchor. `resolve` rejects a name that is not a material in the zone.
fn iw5_minimap_literal(stack: &[u8]) -> Option<&str> {
    const PREFIX: &[u8] = b"compass_map_";
    let start = stack.windows(PREFIX.len()).position(|w| w == PREFIX)?;
    let len = stack[start..].iter().position(|&b| b == 0)?;
    std::str::from_utf8(&stack[start..start + len]).ok()
}
