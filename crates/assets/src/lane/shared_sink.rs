use std::collections::HashMap;
use std::hash::Hash;

pub fn remember_name<P: Copy + Eq + Hash>(
    names: &mut HashMap<P, P>,
    slot: P,
    insert_slot: Option<P>,
    name: P,
) {
    names.insert(slot, name);
    if let Some(slot) = insert_slot {
        names.insert(slot, name);
    }
}

pub fn alias_name<P: Copy + Eq + Hash>(
    names: &mut HashMap<P, P>,
    slot: P,
    target: P,
    clear_missing: bool,
) {
    if let Some(name) = names.get(&target).copied() {
        names.insert(slot, name);
    } else if clear_missing {
        names.remove(&slot);
    }
}

pub fn capture_sound_raw_file(
    sound: &mut Option<asset_audio::ZoneSoundCapture>,
    name: &str,
    data: &[u8],
    compressed: bool,
) {
    if let Some(sound) = sound.as_mut() {
        sound.raw_file(name, data, compressed);
    }
}

pub fn capture_createart(
    createart_name: &mut Option<String>,
    exp_fog: &mut Option<asset_world::ExpFog>,
    name: &str,
    data: &[u8],
    compressed: bool,
) {
    if asset_world::is_createart_source(name) {
        *createart_name = Some(name.to_owned());
    }
    if let Some(fog) = asset_world::parse_createart_rawfile(name, data, compressed) {
        let fog_file = asset_world::is_createart_fog_file(name);
        if exp_fog.is_none() || fog_file {
            *exp_fog = Some(fog);
            *createart_name = Some(name.to_owned());
        }
    }
}

#[macro_export]
macro_rules! lane_sink_progress {
    () => {
        pub fn seed_materials(&mut self, mut materials: asset_material::MaterialCatalog) {
            materials.prepare_for_next_zone();
            self.materials = materials;
        }

        fn asset_walked(&mut self) {
            self.walked += 1;
            if let Some(stage) = self.stage.as_ref() {
                stage.set_completed(self.walked as u64);
            }
        }
    };
}

#[macro_export]
macro_rules! lane_capture_scope {
    (common) => {
        $crate::lane_capture_scope!(
            zone: [scene_models, materials, xanims, fx, fx_models, tracers, fpv_meshes, world_weapons],
            ns: [materials, xanims, fpv_meshes, world_weapons, projectile_meshes, tracers, weapons, fx, fx_models]
        );
    };
    (zone) => {
        $crate::lane_capture_scope!(
            zone: [materials, fx, fx_models, tracers, xanims, map_xmodels, fpv_meshes],
            ns: [materials, xanims, fpv_meshes, tracers, fx, fx_models]
        );
    };

    (zone: [$($zone_field:ident),+], ns: [$($ns_field:ident),+]) => {
        pub fn set_capture_zone(&mut self, zone: asset_core::ZoneOwner) {
            $(self.$zone_field.set_capture_zone(zone);)+
        }

        pub fn set_capture_ns(&mut self, ns: asset_core::FamilyId) {
            $(self.$ns_field.set_capture_ns(ns);)+
        }
    };
}

#[macro_export]
macro_rules! lane_name_callbacks {
    ($ptr:ty, $field:ident, $remember:ident, $lookup:ident) => {
        fn $remember(&mut self, slot: $ptr, insert_slot: Option<$ptr>, name: $ptr) {
            $crate::shared_sink::remember_name(&mut self.$field, slot, insert_slot, name);
        }

        fn $lookup(&self, slot: $ptr) -> Option<$ptr> {
            self.$field.get(&slot).copied()
        }
    };
}

#[macro_export]
macro_rules! lane_shell_xanim {
    ($fastfile:ident, $strings:ident) => {
        fn capture_xanim(
            &mut self,
            s: &$fastfile::ZoneStream<'_>,
            geometry: $fastfile::XAnimPartsGeometry,
        ) -> $fastfile::Result<()> {
            if self.shell_only {
                if !self.shell_startup {
                    self.shell_anims.capture(
                        crate::ID,
                        geometry.name.and_then(|name| s.cstr(name).ok()),
                        geometry.names.is_some() || geometry.bone_count[9] == 0,
                    );
                }
            } else {
                crate::anim::capture::capture(&mut self.xanims, s, &self.$strings, geometry);
            }
            Ok(())
        }
    };
}

#[macro_export]
macro_rules! lane_map_model_capture {
    ($sink:expr, $capture:ident, $strings:ident, $stream:expr, $slot:expr, $insert_slot:expr) => {
        $sink.map_xmodels.$capture(
            $stream,
            &$sink.materials,
            $slot,
            $insert_slot,
            &$sink.$strings,
        );
        $sink
            .fpv_meshes
            .$capture($stream, &$sink.$strings, &$sink.materials);
        $sink
            .bodies
            .$capture($stream, &$sink.$strings, &$sink.materials);
    };
}

pub fn keep_stats_table(
    tables: &mut std::collections::BTreeMap<String, asset_game::CapturedStringTable>,
    table: Option<asset_game::CapturedStringTable>,
) {
    if let Some(table) = table {
        tables.insert(table.name.clone(), table);
    }
}

pub fn capture_film_vision(
    catalog: &mut crate::FilmVisionCatalog,
    name: &str,
    data: &[u8],
    compressed: bool,
) {
    let result = match asset_world::parse_film_vision_rawfile(name, data, compressed) {
        Ok(Some(vision)) => Ok(vision),
        Ok(None) => return,
        Err(error) => Err(error),
    };
    catalog.insert(name.replace('\\', "/").to_ascii_lowercase(), result);
}

/// Forward a lane with no per-asset postprocessing to the observed loader.
#[macro_export]
macro_rules! lane_load_asset {
    ($fastfile:ident) => {
        fn load_asset(
            &mut self,
            s: &mut $fastfile::ZoneStream<'_>,
            _index: usize,
            ty: $fastfile::AssetType,
            slot: $fastfile::Ptr,
        ) -> $fastfile::Result<()> {
            $fastfile::load_asset_at_observed(s, ty, slot, self)?;
            self.asset_walked();
            Ok(())
        }
    };
}

#[macro_export]
macro_rules! lane_count_light_def {
    ($sink:expr, $loaded:expr) => {
        $sink.light_def_table += 1;
        if $loaded {
            $sink.light_def_bodies += 1;
        }
    };
}
