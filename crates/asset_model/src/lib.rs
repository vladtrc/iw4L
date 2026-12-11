mod families;
pub use families::*;
mod body_catalog;
mod fpv_catalog;
pub mod link;
mod model_kind;
pub mod model_lighting;
mod model_lod;
mod model_skel;
mod packed_vertex;
mod physics;
mod projectile_mesh_catalog;
mod skel_catalog;
mod soldiers;
mod world_weapon_catalog;

pub use asset_core::*;
pub use body_catalog::*;
pub use fpv_catalog::*;
pub use model_kind::*;
pub use model_lighting::*;
pub use model_lod::*;
pub use model_skel::*;
pub use packed_vertex::*;
pub use projectile_mesh_catalog::*;
pub use skel_catalog::*;
pub use soldiers::*;
pub use world_weapon_catalog::*;

mod native_capture;
pub use native_capture::*;

/// Native families share the catalog insertion protocol while supplying their
/// own model decoder and, where necessary, model-selection predicate.
#[macro_export]
macro_rules! impl_native_model_catalog {
    ($family:literal, $method:ident, $stream:path, $strings:path;
        $trait_name:ident for $build:ty => |$s:ident, $g:ident, $st:ident, $m:ident| $decode:block
    ) => {
        pub trait $trait_name {
            fn $method(
                &mut self,
                stream: &$stream,
                strings: &$strings,
                materials: &asset_material::MaterialCatalog,
            );
        }
        impl $trait_name for $build {
            fn $method(
                &mut self,
                $s: &$stream,
                $st: &$strings,
                $m: &asset_material::MaterialCatalog,
            ) {
                let Some($g) = $s.latest_xmodel() else {
                    return;
                };
                let Some(model) = ($decode) else {
                    return;
                };
                self.insert_in(asset_core::FamilyId::new($family), model, Some($m));
            }
        }
    };
}
