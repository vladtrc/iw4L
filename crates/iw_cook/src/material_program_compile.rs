use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use crate::material_programs::{CompileJob, PassOutcome, compile_jobs_parallel};
use async_task::Task;

use asset_material::runtime::SUN_SHADOW_CASTER_TECH;
use asset_material::runtime::postfx_catalog::{
    POSTFX_TECH_TYPE, POSTFX_VERTEX_TYPE, postfx_compile_location,
};
use asset_material::runtime::{
    PortId, RuntimeMaterialCatalog, RuntimeProgramPort, RuntimeProgramRegistry, RuntimeTechnique,
    TechType,
};

pub(crate) const EMISSIVE_TECH_TYPE: u8 = 5;

fn technique_compile_vertex_types(
    tech: u8,
    technique: &RuntimeTechnique,
    world_vert_format: u8,
) -> ([u8; 5], usize) {
    let types = asset_iw4::vertex_decl::emissive_tess_compile_vertex_types(
        technique.flags,
        world_vert_format,
    );
    let used = if tech == EMISSIVE_TECH_TYPE {
        types.len()
    } else {
        types.len() - 1
    };
    (types, used)
}

fn log_catalog_generation(catalog: &RuntimeMaterialCatalog) {
    let mut stamp = [0usize; 4];
    let mut baked_materials = 0;
    let mut state_entry_n = 0;
    for material in &catalog.parts().materials {
        match material.namespace.as_str() {
            "iw4" => stamp[0] += 1,
            "iw5" => stamp[1] += 1,
            "t5" => stamp[2] += 1,
            "t6" => stamp[3] += 1,
            _ => {}
        }
        baked_materials += usize::from(material.baked_draw_surf.is_some());
        state_entry_n += usize::from(material.state_bits_entry.is_some());
    }
    diag::info!(
        World,
        "Material stamp iw4={} iw5={} t5={} t6={}",
        stamp[0],
        stamp[1],
        stamp[2],
        stamp[3]
    );
    match &catalog.parts().sorted_materials {
        asset_material::runtime::RuntimeSortedMaterialTable::Ready {
            asset_ids_by_ordinal,
            skipped_n,
            slot_gap_n,
            ..
        } => diag::info!(
            World,
            "drawsurf material generation: READY ordinals={} skipped={skipped_n} slot_gap={slot_gap_n} baked={baked_materials}",
            asset_ids_by_ordinal.len()
        ),
        asset_material::runtime::RuntimeSortedMaterialTable::BuildFailed(cause) => {
            diag::warn!(
                World,
                "drawsurf material generation: RED build failed: {cause:?}; baked={baked_materials}"
            )
        }
        asset_material::runtime::RuntimeSortedMaterialTable::Missing => {
            diag::warn!(
                World,
                "drawsurf material generation: RED no sorted-material writer; baked={baked_materials}"
            )
        }
    }
    for (family, diagnostics) in &catalog.parts().native_diagnostics {
        let mut gaps: Vec<_> = diagnostics.argument_gaps.iter().collect();
        gaps.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
        let top: Vec<_> = gaps.into_iter().take(5).collect();
        diag::info!(
            World,
            "material native {}: state_entry_n={state_entry_n} selector={:?} fallbacks={} argument_gaps={top:?}",
            family.as_str(),
            diagnostics.selector_census,
            diagnostics.fallback_count
        );
    }
}

#[derive(Default)]
struct MaterialProgramCompile {
    total: u32,
    ports: Vec<RuntimeProgramPort>,
    postfx_ports: Vec<PortId>,
    world_causes: BTreeMap<String, u32>,
    packed_causes: BTreeMap<String, u32>,
    pos_tex_causes: BTreeMap<String, u32>,
    postfx_causes: BTreeMap<String, u32>,
    refused_world: usize,
    refused_packed: usize,
    refused_pos_tex: usize,
    refused_postfx: usize,
}

impl MaterialProgramCompile {
    fn take_ports(&mut self) -> Vec<RuntimeProgramPort> {
        std::mem::take(&mut self.ports)
    }

    fn is_postfx(&self, id: PortId) -> bool {
        self.postfx_ports.contains(&id)
    }

    fn absorb_one(&mut self, outcome: PassOutcome, port_by_id: &mut HashMap<PortId, usize>) {
        match outcome {
            PassOutcome::Missing => {}
            PassOutcome::Port { tech, port } => {
                if tech == POSTFX_TECH_TYPE && !self.postfx_ports.contains(&port.id()) {
                    self.postfx_ports.push(port.id());
                }
                match port_by_id.get(&port.id()) {
                    Some(&idx) if self.ports[idx].same_admission_identity(&port) => {}
                    Some(_) => {
                        self.ports.push(Arc::unwrap_or_clone(port));
                    }
                    None => {
                        port_by_id.insert(port.id(), self.ports.len());
                        self.ports.push(Arc::unwrap_or_clone(port));
                    }
                }
            }
            PassOutcome::Refused {
                tech,
                vertex_type,
                key,
            } => {
                if tech == POSTFX_TECH_TYPE {
                    *self.postfx_causes.entry(key).or_default() += 1;
                    self.refused_postfx += 1;
                } else if vertex_type == asset_iw4::vertex_decl::PACKED_VERTEX_TYPE {
                    *self.packed_causes.entry(key).or_default() += 1;
                    self.refused_packed += 1;
                } else if vertex_type == asset_iw4::vertex_decl::POS_TEX_VERTEX_TYPE {
                    *self.pos_tex_causes.entry(key).or_default() += 1;
                    self.refused_pos_tex += 1;
                } else {
                    *self.world_causes.entry(key).or_default() += 1;
                    self.refused_world += 1;
                }
            }
        }
    }

    fn compile(
        catalog: Arc<RuntimeMaterialCatalog>,
        progress: &asset_transport::LoadProgress,
        portal_clips: bool,
    ) -> Result<Self, String> {
        let started = std::time::Instant::now();
        log_catalog_generation(&catalog);
        let stage = progress.begin(asset_transport::StageId::Programs, None);
        let jobs = plan_jobs(&catalog);
        let total = u32::try_from(jobs.len()).unwrap_or(u32::MAX);
        stage.set_total(u64::from(total));
        diag::info!(
            World,
            "world spawn compile pool: jobs={total} workers={}",
            crate::load_workers()
        );
        let outcomes = match compile_jobs_parallel(catalog, jobs, &stage, portal_clips) {
            Ok(outcomes) => outcomes,
            Err(error) => {
                stage.fail();
                return Err(error);
            }
        };
        stage.set_completed(u64::from(total));
        stage.done();
        let mut result = Self {
            total,
            ..Self::default()
        };
        if outcomes.is_empty() {
            progress.record_skipped(asset_transport::StageId::ProgramMerge);
        } else {
            let merge = progress.begin(
                asset_transport::StageId::ProgramMerge,
                Some(outcomes.len() as u64),
            );
            let mut port_by_id = HashMap::new();
            let count = outcomes.len() as u64;
            for outcome in outcomes {
                result.absorb_one(outcome, &mut port_by_id);
            }
            merge.set_completed(count);
            merge.done();
        }
        diag::info!(
            World,
            "world spawn compile pool: finished jobs={total} ports={} {:.1}ms",
            result.ports.len(),
            started.elapsed().as_secs_f32() * 1000.0
        );
        Ok(result)
    }
    fn admit(
        mut self,
        catalog: &RuntimeMaterialCatalog,
        progress: &asset_transport::LoadProgress,
    ) -> Result<CookedMaterialPrograms, String> {
        let stage = progress.begin(asset_transport::StageId::Shaders, None);
        let shader_decode_errors = [
            &self.world_causes,
            &self.packed_causes,
            &self.pos_tex_causes,
            &self.postfx_causes,
        ]
        .into_iter()
        .map(|causes| {
            causes
                .get("Decode")
                .copied()
                .unwrap_or(0)
                .saturating_add(causes.get("Abi/InvalidProgram").copied().unwrap_or(0))
        })
        .fold(0u32, u32::saturating_add);
        let ports = self.take_ports();
        let world_port_count = ports
            .iter()
            .filter(|port| {
                let vertex_type = port.abi().vertex_type;
                vertex_type != asset_iw4::vertex_decl::PACKED_VERTEX_TYPE
                    && vertex_type != asset_iw4::vertex_decl::POS_TEX_VERTEX_TYPE
                    && !self.is_postfx(port.id())
            })
            .count();
        let packed_port_count = ports
            .iter()
            .filter(|port| port.abi().vertex_type == asset_iw4::vertex_decl::PACKED_VERTEX_TYPE)
            .count();
        let pos_tex_port_count = ports
            .iter()
            .filter(|port| port.abi().vertex_type == asset_iw4::vertex_decl::POS_TEX_VERTEX_TYPE)
            .count();
        let postfx_port_count = ports
            .iter()
            .filter(|port| self.is_postfx(port.id()))
            .count();
        let programs = match RuntimeProgramRegistry::from_ports(ports) {
            Ok(programs) => {
                diag::info!(
                    World,
                    "drawsurf production exact ports: READY count={} world={} packed={} pos_tex={} postfx={} refused_world={} refused_packed={} refused_pos_tex={} refused_postfx={} causes_world={:?} causes_packed={:?} causes_pos_tex={:?} causes_postfx={:?}",
                    programs.ports().len(),
                    world_port_count,
                    packed_port_count,
                    pos_tex_port_count,
                    postfx_port_count,
                    self.refused_world,
                    self.refused_packed,
                    self.refused_pos_tex,
                    self.refused_postfx,
                    self.world_causes,
                    self.packed_causes,
                    self.pos_tex_causes,
                    self.postfx_causes,
                );
                programs
            }
            Err(cause) => {
                diag::warn!(
                    World,
                    "drawsurf production exact ports: RED from_ports cause={cause:?} refused_world={} refused_packed={} refused_pos_tex={} refused_postfx={} causes_world={:?} causes_packed={:?} causes_pos_tex={:?} causes_postfx={:?}",
                    self.refused_world,
                    self.refused_packed,
                    self.refused_pos_tex,
                    self.refused_postfx,
                    self.world_causes,
                    self.packed_causes,
                    self.pos_tex_causes,
                    self.postfx_causes,
                );
                stage.fail();
                return Err(format!("material program admission refused: {cause:?}"));
            }
        };

        let prepared = asset_material::runtime::PreparedMaterialTable::from_catalog(
            catalog,
            |pass, vertex_type| {
                programs
                    .port_for(pass, vertex_type)
                    .map(RuntimeProgramPort::admitted_facts)
            },
        );
        stage.set_total(programs.ports().len() as u64);
        stage.set_completed(programs.ports().len() as u64);
        stage.done();
        Ok(CookedMaterialPrograms {
            jobs: self.total,
            programs,
            prepared: Arc::new(prepared),
            shader_decode_errors,
        })
    }
}

fn plan_jobs(catalog: &RuntimeMaterialCatalog) -> Vec<CompileJob> {
    let mut jobs = Vec::new();
    let mut techs = Vec::new();
    techs.extend(lighting_iw4::LIT_TECH_NO_SHADOW_DIR_SLOTS);
    techs.extend(lighting_iw4::LIT_TECH_NO_SHADOW_LOCAL_SLOTS);
    techs.extend(lighting_iw4::LIT_TECH_SHADOW_DIR_SLOTS);
    techs.extend(lighting_iw4::LIT_TECH_SHADOW_SPOT_SLOTS);
    techs.extend([
        lighting_iw4::TECHNIQUE_LIGHT_SPOT,
        lighting_iw4::TECHNIQUE_LIGHT_OMNI,
        lighting_iw4::TECHNIQUE_LIGHT_SPOT_SHADOW,
    ]);
    techs.push(SUN_SHADOW_CASTER_TECH);
    techs.push(EMISSIVE_TECH_TYPE);
    let set_count = catalog.parts().technique_sets.len();
    let mut set_has_non_mc = vec![false; set_count];
    let mut set_has_non_wc = vec![false; set_count];
    let mut reachable = HashSet::new();
    for material in &catalog.parts().materials {
        if material.baked_draw_surf.is_none() {
            continue;
        }
        let set_i = material.local_technique_set.0 as usize;
        reachable.insert(set_i);
        if set_i < set_count {
            let name = material.name.as_bytes();
            let is_mc = name.starts_with(b"mc/") || name.starts_with(b"mc\\");
            let is_wc = name.starts_with(b"wc/") || name.starts_with(b"wc\\");
            if !is_mc {
                set_has_non_mc[set_i] = true;
            }
            if !is_wc {
                set_has_non_wc[set_i] = true;
            }
        }
    }
    let only_sets = (!reachable.is_empty()).then_some(&reachable);
    let mut type_hist = std::collections::BTreeMap::<u8, u32>::new();
    let mut pruned_vtypes = 0u32;
    for tech in techs {
        let tech_type = TechType(tech);
        let variants =
            RuntimeProgramRegistry::catalog_unique_pass_indices_in(catalog, tech_type, only_sets);
        for &(set_i, pass_i) in &variants {
            let Some(set) = catalog.parts().technique_sets.get(set_i) else {
                continue;
            };
            let Some(technique) = set.technique(tech_type) else {
                continue;
            };
            let allows_world = set_i >= set_count || set_has_non_mc[set_i];
            let allows_cached_model = set_i >= set_count || set_has_non_wc[set_i];
            let mut seen = std::collections::BTreeSet::new();
            let (types, used) =
                technique_compile_vertex_types(tech, technique, set.world_vert_format);
            for vertex_type in types[..used].iter().copied() {
                if usize::from(vertex_type) >= asset_iw4::vertex_decl::VERTEX_TYPE_COUNT
                    || !seen.insert(vertex_type)
                {
                    continue;
                }
                let is_world_vt = vertex_type >= asset_iw4::vertex_decl::WORLD_VERTEX_TYPE
                    && vertex_type < asset_iw4::vertex_decl::POS_TEX_VERTEX_TYPE;
                let is_model_vt = vertex_type == asset_iw4::vertex_decl::PACKED_VERTEX_TYPE
                    || vertex_type == asset_iw4::vertex_decl::STATICMODELCACHE_VERTEX_TYPE;
                if (is_world_vt && !allows_world) || (is_model_vt && !allows_cached_model) {
                    pruned_vtypes = pruned_vtypes.saturating_add(1);
                    continue;
                }
                *type_hist.entry(vertex_type).or_default() += 1;
                jobs.push(CompileJob {
                    tech,
                    vertex_type,
                    set_i,
                    pass_i,
                });
            }
        }
    }
    for &name in asset_material::runtime::postfx_catalog::POSTFX_MATERIALS {
        match postfx_compile_location(catalog, name) {
            Ok((set_i, pass_i)) => {
                *type_hist.entry(POSTFX_VERTEX_TYPE).or_default() += 1;
                jobs.push(CompileJob {
                    tech: POSTFX_TECH_TYPE,
                    vertex_type: POSTFX_VERTEX_TYPE,
                    set_i,
                    pass_i,
                });
            }
            Err(cause) => {
                diag::warn!(World, "post-fx film compile admission: RED cause={cause:?}");
            }
        }
    }
    for &name in asset_material::runtime::postfx_catalog::GLOW_MATERIALS
        .iter()
        .chain(asset_material::runtime::postfx_catalog::BLOOD_MATERIALS)
        .chain(asset_material::runtime::postfx_catalog::WATER_MATERIALS)
    {
        match postfx_compile_location(catalog, name) {
            Ok((set_i, pass_i)) => {
                *type_hist.entry(POSTFX_VERTEX_TYPE).or_default() += 1;
                jobs.push(CompileJob {
                    tech: POSTFX_TECH_TYPE,
                    vertex_type: POSTFX_VERTEX_TYPE,
                    set_i,
                    pass_i,
                });
            }
            Err(
                asset_material::runtime::postfx_catalog::PostFxAdmissionRefusal::MaterialMissing,
            ) => {}
            Err(cause) => {
                diag::warn!(
                    World,
                    "2D material compile skipped material={name} cause={cause:?}"
                );
            }
        }
    }
    diag::info!(
        World,
        "world spawn compile armed: jobs={} unique_passes={} pruned_vtypes={pruned_vtypes} vertex_type_hist={type_hist:?}",
        jobs.len(),
        jobs.len()
    );
    jobs
}

pub struct CookedMaterialPrograms {
    pub jobs: u32,
    pub programs: RuntimeProgramRegistry,
    pub prepared: Arc<asset_material::runtime::PreparedMaterialTable>,
    pub shader_decode_errors: u32,
}

/// The runtime generation is shared with scene installation; the task owns no
/// authored material or image payloads, and returns only compiled products.
pub struct EarlyProgramWork {
    pub catalog: Arc<RuntimeMaterialCatalog>,
    pub gpu_materials: Arc<asset_material::GpuMaterialTable>,
    pub compiled: CookedMaterialPrograms,
    pub static_models: crate::PreparedStaticModels,
    pub sky_models: crate::PreparedSkyModels,
    pub world_draw_rows: asset_transport::cooked_bundle::CookedRows<asset_world::StaticDrawRow>,
}

pub(crate) struct PendingProgramWork {
    catalog: Arc<RuntimeMaterialCatalog>,
    gpu_materials: Arc<asset_material::GpuMaterialTable>,
    task: Task<Result<CookedMaterialPrograms, String>>,
}

impl PendingProgramWork {
    pub(crate) async fn finish(
        mut self,
        world: &mut crate::PreparedWorld,
        map_ids: &[Option<usize>],
        map_key: Option<&str>,
    ) -> Result<crate::EarlyPrograms, String> {
        let draw = world.draw.as_ref().expect("drawable world");
        let world_draw_rows = match draw.packed_vertices.type2_stream0() {
            Ok(vertices) if vertices.len() == draw.positions.len() => {
                let ids: Vec<_> = draw
                    .surface_materials
                    .iter()
                    .map(|local| {
                        local
                            .and_then(|local| map_ids.get(local).copied().flatten())
                            .and_then(|id| self.gpu_materials.materials.get(id))
                            .map_or([asset_world::NO_MATERIAL; 2], |row| {
                                [row.material_id, row.technique_set_id]
                            })
                    })
                    .collect();
                asset_world::static_draw_rows(
                    vertices,
                    &draw.packed_indices,
                    &draw.surface_index_ranges,
                    &ids,
                )?
            }
            _ => Default::default(), // frontend preserves the vertex-layout refusal
        };
        let static_models = crate::static_geometry::prepare_static_models(
            std::mem::take(&mut world.static_model_meshes),
            &world.static_model_instances,
            &world.smodel_lighting_samples,
            map_ids,
            &self.gpu_materials,
            map_key,
        )?;
        let sky_models = crate::static_geometry::prepare_sky_models(
            world.draw.as_mut().expect("drawable world"),
            map_ids,
            &self.gpu_materials,
            map_key,
        )?;
        let compiled = self.task.await?;
        let released = Arc::make_mut(&mut self.catalog).release_compiled_shader_sources();
        diag::info!(
            World,
            "material admission: detached shader bytecode capacity={released} bytes"
        );
        Ok(crate::EarlyPrograms::new(EarlyProgramWork {
            catalog: self.catalog,
            gpu_materials: self.gpu_materials,
            compiled,
            world_draw_rows,
            static_models,
            sky_models,
        }))
    }
}

pub(crate) fn start_early_programs(
    source: &asset_material::MaterialDefinitions,
    progress: &asset_transport::LoadProgress,
    portal_clips: bool,
) -> Result<PendingProgramWork, String> {
    // The runtime generation uses the finalized IDs, not the decoded pixels.
    let catalog = Arc::new(
        asset_material::compile_material_catalog(source).map_err(|error| error.to_string())?,
    );
    let gpu_materials = Arc::new(asset_material::GpuMaterialTable::from_catalog(&catalog)?);
    let worker_catalog = Arc::clone(&catalog);
    let progress = progress.clone();
    let task = crate::spawn_load(async move {
        MaterialProgramCompile::compile(worker_catalog.clone(), &progress, portal_clips)?
            .admit(&worker_catalog, &progress)
    });
    Ok(PendingProgramWork {
        catalog,
        gpu_materials,
        task,
    })
}
