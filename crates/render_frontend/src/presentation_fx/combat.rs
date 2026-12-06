use fx::{FxMsec, FxSystemHost, PlayResult, axis_from_hit_normal};
use fx_iw4::{
    FX_IMPACT_EXIT_SURFACE_FLAG, FX_SURF_TYPE_FLESH, flesh_effect_index, impact_table_row,
};
use net::CEntitySlots;

use crate::presentation_fx::present::{
    FxElemInfoCache, FxScene, play_named_bolted_in_world, play_named_oriented_in_world,
};
use crate::presentation_fx::{
    FireFxOccurrence, FireFxOutcome, FireFxRequest, HostFxSystem,
    PreparedFxCatalog, PreparedImpactFx, PreparedTracers, PresentedFireFx, TracerDrawGate,
    TracerPellet, TracerSegment, TracerSpawnSkip, TracerWorld,
};

pub const IDENTITY_AXIS: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

pub fn try_play_weapon_fx_at_origin(
    host: &mut FxSystemHost,
    catalog: &asset_game::FxDefinitions,
    cache: &mut FxElemInfoCache,
    name: Option<asset_game::FxName<'_>>,
    orientation: fx_iw4::FxOrientation,
    scene: Option<&dyn FxScene>,
) -> bool {
    let Some(name) = name else {
        return false;
    };
    cache.sync(catalog);
    match play_named_oriented_in_world(
        host,
        catalog,
        cache,
        name,
        orientation.origin,
        orientation.axis,
        scene,
    ) {
        Some(PlayResult::PlayedReleased { .. } | PlayResult::Held { .. }) => {
            true
        }
        Some(PlayResult::Failed(_)) | None => false,
    }
}

pub fn present_weapon_fx_bolted(
    host: &mut FxSystemHost,
    catalog: &asset_game::FxDefinitions,
    cache: &mut FxElemInfoCache,
    name: Option<asset_game::FxName<'_>>,
    target: Option<fx::FxBoltTarget>,
    scene: Option<&dyn FxScene>,
) -> FireFxOutcome {
    let Some(name) = name else {
        return FireFxOutcome::DependencyRefused("weapon_fx_definition");
    };
    let Some(target) = target else {
        return FireFxOutcome::DependencyRefused("weapon_fx_bolt");
    };
    cache.sync(catalog);
    match play_named_bolted_in_world(host, catalog, cache, name, target, scene) {
        Some(PlayResult::PlayedReleased { .. } | PlayResult::Held { .. }) => {
            FireFxOutcome::Created(1)
        }
        Some(PlayResult::Failed(reason)) => FireFxOutcome::RetryableFailure(reason),
        None => FireFxOutcome::DependencyRefused("weapon_fx_catalog"),
    }
}

pub fn try_play_weapon_fx_bolted(
    host: &mut FxSystemHost,
    catalog: &asset_game::FxDefinitions,
    cache: &mut FxElemInfoCache,
    name: Option<asset_game::FxName<'_>>,
    target: Option<fx::FxBoltTarget>,
    scene: Option<&dyn FxScene>,
) -> bool {
    matches!(
        present_weapon_fx_bolted(host, catalog, cache, name, target, scene),
        FireFxOutcome::Created(_)
    )
}

#[derive(Clone, Copy, Debug)]
pub struct ShellEjectRequest<'a> {
    pub combat_fx: Option<&'a asset_game::WeaponCombatFx>,
    pub player_view: bool,
    pub last_shot: bool,
    pub target: Option<fx::FxBoltTarget>,
}

impl ShellEjectRequest<'_> {
    pub fn present(
        &self,
        host: &mut FxSystemHost,
        catalog: &asset_game::FxDefinitions,
        cache: &mut FxElemInfoCache,
        scene: Option<&dyn FxScene>,
    ) -> FireFxOutcome {
        let name = self
            .combat_fx
            .and_then(|fx| fx.brass_present_for_event(self.player_view, self.last_shot));

        present_weapon_fx_bolted(host, catalog, cache, name, self.target, scene)
    }
}

pub fn missile_bolt_target(
    poses: Option<&crate::presentation_anim::HostDObjPoseFrame>,
    meshes: &asset_model::ProjectileMeshCatalog,
    namespace: asset_core::FamilyId,
    model: &str,
    entnum: u32,
) -> Option<fx::FxBoltTarget> {
    let entry = meshes.get(namespace, model)?;
    let bone = entry
        .skel
        .bone_names
        .iter()
        .position(|name| name == "tag_fx")?;
    let bone = u16::try_from(bone).ok()?;
    let resolved = poses?.resolve_live_bolt(entnum, bone)?;
    let orientation = resolved.orientation?;
    Some(fx::FxBoltTarget {
        dobj: entnum,
        bone,
        centity_teleport: resolved.centity_teleport,
        orientation,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExplosionFxNames<'a> {
    pub table: Option<asset_game::FxName<'a>>,
    pub slot: Option<asset_game::FxName<'a>>,
}

pub fn explosion_fx_names<'a>(
    impact_type: Option<i32>,
    surf_type: u8,
    table: Option<&'a asset_game::OwnedFxImpactTable>,
    slot: Option<asset_game::FxName<'a>>,
) -> ExplosionFxNames<'a> {
    let row = impact_type.and_then(|t| {
        table.map_or_else(
            || impact_table_row(t, false),
            |table| table.impact_row(t, false),
        )
    });
    let surf = surf_type as usize;
    let flesh = (surf == FX_SURF_TYPE_FLESH).then_some(0);
    let table = row.and_then(|row| table.and_then(|t| t.effect_name(row, surf, flesh)));
    let table = table.filter(|name| slot.is_none_or(|slot| slot.namespace == name.namespace));
    let slot = slot.filter(|name| Some(*name) != table);
    ExplosionFxNames { table, slot }
}

struct ImpactFxPresentation<'w> {
    catalog: Option<&'w PreparedFxCatalog>,
    elem_infos: &'w mut crate::presentation_fx::PreparedFxElemInfos,
    impact_fx: Option<&'w PreparedImpactFx>,
    host: &'w mut HostFxSystem,
    impact_miss_def_warned: &'w mut bool,
}

pub struct PelletFxPresentation<'w> {
    level: Option<&'w net::ClientLevel>,
    world_bolts: &'w crate::presentation_anim::RemoteBodies,
    fpv_bolts: &'w crate::presentation_anim::FpvBoltTargets,
    slots: &'w CEntitySlots,
    weapons: Option<&'w assets::PreparedWeapons>,
    tracers: Option<&'w PreparedTracers>,
    tracer_world: &'w mut TracerWorld,
    gate: &'w mut TracerDrawGate,
    local: &'w net::LocalPresentClient,
    occurrences: &'w mut PresentedFireFx,
    impact: ImpactFxPresentation<'w>,
}

impl<'w> PelletFxPresentation<'w> {
    pub fn from_state(
        net: &'w net::NetState,
        anim: &'w crate::presentation_anim::RenderAnimState,
        fx: &'w mut crate::presentation_fx::RenderFxState,
        weapons: Option<&'w assets::PreparedWeapons>,
    ) -> (Self, &'w crate::presentation_fx::EntityMarks) {
        (
            Self {
                level: Some(&net.client_level),
                world_bolts: &anim.remote_bodies,
                fpv_bolts: &anim.fpv_bolt_targets,
                slots: &net.centity_slots,
                weapons,
                tracers: fx.prepared_tracers.as_ref(),
                tracer_world: &mut fx.tracer_world,
                gate: &mut fx.tracer_draw_gate,
                local: &net.local_present_client,
                occurrences: &mut fx.presented_fire_fx,
                impact: ImpactFxPresentation {
                    catalog: fx.prepared_catalog.as_ref(),
                    elem_infos: &mut fx.prepared_elem_infos,
                    impact_fx: fx.prepared_impact_fx.as_ref(),
                    host: &mut fx.host_fx_system,
                    impact_miss_def_warned: &mut fx.impact_miss_def_warned,
                },
            },
            &fx.entity_marks,
        )
    }

    pub fn now(&self) -> i32 {
        self.impact.host.0.msec_now
    }

    pub fn local_number(&self) -> i32 {
        self.local.0.0 as i32
    }

    pub fn present(
        &mut self,
        request: FireFxRequest,
        record: &sim::PelletFxRecord,
        target: Option<u16>,
        scene: Option<&dyn FxScene>,
    ) {
        let mut placed = *record;
        if let Some(atlas) = self.level.and_then(|level| level.content.atlas()) {
            let world = asset_core::atlas::WorldLayout.world_at(record.start);
            placed.start = atlas.space.simulation_point_in(world, record.start);
            placed.end = atlas.space.simulation_point_in(world, record.end);
            placed.normal = atlas.space.simulation_vector(record.start, record.normal);
        }
        let record = &placed;
        let Self {
            level: _,
            world_bolts,
            fpv_bolts,
            slots,
            weapons,
            tracers,
            tracer_world,
            gate,
            local,
            occurrences,
            impact,
        } = self;
        let bound = weapons.map(|weapons| weapons.bound());
        let weapons = bound.as_ref();
        let tracers = *tracers;
        let local_number = local.0.0 as i32;
        let sim::PelletFxRecord {
            attacker: attacker_entity_num,
            weapon,
            correlation,
            pellet,
            segment,
            hand,
            start: seg_start,
            end: seg_end,
            normal,
            ..
        } = *record;
        let mut request = request;
        request.occurrence = FireFxOccurrence::Glass { pellet, segment };
        occurrences.execute(request, || {
            FireFxOutcome::Applied(impact.host.0.glass.hit_segment(
                seg_start,
                seg_end,
                (u64::from(correlation) << 32)
                    ^ (u64::from(attacker_entity_num as u32) << 16)
                    ^ u64::from(pellet),
            ) as u32)
        });
        request.occurrence = FireFxOccurrence::Tracer { pellet, segment };
        occurrences.execute(request, || {
            let tracer_edge = weapons
                .and_then(|weapons| weapons.registry().combat_fx_of(weapon))
                .map(|fx| fx.tracer)
                .unwrap_or(assets::AssetEdge::Absent);
            let own_shot = attacker_entity_num == local_number;
            let source_id = attacker_entity_num.max(0) as u32;
            let tracer_pellet = TracerPellet {
                cause: request.cause,
                source_id,
                correlation,
                pellet,
            };

            let tag_start = gate
                .first_segment_of_pellet(tracer_pellet, segment, request.now)
                .then(|| {
                    if own_shot {
                        fpv_bolts.flash[usize::from(hand).min(fpv_bolts.flash.len() - 1)]
                    } else {
                        u16::try_from(attacker_entity_num)
                            .ok()
                            .and_then(|number| slots.entity_for_number(number))
                            .and_then(|entity| world_bolts.by_entity.get(&entity))
                            .and_then(|body| body.bolts.flash)
                    }
                })
                .flatten()
                .map(|target| target.orientation.origin);
            let start = tag_start.unwrap_or(seg_start);
            match tracers.map(|t| {
                tracer_world.try_spawn(
                    gate,
                    &t.0,
                    tracer_edge,
                    TracerSegment {
                        pellet: tracer_pellet,
                        start,
                        end: seg_end,
                        own_shot,
                    },
                    FxMsec::from_host(&impact.host.0),
                )
            }) {
                None | Some(Err(TracerSpawnSkip::NoDef)) => {
                    FireFxOutcome::DependencyRefused("tracer_definition")
                }
                Some(Err(TracerSpawnSkip::Interval)) => {
                    FireFxOutcome::PolicySkipped("tracer_interval")
                }
                Some(Err(TracerSpawnSkip::HistoryCapacity)) => {
                    FireFxOutcome::HistoryCapacityRefused
                }
                Some(Err(TracerSpawnSkip::Short)) => {
                    FireFxOutcome::NotApplicable("tracer_short")
                }
                Some(Ok(())) => {
                    FireFxOutcome::Created(1)
                }
            }
        });
        let mut play_impact = |products| {
            if normal == [0.0, 0.0, 0.0] {
                return FireFxOutcome::NotApplicable("no_hit_normal");
            }
            let Some(impact_type) = weapons
                .and_then(|w| w.row(weapon).and_then(|weapon| weapon.event_facts()))
                .map(|f| f.impact_type)
            else {
                return FireFxOutcome::DependencyRefused("weapon");
            };
            let previous_mark_entity = impact.host.0.spawn_mark_entity;
            let previous_products = impact.host.0.spawn_products;
            impact.host.0.spawn_products = products;
            impact.host.0.spawn_mark_entity = target;
            let outcome = impact.play(products, impact_type, record, scene);
            impact.host.0.spawn_mark_entity = previous_mark_entity;
            impact.host.0.spawn_products = previous_products;
            outcome
        };
        request.occurrence = FireFxOccurrence::Impact { pellet, segment };
        occurrences.execute(request, || play_impact(fx::FxSpawnProducts::Transient));
        request.occurrence = FireFxOccurrence::Marks { pellet, segment };
        occurrences.execute(request, || play_impact(fx::FxSpawnProducts::Marks));
    }
}

impl ImpactFxPresentation<'_> {
    fn play(
        &mut self,
        products: fx::FxSpawnProducts,
        impact_type: i32,
        record: &sim::PelletFxRecord,
        scene: Option<&dyn FxScene>,
    ) -> FireFxOutcome {
        let origin = record.end;
        let normal = record.normal;
        let surf_type = record.surf_type;
        let surface_flags = record.surface_flags;
        let flesh_flags = u32::from(record.flesh_flags);
        let catalog = self.catalog;
        let impact_fx = self.impact_fx;
        let cache = &mut self.elem_infos.0;
        let host = &mut *self.host;
        let impact_miss_def_warned = &mut *self.impact_miss_def_warned;
        let previous_products = host.0.spawn_products;
        host.0.spawn_products = products;
        let outcome = (|| {
            let exit = surface_flags & FX_IMPACT_EXIT_SURFACE_FLAG != 0;
            let table = impact_fx.and_then(|fx| fx.map.as_ref());
            let Some(row) = table.map_or_else(
                || impact_table_row(impact_type, exit),
                |table| table.impact_row(impact_type, exit),
            ) else {
                return FireFxOutcome::DependencyRefused("impact_row");
            };

            let surf = surf_type as usize;
            let flesh_slot = (surf == FX_SURF_TYPE_FLESH).then(|| flesh_effect_index(flesh_flags));
            let impact_cell_empty = table.and_then(|t| {
                let entry = t.entries.get(row)?;
                if let Some(slot) = flesh_slot {
                    return Some(i64::from(
                        entry.flesh.get(slot).is_some_and(|name| name.is_empty()),
                    ));
                }
                if surf >= fx_iw4::FX_IMPACT_NONFLESH_COUNT {
                    return Some(0);
                }
                Some(i64::from(entry.nonflesh[surf].is_empty()))
            });
            if impact_cell_empty == Some(1) {
                return FireFxOutcome::NotApplicable("empty_impact_cell");
            }
            let Some(def_name) = table.and_then(|t| t.effect_name(row, surf, flesh_slot)) else {
                if !*impact_miss_def_warned {
                    *impact_miss_def_warned = true;
                    diag::warn!(
                        World,
                        "fx: BulletImpact row={row} surf={surf} — no ImpactFx cell name; play_oriented skipped"
                    );
                }

                return FireFxOutcome::DependencyRefused("impact_table_cell");
            };

            let Some(catalog) = catalog else {
                return FireFxOutcome::DependencyRefused("fx_catalog");
            };
            if products == fx::FxSpawnProducts::Marks
                && def_name
                    .resolve(&catalog.0)
                    .is_some_and(|effect| !catalog.0.can_emit_marks(effect))
            {
                return FireFxOutcome::NotApplicable("no_mark_product");
            }
            cache.sync(&catalog.0);
            let Some(result) = play_named_oriented_in_world(
                &mut host.0,
                &catalog.0,
                cache,
                def_name,
                origin,
                axis_from_hit_normal(normal),
                scene,
            ) else {
                if !*impact_miss_def_warned {
                    *impact_miss_def_warned = true;
                    diag::warn!(
                        World,
                        "fx: BulletImpact cell `{def_name}` not in FxCatalog — play_oriented skipped"
                    );
                }

                return FireFxOutcome::DependencyRefused("impact_definition");
            };
            if let PlayResult::Failed(e) = result {
                diag::warn!(World, "fx: play_oriented `{def_name}` failed: {e:?}");
            }
            match result {
                PlayResult::PlayedReleased { handle } | PlayResult::Held { handle } => {
                    if products == fx::FxSpawnProducts::Marks {
                        FireFxOutcome::Scheduled(u32::from(handle))
                    } else {
                        FireFxOutcome::Created(u32::from(handle))
                    }
                }
                PlayResult::Failed(reason) => FireFxOutcome::RetryableFailure(reason),
            }
        })();
        host.0.spawn_products = previous_products;
        outcome
    }
}
