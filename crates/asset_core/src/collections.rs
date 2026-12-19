//! Stable hashing for runtime caches whose iteration order must not change
//! when the legacy application framework is removed.
use std::hash::BuildHasher;

#[derive(Clone, Copy, Debug, Default)]
pub struct StableHasher;

impl BuildHasher for StableHasher {
    type Hasher = foldhash::fast::FoldHasher<'static>;

    fn build_hasher(&self) -> Self::Hasher {
        // Keep the existing cache seed during the framework migration.
        const STATE: foldhash::fast::FixedState =
            foldhash::fast::FixedState::with_seed(0x95ee04c40326b278);
        STATE.build_hasher()
    }
}

pub type HashMap<K, V> = hashbrown::HashMap<K, V, StableHasher>;
pub type HashSet<K> = hashbrown::HashSet<K, StableHasher>;
