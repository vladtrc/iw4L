use crate::spawn::{AuthoredSpawnPoint, MatchBootstrap};
use crate::world::SimBrush;
use weapon_iw4::WeaponCombatFacts;

mod scene;
pub(crate) use scene::digest as scene_geometry_digest;

pub const CONTENT_DIGEST_SCHEME: u64 = 30;

#[derive(Clone, Copy)]
struct Digest(u64);

impl Digest {
    fn new() -> Self {
        Self(0xcbf29ce484222325)
    }

    fn byte(&mut self, value: u8) {
        self.0 ^= u64::from(value);
        self.0 = self.0.wrapping_mul(0x100000001b3);
    }

    fn u32(&mut self, value: u32) {
        for byte in value.to_le_bytes() {
            self.byte(byte);
        }
    }

    fn u16(&mut self, value: u16) {
        for byte in value.to_le_bytes() {
            self.byte(byte);
        }
    }

    fn u64(&mut self, value: u64) {
        for byte in value.to_le_bytes() {
            self.byte(byte);
        }
    }

    fn i32(&mut self, value: i32) {
        self.u32(value as u32);
    }

    fn bool(&mut self, value: bool) {
        self.byte(u8::from(value));
    }

    fn f32(&mut self, value: f32) {
        self.u32(value.to_bits());
    }

    fn bytes(&mut self, value: &[u8]) {
        self.u64(value.len() as u64);
        for byte in value {
            self.byte(*byte);
        }
    }

    fn finish(self) -> u64 {
        self.0
    }
}

fn hash_combat(h: &mut Digest, combat: &[WeaponCombatFacts]) {
    h.u64(combat.len() as u64);
    for row in combat {
        h.bool(row.dual_wield);
        h.bool(row.fire_melees);
        h.i32(row.fire_time_ms);
        h.i32(row.fire_delay_ms);
        h.i32(row.raise_time_ms);
        h.i32(row.drop_time_ms);
        h.u32(row.alternate_weapon);
        h.i32(row.alternate_raise_time_ms);
        h.i32(row.alternate_drop_time_ms);
        h.i32(row.first_raise_time_ms);
        h.i32(row.quick_drop_time_ms);
        h.i32(row.inventory_type);
        h.i32(row.weap_class);
        h.i32(row.player_anim_type);
        h.byte(match row.select_requires_ammo {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        });
        h.byte(match row.offhand_hold_is_cancelable {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        });
        h.i32(row.reload_time_ms);
        h.i32(row.reload_empty_time_ms);
        h.byte(match row.empty_reload {
            weapon_iw4::EmptyReloadPolicy::Ordinary => 0,
            weapon_iw4::EmptyReloadPolicy::Authored => 1,
        });
        h.i32(row.clip_size);
        h.bool(row.clip_only);
        h.i32(row.start_ammo);
        h.i32(row.max_ammo);
        h.i32(row.ammo_index);
        h.i32(row.clip_index);
        h.i32(row.fire_type);
        h.i32(row.impact_type);
        h.i32(row.shots_per_fire);
        h.i32(row.burst_cooldown_ms);
        h.bool(row.bolt_action);
        h.bool(row.silenced);
        h.i32(row.rechamber_time_ms);
        h.i32(row.rechamber_bolt_time_ms);
        h.i32(row.rechamber_bolt_delay_ms);
        h.bool(row.segmented_reload);
        h.i32(row.reload_start_time_ms);
        h.i32(row.reload_end_time_ms);
        h.i32(row.reload_ammo_add);
        h.i32(row.reload_add_time_ms);
        h.i32(row.reload_empty_add_time_ms);
        h.i32(row.reload_start_add_time_ms);
        h.i32(row.reload_start_add);
        h.bool(row.no_partial_reload);
        h.bool(row.dual_mag.is_some());
        if let Some(q) = row.dual_mag {
            h.i32(q.reload_ms);
            h.i32(q.reload_empty_ms);
            h.i32(q.add_ms);
            h.i32(q.empty_add_ms);
        }
        h.bool(row.inherits_perks);
        h.i32(row.sprint_raise_time_ms);
        h.i32(row.sprint_drop_time_ms);
        h.i32(row.stunned_start_time_ms);
        h.i32(row.stunned_end_time_ms);
        h.i32(row.damage);
        h.i32(row.min_damage);
        h.f32(row.max_damage_range);
        h.f32(row.min_damage_range);
        h.f32(row.hip_spread_stand_min);
        h.f32(row.hip_spread_ducked_min);
        h.f32(row.hip_spread_prone_min);
        h.f32(row.hip_spread_stand_max);
        h.f32(row.hip_spread_ducked_max);
        h.f32(row.hip_spread_prone_max);
        h.f32(row.hip_spread_decay_rate);
        h.f32(row.hip_spread_fire_add);
        h.f32(row.hip_spread_turn_add);
        h.f32(row.hip_spread_move_add);
        h.f32(row.hip_spread_ducked_decay);
        h.f32(row.hip_spread_prone_decay);
        h.f32(row.ads_spread);
        h.bool(row.aim_down_sight);
        h.bool(row.no_ads_when_mag_empty);
        h.i32(row.ads_reload_trans_time_ms);
        h.bool(row.can_hold_breath);
        h.byte(row.scope_zoom.levels());
        for level in 0..row.scope_zoom.levels() {
            h.f32(
                row.scope_zoom
                    .fov(u32::from(level))
                    .expect("captured zoom level"),
            );
        }
        h.f32(row.ads_in_rate);
        h.f32(row.ads_out_rate);
        h.bool(row.rechamber_while_ads);
        h.bool(row.ads_fire_only);
        h.i32(row.melee_damage);
        h.i32(row.overlay_reticle);
        h.i32(row.melee_time_ms);
        h.i32(row.melee_delay_ms);
        h.i32(row.melee_charge_time_ms);
        h.i32(row.melee_charge_delay_ms);
        h.u32(row.knife_model);
        h.i32(row.quick_raise_time_ms);
        for value in row.location_damage {
            h.f32(value);
        }
    }
}

fn hash_weapon_admission(h: &mut Digest, runnable: &[bool], transition_groups: &[u32]) {
    h.u64(runnable.len() as u64);
    for &allowed in runnable {
        h.bool(allowed);
    }
    h.u64(transition_groups.len() as u64);
    for &group in transition_groups {
        h.u32(group);
    }
}

fn hash_weapon_script_facts(h: &mut Digest, content: &crate::SimWeaponContent) {
    h.u64(content.weapon_world_models.len() as u64);
    for (model, tags) in &content.weapon_world_models {
        h.bytes(model.as_bytes());
        h.u64(tags.len() as u64);
        for tag in tags {
            h.bytes(tag.as_bytes());
        }
    }
    h.u64(content.weapon_world_model_attachments.len() as u64);
    for attachments in &content.weapon_world_model_attachments {
        h.u64(attachments.len() as u64);
        for (model, tag) in attachments {
            h.bytes(model.as_bytes());
            h.bytes(tag.as_bytes());
        }
    }
    h.u64(content.weapon_world_model_variants.len() as u64);
    for variants in &content.weapon_world_model_variants {
        h.u64(variants.len() as u64);
        for (slot, model) in variants {
            h.byte(*slot);
            h.bytes(model.as_bytes());
        }
    }
    h.u64(content.weapon_world_knife_models.len() as u64);
    for model in &content.weapon_world_knife_models {
        h.bool(model.is_some());
        if let Some(model) = model {
            h.bytes(model.as_bytes());
        }
    }
    h.u64(content.weapon_thermal_scopes.len() as u64);
    for &thermal in &content.weapon_thermal_scopes {
        h.bool(thermal);
    }
    h.u64(content.weapon_items.len() as u64);
    for item in &content.weapon_items {
        h.bool(item.is_some());
        if let Some(item) = item {
            h.u32(item.alternate);
            let ammo = item.ammo;
            for value in [
                ammo.clip_size,
                ammo.total_min,
                ammo.total_max,
                ammo.clip_percent_min,
                ammo.clip_percent_max,
            ] {
                h.i32(value);
            }
            h.bool(ammo.shared_ammo);
            h.bool(ammo.allow_dual_wield);
        }
    }
}

fn hash_player_model_animation(h: &mut Digest, content: &crate::SimContent) {
    h.u32(content.character_kits().len() as u32);
    for ((client, world), kit) in content.character_kits() {
        h.u32(*client);
        h.u32(world.map_or(u32::MAX, |world| world as u32));
        h.bytes(kit.body_key.as_bytes());
        h.bytes(kit.head_key.as_bytes());
        for model in [&kit.body, &kit.head] {
            h.bool(model.is_some());
            if let Some(model) = model {
                h.u32(model.pose.num_bones as u32);
                h.u32(model.pose.num_root_bones as u32);
                h.f32(model.pose.scale);
                for name in &model.pose.bone_names {
                    h.bytes(name.as_bytes());
                }
                for parent in &model.pose.parent_list {
                    h.byte(*parent);
                }
                for (rotation, translation) in &model.pose.base_mat {
                    for value in rotation
                        .to_array()
                        .into_iter()
                        .chain(translation.to_array())
                    {
                        h.f32(value);
                    }
                }
                h.bool(model.pose.animation_reference.is_some());
                if let Some(reference) = &model.pose.animation_reference {
                    h.bytes(reference.name.as_bytes());
                    h.u32(reference.num_bones as u32);
                    for name in &reference.bone_names {
                        h.bytes(name.as_bytes());
                    }
                    for parent in &reference.parent_list {
                        h.byte(*parent);
                    }
                    for (rotation, translation) in &reference.base_mat {
                        for value in rotation
                            .to_array()
                            .into_iter()
                            .chain(translation.to_array())
                        {
                            h.f32(value);
                        }
                    }
                }
                h.u32(model.bone_collision.len() as u32);
                for bone in &model.bone_collision {
                    h.bool(bone.is_some());
                    if let Some(bone) = bone {
                        for value in bone.midpoint.into_iter().chain(bone.half_size) {
                            h.f32(value);
                        }
                        h.f32(bone.radius_sq);
                        h.byte(bone.part_classification);
                    }
                }
            }
        }
    }
    h.u64(content.player_anim_properties().len() as u64);
    for properties in content.player_anim_properties() {
        h.bool(properties.knife_melee);
    }
}

fn hash_class_catalog(h: &mut Digest) {
    for perk in crate::match_state::CLASS_CATALOG_PERKS {
        h.bytes(perk.as_bytes());
    }
    for streak in crate::match_state::CLASS_CATALOG_DEATHSTREAKS {
        h.bytes(streak.as_bytes());
    }
}

fn hash_spawns(h: &mut Digest, spawns: &[AuthoredSpawnPoint]) {
    h.u64(spawns.len() as u64);
    for spawn in spawns {
        h.bytes(spawn.classname.as_bytes());
        for value in spawn.origin {
            h.f32(value);
        }
        for value in spawn.angles {
            h.f32(value);
        }
    }
}

fn hash_collision(h: &mut Digest, brushes: &[SimBrush]) {
    h.u64(brushes.len() as u64);
    for brush in brushes {
        h.u64(brush.planes.len() as u64);
        for plane in &brush.planes {
            for value in plane {
                h.f32(*value);
            }
        }
        h.u32(brush.contents);
        h.u64(brush.plane_surface_flags.len() as u64);
        for f in &brush.plane_surface_flags {
            h.u32(*f);
        }
        h.u16(brush.glass_encoded);
    }
}

fn hash_equipment(h: &mut Digest, rows: &[crate::EquipmentRuntimeFacts]) {
    h.u64(rows.len() as u64);
    for row in rows {
        h.i32(row.offhand_class);
        h.i32(row.start_ammo);
        h.i32(row.clip_size);
        h.i32(row.impact_damage);
        h.u32(row.impact_payload_weapon);
        h.i32(row.fuse_time_ms);
        h.i32(row.hold_fire_time_ms);
        h.bool(row.cook_off_hold);
        h.bool(row.has_detonator);
        h.i32(row.detonate_delay_ms);
        h.i32(row.detonate_time_ms);
        h.bool(row.projectile_rotates);
        h.i32(row.stickiness);
        h.bool(row.timed_detonation);
        h.bool(row.proj_impact_explode);
        h.bool(row.stick_to_players);
        h.i32(row.explosion_radius);
        h.i32(row.explosion_radius_min);
        h.i32(row.explosion_inner_damage);
        h.i32(row.explosion_outer_damage);
        h.f32(row.damage_cone_angle);
        h.i32(row.missile_guidance);
        h.f32(row.missile_drift_interval_s);
        h.f32(row.missile_drift_rate_deg_s);
        h.i32(row.missile_drift_start_distance);
        h.i32(row.ignition_delay_ms);
        h.bool(row.require_lock_to_fire);
        h.i32(row.projectile_speed);
        h.i32(row.projectile_speed_up);
        h.i32(row.projectile_speed_forward);
        h.i32(row.projectile_speed_relative_up);
        h.bool(row.refuses_pickup);
        h.i32(row.projectile_activate_dist);
        h.i32(row.projectile_explosion_type);
        h.i32(row.weap_type);
        h.i32(row.weap_class);
        for coefficients in [row.parallel_bounce, row.perpendicular_bounce] {
            h.bool(coefficients.is_some());
            if let Some(values) = coefficients {
                for value in values {
                    h.f32(value);
                }
            }
        }
    }
}

fn hash_script_models(h: &mut Digest, script_models: &[crate::EntityCollisionCapabilities]) {
    h.u32(script_models.len() as u32);
    for capabilities in script_models {
        match capabilities.owner {
            crate::AuthorityModelOwner::ScriptModel(id) => {
                h.u32(1);
                h.u32(id.0);
            }
        }
        h.u32(capabilities.epoch().digest_tag());
        if let Some(dobj) = &capabilities.dobj {
            h.u32(1);
            h.bytes(dobj.current_model.as_bytes());
            h.u32(dobj.model_revision);
            h.u32(dobj.pose_revision);
            let brushes = dobj
                .capability
                .as_ref()
                .map_or(&[][..], |c| c.movement_brushes.as_slice());
            h.u32(brushes.len() as u32);
            if !brushes.is_empty() {
                for value in dobj.world_from_model.to_cols_array() {
                    h.f32(value);
                }
            }
            for brush in brushes {
                h.u32(brush.contents);
                h.u32(brush.planes.len() as u32);
                for plane in &brush.planes {
                    for value in plane {
                        h.f32(*value);
                    }
                }
                h.u32(brush.plane_surface_flags.len() as u32);
                for flags in &brush.plane_surface_flags {
                    h.u32(*flags);
                }
            }
            let bones = dobj
                .current_collision
                .as_ref()
                .map_or(&[][..], |geometry| geometry.bones.as_slice());
            h.u32(bones.len() as u32);
            for bone in bones {
                h.u32(u32::from(bone.bone));
                h.u32(u32::from(bone.part_classification));
                for value in bone
                    .center
                    .iter()
                    .chain(bone.axes.iter().flatten())
                    .chain(bone.half_size.iter())
                {
                    h.f32(*value);
                }
            }
        } else {
            h.u32(0);
        }
        h.u32(capabilities.linked_brushes.len() as u32);
        for brush in &capabilities.linked_brushes {
            h.u32(brush.cmodel_handle);
            for value in brush.origin.iter().chain(brush.angles.iter()) {
                h.f32(*value);
            }
        }
    }
}

fn hash_penetration(h: &mut Digest, penetration: &[weapon_iw4::BulletPenFacts]) {
    h.u64(penetration.len() as u64);
    for row in penetration {
        h.i32(row.penetrate_type);
        h.f32(row.penetrate_multiplier);
        h.bool(row.rifle_bullet);
        h.f32(row.ricochet_chance);
        h.bool(row.explosive_bullet);
    }
}

fn hash_camouflage_slots(h: &mut Digest, slots: &[Vec<u8>]) {
    h.u64(slots.len() as u64);
    for row in slots {
        h.bytes(row);
    }
}

pub fn content_digest(
    content: &crate::SimContent,
    bootstrap: &MatchBootstrap,
    script_models: &[crate::EntityCollisionCapabilities],
) -> u64 {
    let weapon_content = content.weapons();
    let mut h = Digest::new();
    h.u64(CONTENT_DIGEST_SCHEME);
    if let Some(channels) = content.script_sound_channels() {
        h.bool(true);
        h.u64(channels.len() as u64);
        for channel in channels {
            h.bytes(channel.as_bytes());
        }
    } else {
        h.bool(false);
    }
    hash_combat(&mut h, &weapon_content.weapon_combat);
    hash_weapon_script_facts(&mut h, weapon_content);
    hash_penetration(&mut h, &weapon_content.bullet_pen);
    hash_weapon_admission(
        &mut h,
        &weapon_content.weapon_runnable,
        &weapon_content.weapon_transition_groups,
    );
    hash_camouflage_slots(&mut h, &weapon_content.weapon_camouflage_slots);
    hash_equipment(&mut h, &weapon_content.equipment_runtime);
    hash_unlocks(&mut h, &weapon_content.unlock_requirements);
    hash_ranks(&mut h, &weapon_content.rank_progression);
    hash_class_catalog(&mut h);
    hash_spawns(&mut h, &bootstrap.spawns);
    h.u64(content.geometry_digest());
    hash_map_content(&mut h, content.map());
    hash_script_models(&mut h, script_models);
    hash_player_model_animation(&mut h, content);
    h.finish()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ContentComponents {
    pub map: u64,

    pub models: u64,

    pub weapons: u64,

    pub classes: u64,
}

pub fn content_components(
    content: &crate::SimContent,
    bootstrap: &MatchBootstrap,
    script_models: &[crate::EntityCollisionCapabilities],
) -> ContentComponents {
    let weapon_content = content.weapons();
    let component = |tag: u8| {
        let mut h = Digest::new();
        h.u64(CONTENT_DIGEST_SCHEME);
        h.byte(tag);
        h
    };

    let mut map = component(b'M');
    hash_spawns(&mut map, &bootstrap.spawns);
    map.u64(content.geometry_digest());
    hash_map_content(&mut map, content.map());

    let mut models = component(b'D');
    hash_script_models(&mut models, script_models);
    hash_player_model_animation(&mut models, content);

    let mut weapons = component(b'W');
    hash_combat(&mut weapons, &weapon_content.weapon_combat);
    hash_weapon_script_facts(&mut weapons, weapon_content);
    hash_penetration(&mut weapons, &weapon_content.bullet_pen);
    hash_weapon_admission(
        &mut weapons,
        &weapon_content.weapon_runnable,
        &weapon_content.weapon_transition_groups,
    );
    hash_camouflage_slots(&mut weapons, &weapon_content.weapon_camouflage_slots);
    hash_equipment(&mut weapons, &weapon_content.equipment_runtime);
    hash_unlocks(&mut weapons, &weapon_content.unlock_requirements);
    hash_ranks(&mut weapons, &weapon_content.rank_progression);

    let mut classes = component(b'C');
    hash_class_catalog(&mut classes);

    ContentComponents {
        map: map.finish(),
        models: models.finish(),
        weapons: weapons.finish(),
        classes: classes.finish(),
    }
}

fn hash_unlocks(
    h: &mut Digest,
    unlocks: &[Result<gamemode_iw4::progression::UnlockRequirement, String>],
) {
    h.u64(unlocks.len() as u64);
    for unlock in unlocks {
        match unlock {
            Ok(requirement) => {
                h.byte(1);
                h.u32(requirement.rank);
                h.u64(requirement.challenges.len() as u64);
                for challenge in &requirement.challenges {
                    h.bytes(challenge.name.as_bytes());
                    h.i32(challenge.tier);
                }
            }
            Err(reason) => {
                h.byte(0);
                h.bytes(reason.as_bytes());
            }
        }
    }
}

fn hash_ranks(h: &mut Digest, ranks: &Option<gamemode_iw4::progression::RankProgression>) {
    let Some(ranks) = ranks else {
        h.u64(0);
        return;
    };
    h.u64(ranks.thresholds().len() as u64);
    for &(rank, xp) in ranks.thresholds() {
        h.u32(rank);
        h.i32(xp);
    }
}

fn hash_map_content(h: &mut Digest, content: &asset_core::MapContentDefinition) {
    match &content.glass {
        asset_core::GlassContent::Absent => h.byte(0),
        asset_core::GlassContent::Unsupported => h.byte(1),
        asset_core::GlassContent::Invalid(error) => {
            h.byte(2);
            h.bytes(error.as_bytes());
        }
        asset_core::GlassContent::Prepared(glass) => {
            h.byte(3);
            h.u64(glass.panes().len() as u64);
            for pane in glass.panes() {
                for value in pane
                    .origin
                    .into_iter()
                    .chain(pane.axis_s)
                    .chain(pane.axis_t)
                {
                    h.f32(value);
                }
            }
            h.u64(glass.names().len() as u64);
            for (name, pieces) in glass.names() {
                h.bytes(name.as_bytes());
                h.u64(pieces.len() as u64);
                for piece in pieces {
                    h.u32(*piece);
                }
            }
            h.u64(glass.collision_pieces().len() as u64);
            for piece in glass.collision_pieces() {
                h.u32(*piece);
            }
        }
    }
}
