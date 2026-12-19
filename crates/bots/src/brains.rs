use std::sync::{OnceLock, RwLock};

use crate::brain::BotBrain;
use crate::controller::HostController;

/// Default built-in bot brain identifier.
pub const DEFAULT_BRAIN: &str = "default";

/// Registration entry for a selectable [`BotBrain`] implementation.
#[derive(Clone, Copy)]
pub struct BrainSpec {
    pub id: &'static str,
    pub summary: &'static str,
    pub build: fn(u64) -> Box<dyn BotBrain>,
}

fn build_default(seed: u64) -> Box<dyn BotBrain> {
    Box::new(HostController::new(seed))
}

fn registry() -> &'static RwLock<Vec<BrainSpec>> {
    static REGISTRY: OnceLock<RwLock<Vec<BrainSpec>>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        RwLock::new(vec![BrainSpec {
            id: DEFAULT_BRAIN,
            summary: "Built-in IW4L HostController baseline",
            build: build_default,
        }])
    })
}

/// Register an additional [`BotBrain`] implementation (e.g. from `extras/`).
/// Duplicate identifiers (case-insensitive) replace the previous entry.
pub fn register_brain(spec: BrainSpec) {
    let mut list = registry()
        .write()
        .expect("bot brain registry lock poisoned");
    if let Some(existing) = list
        .iter_mut()
        .find(|entry| entry.id.eq_ignore_ascii_case(spec.id))
    {
        *existing = spec;
    } else {
        list.push(spec);
    }
}

/// Register a batch of [`BotBrain`] specifications.
pub fn register_brains(specs: &[BrainSpec]) {
    for &spec in specs {
        register_brain(spec);
    }
}

/// Snapshot of all currently registered bot brains in registration order.
pub fn registered_brains() -> Vec<BrainSpec> {
    registry()
        .read()
        .expect("bot brain registry lock poisoned")
        .clone()
}

/// Instantiate a registered brain by identifier (case-insensitive).
pub fn create_brain(id: &str, seed: u64) -> Option<Box<dyn BotBrain>> {
    let build = {
        let list = registry().read().expect("bot brain registry lock poisoned");
        list.iter()
            .find(|spec| spec.id.eq_ignore_ascii_case(id))
            .map(|spec| spec.build)
    };
    build.map(|f| f(seed))
}

/// Return the canonical identifier for `id` if it is registered.
pub fn resolve_brain_id(id: &str) -> Option<&'static str> {
    let list = registry().read().expect("bot brain registry lock poisoned");
    list.iter()
        .find(|spec| spec.id.eq_ignore_ascii_case(id))
        .map(|spec| spec.id)
}

/// All registered brain identifiers in registration order.
pub fn brain_ids() -> Vec<&'static str> {
    let list = registry().read().expect("bot brain registry lock poisoned");
    list.iter().map(|spec| spec.id).collect()
}
