//! CPU material program jobs and their cooked products. No renderer or device.
use asset_material::runtime::{
    PortId, RuntimeMaterialCatalog, RuntimeProgramPort, RuntimeProgramRegistry, TechType,
};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct CompileJob {
    pub tech: u8,
    pub vertex_type: u8,
    pub set_i: usize,
    pub pass_i: usize,
}

#[derive(Clone)]
pub enum PassOutcome {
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

fn compile_one_job(
    catalog: &Arc<RuntimeMaterialCatalog>,
    job: CompileJob,
    portal_clips: bool,
) -> PassOutcome {
    let Some(pass) =
        RuntimeProgramRegistry::catalog_pass(catalog, TechType(job.tech), job.set_i, job.pass_i)
    else {
        return PassOutcome::Missing;
    };
    match RuntimeProgramPort::compile(catalog, pass, job.vertex_type, portal_clips) {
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
    Port(asset_material::runtime::CookedProgramPort),
    Refused(String),
}

const PORTS_DOMAIN: &str = "compiled_ports_v5";

fn uber_mode() -> u8 {
    u8::from(asset_material::runtime::uber::uber_shaders_enabled())
}

pub(crate) fn ports_variant() -> String {
    format!("{PORTS_DOMAIN}-uber{}", uber_mode())
}

fn cooked_ports_key(
    catalog: &RuntimeMaterialCatalog,
    unique: &[(CompileJob, u32)],
    portal_clips: bool,
) -> Option<String> {
    let source = catalog.parts().source_key.as_ref()?;
    let jobs = bincode::serialize(unique).ok()?;
    let uber = [uber_mode()];
    // The packed entry ABI is unchanged. Loose WGSL needs a new key after lowering changes.
    let packed =
        asset_transport::iwpack::selected_pack_active() || asset_transport::iwpack::recording();
    Some(asset_transport::artifact_cache::cooked_key(
        match (packed, portal_clips) {
            (true, true) => PORTS_DOMAIN,
            (false, true) => "compiled_ports_v6",
            (true, false) => "compiled_ports_no_portals_v1",
            (false, false) => "compiled_ports_no_portals_v2",
        },
        &[source.as_bytes(), &uber, &jobs],
    ))
}

fn restore_cooked_ports(
    key: &str,
    catalog: &Arc<RuntimeMaterialCatalog>,
    unique: &[(CompileJob, u32)],
) -> Option<Vec<PassOutcome>> {
    let bytes = asset_transport::cooked_bundle::MappedCache::open_optional("compiled_ports", key)?;
    let rows: Vec<CookedPortOutcome> = bincode::deserialize(&bytes).ok()?;
    if rows.len() != unique.len() {
        return None;
    }
    rows.into_iter()
        .zip(unique)
        .map(|(row, &(job, _))| {
            Some(match row {
                CookedPortOutcome::Missing => PassOutcome::Missing,
                CookedPortOutcome::Refused(key) => PassOutcome::Refused {
                    tech: job.tech,
                    vertex_type: job.vertex_type,
                    key,
                },
                CookedPortOutcome::Port(row) => {
                    let pass = RuntimeProgramRegistry::catalog_pass(
                        catalog,
                        TechType(job.tech),
                        job.set_i,
                        job.pass_i,
                    )?;
                    PassOutcome::Port {
                        tech: job.tech,
                        port: Arc::new(row.restore(catalog, pass, job.vertex_type)?),
                    }
                }
            })
        })
        .collect()
}

fn record_cooked_ports(key: &str, outcomes: &[PassOutcome]) -> Result<(), String> {
    let rows: Vec<_> = outcomes
        .iter()
        .map(|outcome| match outcome {
            PassOutcome::Missing => CookedPortOutcome::Missing,
            PassOutcome::Port { port, .. } => {
                CookedPortOutcome::Port(asset_material::runtime::CookedProgramPort::capture(port))
            }
            PassOutcome::Refused { key, .. } => CookedPortOutcome::Refused(key.clone()),
        })
        .collect();
    let bytes = bincode::serialize(&rows)
        .map_err(|error| format!("compiled port cache encode: {error}"))?;
    asset_transport::cache_put("compiled_ports", key, &bytes)
        .map_err(|error| format!("compiled port cache store: {error}"))
}

/// Compile every job, in chunks, on the load pool.
///
/// The pool's workers already exist and hold the process affinity; a thread
/// spawned here would inherit the coordinator's narrower one instead.
///
/// Indexed Rayon chunks preserve order even if work finishes out of order.
/// The shared pool owns the workers, including when the coordinator is
/// already running inside that pool.
pub(crate) fn compile_jobs_parallel(
    catalog: Arc<RuntimeMaterialCatalog>,
    jobs: Vec<CompileJob>,
    stage: &asset_transport::StageHandle,
    portal_clips: bool,
) -> Result<Vec<PassOutcome>, String> {
    if jobs.is_empty() {
        return Ok(Vec::new());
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
    let nthreads = crate::load_workers().clamp(1, unique.len());
    let chunk_len = unique.len().div_ceil(nthreads * 16);

    let cache_key = cooked_ports_key(&catalog, &unique, portal_clips);
    let cached = cache_key
        .as_deref()
        .and_then(|key| restore_cooked_ports(key, &catalog, &unique))
        .or_else(|| {
            // Older packs and loose caches include exit-clip variants for every map.
            if portal_clips || asset_transport::iwpack::recording() {
                return None;
            }
            let key = cooked_ports_key(&catalog, &unique, true)?;
            restore_cooked_ports(&key, &catalog, &unique)
        });
    let outcomes = if let Some(outcomes) = cached {
        let count = jobs.len() as u32;
        stage.advance(u64::from(count));
        diag::info!(
            World,
            "compiled ports: restored {} resident ABI/source rows",
            outcomes.len()
        );
        outcomes
    } else if asset_transport::iwpack::selected_pack_active() {
        return Err("selected iwpack has no valid compiled_ports product; recook required".into());
    } else {
        use rayon::prelude::*;
        let outcomes: Vec<_> = crate::load_pool()
            .install(|| {
                unique
                    .par_chunks(chunk_len)
                    .map(|chunk| {
                        let mut out = Vec::with_capacity(chunk.len());
                        for &(job, count) in chunk {
                            out.push(compile_one_job(&catalog, job, portal_clips));
                            stage.advance(u64::from(count));
                        }
                        out
                    })
                    .collect::<Vec<_>>()
            })
            .into_iter()
            .flatten()
            .collect();
        if let Some(key) = cache_key.as_deref() {
            if let Err(error) = record_cooked_ports(key, &outcomes) {
                if asset_transport::iwpack::recording() {
                    return Err(error);
                }
                diag::warn!(World, "{error}");
            }
        }
        outcomes
    };
    // Record the exact product on both cache hits and fresh compiles.
    if asset_transport::iwpack::recording() {
        let key = cache_key
            .as_deref()
            .ok_or("cannot publish compiled ports without a source identity")?;
        asset_transport::cache_put(
            crate::pack::PACK_IDENTITY_KIND,
            &ports_variant(),
            key.as_bytes(),
        )?;
    }
    Ok(jobs
        .iter()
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
        .collect())
}
