use std::collections::BTreeMap;
use std::sync::Arc;

use crate::script::error::Fault;
use crate::script::ir::{Function, IR_VERSION};
use crate::script::profile::catalog::{Builtin, Catalog};
use crate::script::source::{SourceOrigin, SourceResolver};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Site {
    Server,
    Client,
}

pub use asset_core::FamilyId;
#[derive(Clone, Debug)]
pub struct ModuleIdentity {
    pub site: Site,
    pub realm: FamilyId,
    pub module: String,
    pub sha256: [u8; 32],
    pub origin: SourceOrigin,
}

#[derive(Clone, Debug)]
pub struct Program {
    pub(crate) functions: Vec<Function>,
    pub(crate) names: BTreeMap<String, usize>,
    pub(crate) modules: Vec<ModuleIdentity>,
    pub(crate) symbols: Vec<Arc<str>>,
    pub(crate) symbol_ids: BTreeMap<Arc<str>, u32>,
    pub(crate) natives: Vec<Builtin>,
    pub(crate) rules: FamilyId,
    pub(crate) impure_scripts: bool,
}
impl Program {
    pub fn load(
        resolver: &impl SourceResolver,
        roots: &[&str],
        catalog: &Catalog,
    ) -> Result<Self, Fault> {
        super::compiler::compile(resolver, roots, catalog)
    }
    pub fn unresolved(
        resolver: &impl SourceResolver,
        roots: &[&str],
        catalog: &Catalog,
    ) -> Result<BTreeMap<String, std::collections::BTreeSet<String>>, Fault> {
        super::compiler::unresolved(resolver, roots, catalog)
    }
    pub fn modules(&self) -> &[ModuleIdentity] {
        &self.modules
    }
    /// True when the compiled server program links a `maps/createfx/...` module
    /// (i.e. not stripped inside `/# ... #/` dev blocks, as retail MP `_fx.gsc` does
    /// when CreateFX oneshots are owned client-side via `clientSideEffects`).
    pub fn has_createfx_module(&self) -> bool {
        self.modules
            .iter()
            .any(|module| module.module.starts_with("maps/createfx/"))
    }
    pub fn has_impure_scripts(&self) -> bool {
        self.impure_scripts
    }
    pub fn rules(&self) -> FamilyId {
        self.rules
    }
    pub fn function_count(&self) -> usize {
        self.functions.len()
    }
    pub fn native_count(&self) -> usize {
        self.natives.len()
    }
    pub fn animation_references(&self) -> BTreeMap<String, std::collections::BTreeSet<String>> {
        let mut trees = BTreeMap::<String, std::collections::BTreeSet<String>>::new();
        for function in &self.functions {
            for (_, op) in &function.code {
                match op {
                    super::ir::Op::Constant(super::Value::Animation { tree, name }) => {
                        trees
                            .entry(tree.to_string())
                            .or_default()
                            .insert(name.to_string());
                    }
                    super::ir::Op::Constant(super::Value::AnimationTree(tree)) => {
                        trees.entry(tree.to_string()).or_default();
                    }
                    _ => {}
                }
            }
        }
        trees
    }

    pub fn fingerprint(&self) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        let mut digest = Sha256::new();
        digest.update(IR_VERSION.to_le_bytes());
        for module in &self.modules {
            digest.update([module.site as u8]);
            digest.update((module.realm.as_str().len() as u64).to_le_bytes());
            digest.update(module.realm.as_str().as_bytes());
            digest.update([module.origin as u8]);
            digest.update((module.module.len() as u64).to_le_bytes());
            digest.update(module.module.as_bytes());
            digest.update(module.sha256);
        }
        digest.finalize().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::profile::catalog::Catalog;

    #[test]
    fn createfx_module_detected_only_when_linked_outside_dev_blocks() {
        let catalog = Catalog::iw4();
        let dev_only = BTreeMap::from([
            (
                "maps/mp/mp_test_fx".to_owned(),
                "main() {\n/#\nmaps\\createfx\\mp_test_fx::main();\n#/\n}\n".to_owned(),
            ),
            (
                "maps/createfx/mp_test_fx".to_owned(),
                "main() {}\n".to_owned(),
            ),
        ]);
        let mp_prog = Program::load(&dev_only, &["maps/mp/mp_test_fx"], &catalog).unwrap();
        assert!(!mp_prog.has_createfx_module());

        let live = BTreeMap::from([
            (
                "maps/sp_test_fx".to_owned(),
                "main() {\nmaps\\createfx\\sp_test_fx::main();\n}\n".to_owned(),
            ),
            (
                "maps/createfx/sp_test_fx".to_owned(),
                "main() {}\n".to_owned(),
            ),
        ]);
        let sp_prog = Program::load(&live, &["maps/sp_test_fx"], &catalog).unwrap();
        assert!(sp_prog.has_createfx_module());
    }
}
