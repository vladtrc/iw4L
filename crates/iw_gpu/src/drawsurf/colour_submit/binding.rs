use crate::contracts::TextureBindIdentity;
use asset_material::runtime::MaterialGenerationId;
use frame::collections::HashMap;
use std::sync::Arc;

#[derive(Clone)]
pub(in crate::drawsurf) struct BoundTextureSlots {
    pub(in crate::drawsurf) chunk: u32,
    pub(in crate::drawsurf) words: Arc<[u32]>,
}

pub(super) type ColourBindingLanes = [HashMap<BoundTextureKey, BoundTextureSlots>; 4];
pub(crate) type ExactColourBindingCache = TextureSlotCache<4>;
pub(crate) type ExactShadowBindingCache = TextureSlotCache<1>;

/// Numeric slot addresses in the current immutable table epoch, not native
/// per-material bind groups. Camera and shadow lanes use one invalidation rule.
pub(crate) struct TextureSlotCache<const N: usize> {
    pub(super) generation: MaterialGenerationId,
    views_revision: u64,
    pub(super) textures: [HashMap<BoundTextureKey, BoundTextureSlots>; N],
}

impl<const N: usize> Default for TextureSlotCache<N> {
    fn default() -> Self {
        Self {
            generation: MaterialGenerationId::default(),
            views_revision: 0,
            textures: std::array::from_fn(|_| HashMap::default()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct BoundTextureKey {
    pub(super) identity: TextureBindIdentity,
    pub(super) spot_shadow_select: Option<u8>,
}

impl<const N: usize> TextureSlotCache<N> {
    pub(super) fn open_epoch(&mut self, generation: MaterialGenerationId, views_revision: u64) {
        if self.generation == generation && self.views_revision == views_revision {
            return;
        }
        self.generation = generation;
        self.views_revision = views_revision;
        for slots in &mut self.textures {
            slots.clear();
        }
    }
}
