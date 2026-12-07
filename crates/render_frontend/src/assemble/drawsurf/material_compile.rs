use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use async_task::Task;
use futures_lite::future;

use super::postfx_plan::{POSTFX_TECH_TYPE, POSTFX_VERTEX_TYPE, postfx_compile_location};
use super::sun_shadow::SUN_SHADOW_CASTER_TECH;
use super::{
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

fn compile_one_job(catalog: &Arc<RuntimeMaterialCatalog>, job: CompileJob) -> PassOutcome {
    let Some(pass) =
        RuntimeProgramRegistry::catalog_pass(catalog, TechType(job.tech), job.set_i, job.pass_i)
    else {
        return PassOutcome::Missing;
    };
    match RuntimeProgramPort::compile(catalog, pass, job.vertex_type) {
        Ok(port) => PassOutcome::Port {
            tech: job.tech,
            port: Arc::new(port),
        },
        Err(cause) => PassOutcome::Refused {
            tech: job.tech,
            vertex_type: job.vertex_type,
            key: cause.census_key(),
        },
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
enum CookedPortOutcome {
    Missing,
    Port(super::material_runtime::CookedProgramPort),
    Refused(String),
}

fn cooked_ports_key(catalog: &RuntimeMaterialCatalog, unique: &[(CompileJob, u32)]) -> Option<String> {
    let source = catalog.parts().source_key.as_ref()?;
    let jobs = bincode::serialize(unique).ok()?;
    let uber = [u8::from(asset_material::runtime::uber::uber_shaders_enabled())];
    Some(asset_transport::artifact_cache::cooked_key("compiled_ports_v2", &[source.as_bytes(), &uber, &jobs]))
}

fn restore_cooked_ports(
    key: &str,
    catalog: &Arc<RuntimeMaterialCatalog>,
    unique: &[(CompileJob, u32)],
) -> Option<Vec<PassOutcome>> {
    if asset_transport::iwpack::selected_pack_active() && !asset_transport::iwpack::selected_contains("compiled_ports", key) {
        return None;
    }
    let bytes = asset_transport::cooked_bundle::MappedCache::open("compiled_ports", key)?;
    let rows: Vec<CookedPortOutcome> = bincode::deserialize(&bytes).ok()?;
    if rows.len() != unique.len() {
        return None;
    }
    rows.into_iter().zip(unique).map(|(row, &(job, _))| {
        Some(match row {
            CookedPortOutcome::Missing => PassOutcome::Missing,
            CookedPortOutcome::Refused(key) => PassOutcome::Refused {
                tech: job.tech, vertex_type: job.vertex_type, key,
            },
            CookedPortOutcome::Port(row) => {
                let pass = RuntimeProgramRegistry::catalog_pass(catalog, TechType(job.tech), job.set_i, job.pass_i)?;
                PassOutcome::Port { tech: job.tech, port: Arc::new(row.restore(catalog, pass, job.vertex_type)?) }
            }
        })
    }).collect()
}

fn record_cooked_ports(key: &str, outcomes: &[PassOutcome]) {
    let rows: Vec<_> = outcomes.iter().map(|outcome| match outcome {
        PassOutcome::Missing => CookedPortOutcome::Missing,
        PassOutcome::Port { port, .. } => CookedPortOutcome::Port(super::material_runtime::CookedProgramPort::capture(port)),
        PassOutcome::Refused { key, .. } => CookedPortOutcome::Refused(key.clone()),
    }).collect();
    match bincode::serialize(&rows) {
        Ok(bytes) => {
            if let Err(error) = asset_transport::cache_put("compiled_ports", key, &bytes) {
                diag::warn!(World, "compiled port cache store: {error}");
            }
        },
        Err(error) => diag::warn!(World, "compiled port cache encode: {error}"),
    }
}

/// Compile every job, in chunks, on the load pool.
///
/// The pool's workers already exist and hold the process affinity; a thread
/// spawned here would inherit the coordinator's narrower one instead.
///
/// Indexed Rayon chunks preserve order even if work finishes out of order.
/// The shared pool owns the workers, including when the coordinator is
/// already running inside that pool.
fn compile_jobs_parallel(
    catalog: Arc<RuntimeMaterialCatalog>,
    jobs: Vec<CompileJob>,
    progress: Arc<AtomicU32>,
    stage: Option<&asset_transport::StageHandle>,
) -> Vec<PassOutcome> {
    if jobs.is_empty() {
        return Vec::new();
    }
    let mut unique = Vec::<(CompileJob, u32)>::new();
    let mut indices = Vec::with_capacity(jobs.len());
    let mut by_pass = HashMap::new();
    for &job in &jobs {
        let pass = RuntimeProgramRegistry::catalog_pass(
            &catalog,
            TechType(job.tech),
            job.set_i,
            job.pass_i,
        );
        let index = if let Some(pass) = pass {
            let key = PortId::from_pass(pass, job.vertex_type);
            if let Some(port_id) = key {
                *by_pass.entry(port_id).or_insert_with(|| {
                    unique.push((job, 0));
                    unique.len() - 1
                })
            } else {
                unique.push((job, 0));
                unique.len() - 1
            }
        } else {
            unique.push((job, 0));
            unique.len() - 1
        };
        unique[index].1 += 1;
        indices.push(index);
    }
    let nthreads = assets::load_workers().clamp(1, unique.len());
    let chunk_len = unique.len().div_ceil(nthreads * 16);

    let cache_key = cooked_ports_key(&catalog, &unique);
    let outcomes = if let Some(outcomes) = cache_key.as_deref().and_then(|key| restore_cooked_ports(key, &catalog, &unique)) {
        let count = jobs.len() as u32;
        progress.fetch_add(count, Ordering::Relaxed);
        if let Some(stage) = stage { stage.advance(u64::from(count)); }
        diag::info!(World, "compiled ports: restored {} resident ABI/source rows", outcomes.len());
        outcomes
    } else if asset_transport::iwpack::selected_pack_active() {
        diag::error!(World, "selected iwpack has no valid compiled_ports product; recook this map");
        let count = jobs.len() as u32;
        progress.fetch_add(count, Ordering::Relaxed);
        if let Some(stage) = stage { stage.advance(u64::from(count)); }
        unique.iter().map(|(job, _)| PassOutcome::Refused {
            tech: job.tech,
            vertex_type: job.vertex_type,
            key: "MissingCookedPort".into(),
        }).collect()
    } else {
        use rayon::prelude::*;
        let outcomes: Vec<_> = assets::load_pool()
            .install(|| {
                unique
                    .par_chunks(chunk_len)
                    .map(|chunk| {
                        let mut out = Vec::with_capacity(chunk.len());
                        for &(job, count) in chunk {
                            out.push(compile_one_job(&catalog, job));
                            progress.fetch_add(count, Ordering::Relaxed);
                            if let Some(stage) = stage {
                                stage.advance(u64::from(count));
                            }
                        }
                        out
                    })
                    .collect::<Vec<_>>()
            })
            .into_iter()
            .flatten()
            .collect();
        if let Some(key) = cache_key.as_deref() {
            record_cooked_ports(key, &outcomes);
        }
        outcomes
    };
    jobs.iter()
        .zip(indices)
        .map(|(job, index)| match outcomes[index].clone() {
            PassOutcome::Port { port, .. } => PassOutcome::Port {
                tech: job.tech,
                port,
            },
            PassOutcome::Refused {
                vertex_type, key, ..
            } => PassOutcome::Refused {
                tech: job.tech,
                vertex_type,
                key,
            },
            PassOutcome::Missing => PassOutcome::Missing,
        })
        .collect()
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
    diag::info!(World, "Material stamp iw4={} iw5={} t5={} t6={}", stamp[0], stamp[1], stamp[2], stamp[3]);
    match &catalog.parts().sorted_materials {
        super::RuntimeSortedMaterialTable::Ready {
            asset_ids_by_ordinal,
            skipped_n,
            slot_gap_n,
            ..
        } => diag::info!(
            World,
            "drawsurf material generation: READY ordinals={} skipped={skipped_n} slot_gap={slot_gap_n} baked={baked_materials}",
            asset_ids_by_ordinal.len()
        ),
        super::RuntimeSortedMaterialTable::BuildFailed(cause) => {
            diag::warn!(
                World,
                "drawsurf material generation: RED build failed: {cause:?}; baked={baked_materials}"
            )
        }
        super::RuntimeSortedMaterialTable::Missing => {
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

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct CompileJob {
    tech: u8,
    vertex_type: u8,
    set_i: usize,
    pass_i: usize,
}

#[derive(Clone)]
enum PassOutcome {
    Missing,
    Port {
        tech: u8,
        port: Arc<RuntimeProgramPort>,
    },
    Refused {
        tech: u8,
        vertex_type: u8,
        key: String,
    },
}

#[derive(Default)]
pub struct MaterialProgramCompile {
    pub(crate) armed: bool,
    jobs: Vec<CompileJob>,
    task: Option<Task<Vec<PassOutcome>>>,
    progress: Option<Arc<AtomicU32>>,
    started: Option<std::time::Instant>,
    load: Option<asset_transport::LoadProgress>,
    /// What the pool workers have computed. It ends when the last job is
    /// computed, which is not when the result is published.
    compile_stage: Option<asset_transport::StageHandle>,
    /// What the main thread has absorbed out of those outcomes. Until a slice
    /// takes an outcome, nothing has been published from it.
    merge_stage: Option<asset_transport::StageHandle>,
    done: u32,
    total: u32,
    port_by_id: HashMap<PortId, usize>,
    pending: Vec<PassOutcome>,
    absorb_at: usize,
    pub(crate) ports: Vec<RuntimeProgramPort>,
    pub(crate) postfx_ports: Vec<PortId>,
    pub(crate) world_causes: BTreeMap<String, u32>,
    pub(crate) packed_causes: BTreeMap<String, u32>,
    pub(crate) pos_tex_causes: BTreeMap<String, u32>,
    pub(crate) postfx_causes: BTreeMap<String, u32>,
    pub(crate) refused_world: usize,
    pub(crate) refused_packed: usize,
    pub(crate) refused_pos_tex: usize,
    pub(crate) refused_postfx: usize,
}

impl MaterialProgramCompile {
    pub fn done(&self) -> u32 {
        if !self.pending.is_empty() {
            return u32::try_from(self.absorb_at).unwrap_or(u32::MAX);
        }
        self.done
    }

    pub fn last_label(&self) -> String {
        if self.task.is_some() {
            format!("pool workers={}", assets::load_workers())
        } else if !self.pending.is_empty() {
            format!("absorb {}/{}", self.absorb_at, self.pending.len())
        } else {
            "done".to_owned()
        }
    }

    pub fn total(&self) -> u32 {
        self.total
    }

    /// Hand both stages back, so the caller ends them where the work is really
    /// over instead of leaving them to a drop.
    pub fn take_stages(
        &mut self,
    ) -> (
        Option<asset_transport::StageHandle>,
        Option<asset_transport::StageHandle>,
    ) {
        (self.compile_stage.take(), self.merge_stage.take())
    }

    pub(crate) fn take_ports(&mut self) -> Vec<RuntimeProgramPort> {
        std::mem::take(&mut self.ports)
    }

    pub(crate) fn is_postfx(&self, id: PortId) -> bool {
        self.postfx_ports.contains(&id)
    }

    fn absorb_one(&mut self, outcome: PassOutcome) {
        match outcome {
            PassOutcome::Missing => {}
            PassOutcome::Port { tech, port } => {
                if tech == POSTFX_TECH_TYPE && !self.postfx_ports.contains(&port.id()) {
                    self.postfx_ports.push(port.id());
                }
                match self.port_by_id.get(&port.id()) {
                    Some(&idx) if self.ports[idx].same_admission_identity(&port) => {}
                    Some(_) => {
                        self.ports.push(Arc::unwrap_or_clone(port));
                    }
                    None => {
                        self.port_by_id.insert(port.id(), self.ports.len());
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

    fn absorb_pending(&mut self, deadline: Option<std::time::Instant>) -> bool {
        const CHUNK: usize = 64;
        let slice_started = std::time::Instant::now();
        while self.absorb_at < self.pending.len() {
            if deadline.is_some_and(|end| std::time::Instant::now() >= end) {
                diag::info!(
                    World,
                    "world spawn compile absorb: {}/{} {:.1}ms (budget)",
                    self.absorb_at,
                    self.pending.len(),
                    slice_started.elapsed().as_secs_f32() * 1000.0
                );
                // One publish per main-thread slice, at the boundary the
                // budget already draws.
                if let Some(stage) = &self.merge_stage {
                    stage.set_completed(self.absorb_at as u64);
                }
                return false;
            }
            let end = (self.absorb_at + CHUNK).min(self.pending.len());
            while self.absorb_at < end {
                let outcome =
                    std::mem::replace(&mut self.pending[self.absorb_at], PassOutcome::Missing);
                self.absorb_at += 1;
                self.absorb_one(outcome);
            }
        }
        diag::info!(
            World,
            "world spawn compile absorb: finished {} ports {:.1}ms",
            self.ports.len(),
            slice_started.elapsed().as_secs_f32() * 1000.0
        );
        let merged = self.pending.len() as u64;
        self.pending = Vec::new();
        self.absorb_at = 0;
        self.done = self.total;
        if let Some(stage) = self.merge_stage.take() {
            stage.set_completed(merged);
            stage.done();
        }
        self.progress = None;
        self.task = None;
        true
    }

    /// Compiled outcomes arrive as one block; publishing them is its own pass
    /// over that block, with its own count.
    fn take_outcomes(&mut self, outcomes: Vec<PassOutcome>) {
        self.finish_compile();
        if let Some(load) = &self.load {
            self.merge_stage = Some(load.begin(
                asset_transport::StageId::ProgramMerge,
                Some(outcomes.len() as u64),
            ));
        }
        self.pending = outcomes;
        self.absorb_at = 0;
    }

    fn finish_compile(&mut self) {
        if let Some(stage) = self.compile_stage.take() {
            stage.set_completed(u64::from(self.total));
            stage.done();
        }
    }

    fn sync_progress(&mut self) {
        if let Some(progress) = &self.progress {
            self.done = progress.load(Ordering::Relaxed);
        }
        if let Some(stage) = &self.compile_stage {
            stage.set_completed(u64::from(self.done));
        }
    }

    pub fn until(
        &mut self,
        catalog: &Arc<RuntimeMaterialCatalog>,
        deadline: Option<std::time::Instant>,
    ) -> bool {
        let paced = deadline.is_some();
        if self.task.is_none() && self.pending.is_empty() && self.done >= self.total && self.armed {
            return true;
        }
        if !self.pending.is_empty() {
            return self.absorb_pending(deadline);
        }
        if self.task.is_none() {
            let jobs = std::mem::take(&mut self.jobs);
            if jobs.is_empty() {
                self.done = self.total;
                self.finish_compile();
                if let Some(load) = &self.load {
                    load.record_skipped(asset_transport::StageId::ProgramMerge);
                }
                return true;
            }
            let catalog = Arc::clone(catalog);
            let progress = Arc::new(AtomicU32::new(0));
            self.progress = Some(Arc::clone(&progress));
            self.started = Some(std::time::Instant::now());
            diag::info!(
                World,
                "world spawn compile pool: jobs={} workers={}",
                self.total,
                assets::load_workers()
            );
            if paced {
                let task =
                    assets::spawn_load(async move {
                        future::yield_now().await;
                        compile_jobs_parallel(catalog, jobs, progress, None)
                    });
                self.task = Some(task);
            } else {
                let outcomes =
                    compile_jobs_parallel(catalog, jobs, progress, self.compile_stage.as_ref());
                let wall_ms = self
                    .started
                    .map(|t| t.elapsed().as_secs_f32() * 1000.0)
                    .unwrap_or(0.0);
                self.take_outcomes(outcomes);
                let _ = self.absorb_pending(None);
                diag::info!(
                    World,
                    "world spawn compile pool: finished jobs={} ports={} {:.1}ms",
                    self.total,
                    self.ports.len(),
                    wall_ms
                );
                return true;
            }
        }
        self.sync_progress();
        let ready = {
            let Some(task) = self.task.as_mut() else {
                return true;
            };
            if paced {
                future::block_on(future::poll_once(task))
            } else {
                Some(future::block_on(task))
            }
        };
        let Some(outcomes) = ready else {
            return false;
        };
        let wall_ms = self
            .started
            .map(|t| t.elapsed().as_secs_f32() * 1000.0)
            .unwrap_or(0.0);
        self.take_outcomes(outcomes);
        self.task = None;
        let absorbed = self.absorb_pending(deadline);
        if absorbed {
            diag::info!(
                World,
                "world spawn compile pool: finished jobs={} ports={} {:.1}ms",
                self.total,
                self.ports.len(),
                wall_ms
            );
        }
        absorbed
    }

    pub fn arm(
        &mut self,
        catalog: &Arc<RuntimeMaterialCatalog>,
        progress: Option<&asset_transport::LoadProgress>,
    ) {
        self.jobs.clear();
        log_catalog_generation(catalog);
        if let Some(stage) = self.merge_stage.take() {
            stage.cancel();
        }
        if let Some(stage) = self.compile_stage.take() {
            stage.cancel();
        }
        self.load = progress.cloned();
        if let Some(progress) = progress {
            self.compile_stage = Some(progress.begin(asset_transport::StageId::Programs, None));
        }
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
        self.total = 0;
        let mut type_hist = std::collections::BTreeMap::<u8, u32>::new();
        let mut pruned_vtypes = 0u32;
        for tech in techs {
            let tech_type = TechType(tech);
            let variants = RuntimeProgramRegistry::catalog_unique_pass_indices_in(
                catalog, tech_type, only_sets,
            );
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
                    self.total = self.total.saturating_add(1);
                    self.jobs.push(CompileJob {
                        tech,
                        vertex_type,
                        set_i,
                        pass_i,
                    });
                }
            }
        }
        for &name in super::postfx_plan::POSTFX_MATERIALS {
            match postfx_compile_location(catalog, name) {
                Ok((set_i, pass_i)) => {
                    *type_hist.entry(POSTFX_VERTEX_TYPE).or_default() += 1;
                    self.total = self.total.saturating_add(1);
                    self.jobs.push(CompileJob {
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
        for &name in super::postfx_plan::GLOW_MATERIALS
            .iter()
            .chain(super::postfx_plan::BLOOD_MATERIALS)
            .chain(super::postfx_plan::WATER_MATERIALS)
        {
            match postfx_compile_location(catalog, name) {
                Ok((set_i, pass_i)) => {
                    *type_hist.entry(POSTFX_VERTEX_TYPE).or_default() += 1;
                    self.total = self.total.saturating_add(1);
                    self.jobs.push(CompileJob {
                        tech: POSTFX_TECH_TYPE,
                        vertex_type: POSTFX_VERTEX_TYPE,
                        set_i,
                        pass_i,
                    });
                }
                Err(super::postfx_plan::PostFxAdmissionRefusal::MaterialMissing) => {}
                Err(cause) => {
                    diag::warn!(
                        World,
                        "2D material compile skipped material={name} cause={cause:?}"
                    );
                }
            }
        }
        self.armed = true;
        self.task = None;
        self.progress = None;
        self.started = None;
        self.done = 0;
        self.ports.clear();
        self.port_by_id.clear();
        self.pending = Vec::new();
        self.absorb_at = 0;
        self.postfx_ports.clear();
        self.world_causes.clear();
        self.packed_causes.clear();
        self.pos_tex_causes.clear();
        self.postfx_causes.clear();
        self.refused_world = 0;
        self.refused_packed = 0;
        self.refused_pos_tex = 0;
        self.refused_postfx = 0;
        if let Some(stage) = &self.compile_stage {
            stage.set_total(u64::from(self.total));
        }
        diag::info!(
            World,
            "world spawn compile armed: jobs={} unique_passes={} pruned_vtypes={pruned_vtypes} vertex_type_hist={type_hist:?}",
            self.jobs.len(),
            self.total
        );
    }
}

/// The runtime generation is shared with scene installation; the task owns no
/// authored material or image payloads, and returns only compiled products.
pub(crate) struct EarlyProgramWork {
    pub catalog: Arc<RuntimeMaterialCatalog>,
    pub task: Task<MaterialProgramCompile>,
}

pub fn register_early_program_compiler() {
    assets::register_early_program_compiler(start_early_programs);
}

fn start_early_programs(
    source: &asset_material::MaterialDefinitions,
    progress: &asset_transport::LoadProgress,
) -> Option<assets::EarlyPrograms> {
    // The runtime generation uses the finalized IDs, not the decoded pixels.
    // A catalog refusal follows the existing install error path instead.
    let catalog = Arc::new(asset_material::compile_material_catalog(source).ok()?);
    let worker_catalog = Arc::clone(&catalog);
    let progress = progress.clone();
    let task = assets::spawn_load(async move {
        let mut compile = MaterialProgramCompile::default();
        compile.arm(&worker_catalog, Some(&progress));
        compile.until(&worker_catalog, None);
        // Also close the empty-plan case here, not at world spawn.
        if let Some(stage) = compile.compile_stage.take() {
            stage.done();
        }
        compile
    });
    Some(assets::EarlyPrograms::new(EarlyProgramWork {
        catalog,
        task,
    }))
}
