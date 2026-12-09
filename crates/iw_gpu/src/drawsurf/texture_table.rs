use crate::contracts::NativeDevice;
use std::num::NonZeroU32;

use super::colour_submit::BoundTextureSlots;
use super::gpu_contract::{
    TEXTURE_TABLE_2D_CAPACITY, TEXTURE_TABLE_3D_CAPACITY, TEXTURE_TABLE_CUBE_CAPACITY,
    TEXTURE_TABLE_SAMPLER_CAPACITY,
};
use super::gpu_resources::{
    DecodedSampler, RuntimeUploadedImageRegistry, UploadedTextureBind, UploadedTextureIdentity,
};
use asset_material::runtime::{MaterialGenerationId, SamplerTextureDimension};
use d3d9_sm3::{TEXTURE_TABLE_BINDING_2D, TEXTURE_TABLE_BINDING_3D, TEXTURE_TABLE_BINDING_CUBE};
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use wgpu::{
    BindGroupEntry, BindingResource, Extent3d, Sampler as WgpuSampler, SamplerDescriptor,
    TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
    TextureView as WgpuTextureView, TextureViewDescriptor, TextureViewDimension,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct SamplerKey {
    sampler_state: u8,
    packed_word: u32,
    anisotropy_clamp: u16,
    uses_mipmaps: bool,
}

impl From<&DecodedSampler> for SamplerKey {
    fn from(sampler: &DecodedSampler) -> Self {
        Self {
            sampler_state: sampler.sampler_state,
            packed_word: sampler.packed_word(),
            anisotropy_clamp: sampler.anisotropy_clamp(),
            uses_mipmaps: sampler.uses_mipmaps(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TextureTableRefusal {
    TexturesFull {
        dimension: SamplerTextureDimension,
        capacity: u32,
    },
    SamplersFull {
        capacity: u32,
    },
}

#[derive(Clone, Copy, Debug)]
pub(super) struct TextureTableLimits {
    textures: [u32; 3],
    samplers: u32,
}

impl TextureTableLimits {
    pub fn from_wgpu(limits: &wgpu::Limits) -> Self {
        const MAX_TEXTURES: [u32; 3] = [
            TEXTURE_TABLE_2D_CAPACITY,
            TEXTURE_TABLE_CUBE_CAPACITY,
            TEXTURE_TABLE_3D_CAPACITY,
        ];
        // Binding arrays (entries with `count: Some(_)`) are validated by wgpu
        // strictly against `max_binding_array_elements_per_shader_stage` and
        // `max_binding_array_sampler_elements_per_shader_stage`, not the
        // non-array `max_sampled_textures_per_shader_stage` limit.
        // Slot 0 in every array holds a placeholder view/sampler, so each
        // dimension needs at least 2 slots to admit real resources.
        let array_budget = limits.max_binding_array_elements_per_shader_stage;
        let sampler_budget = limits.max_binding_array_sampler_elements_per_shader_stage;
        assert!(
            array_budget >= 8 && sampler_budget >= 2,
            "retained renderer requires at least 8 binding-array elements and 2 sampler-array elements per chunk"
        );
        let samplers = TEXTURE_TABLE_SAMPLER_CAPACITY
            .min(sampler_budget)
            .min(array_budget - 6);
        let texture_budget = array_budget - samplers;
        let max_texture_sum: u32 = MAX_TEXTURES.iter().sum();
        let textures = if texture_budget >= max_texture_sum {
            MAX_TEXTURES
        } else {
            let mut textures = [2; 3];
            let extra = texture_budget.saturating_sub(6);
            let weight: u64 = MAX_TEXTURES
                .iter()
                .map(|capacity| u64::from(*capacity - 2))
                .sum();
            for (slot, maximum) in textures.iter_mut().zip(MAX_TEXTURES) {
                let share = (u64::from(extra) * u64::from(maximum - 2) / weight) as u32;
                *slot = (*slot + share).min(maximum);
            }
            let mut remaining = texture_budget.saturating_sub(textures.iter().sum());
            let mut lane = 0;
            while remaining > 0 {
                if textures[lane] < MAX_TEXTURES[lane] {
                    textures[lane] += 1;
                    remaining -= 1;
                } else if textures
                    .iter()
                    .zip(MAX_TEXTURES)
                    .all(|(have, max)| have == &max)
                {
                    break;
                }
                lane = (lane + 1) % textures.len();
            }
            textures
        };
        Self { textures, samplers }
    }

    fn texture(self, dimension: SamplerTextureDimension) -> u32 {
        self.textures[dimension_lane(dimension)]
    }
}

pub fn create_layout(
    device: &wgpu::Device,
    descriptor: &crate::resources::pipeline::BindingLayout,
) -> wgpu::BindGroupLayout {
    let limits = TextureTableLimits::from_wgpu(&device.limits());
    let entries: Vec<_> = descriptor
        .entries
        .iter()
        .map(|entry| {
            let count = match (&entry.ty, entry.count) {
                (wgpu::BindingType::Texture { view_dimension, .. }, Some(_)) => {
                    let dimension = match view_dimension {
                        wgpu::TextureViewDimension::D2 => SamplerTextureDimension::D2,
                        wgpu::TextureViewDimension::Cube => SamplerTextureDimension::Cube,
                        wgpu::TextureViewDimension::D3 => SamplerTextureDimension::D3,
                        _ => return *entry,
                    };
                    Some(array_count(limits.texture(dimension)))
                }
                (wgpu::BindingType::Sampler(_), Some(_)) => Some(array_count(limits.samplers)),
                _ => entry.count,
            };
            wgpu::BindGroupLayoutEntry { count, ..*entry }
        })
        .collect();
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(descriptor.label),
        entries: &entries,
    })
}

pub(super) struct TextureTableBinds {
    pub scene: wgpu::BindGroup,
    pub sun_caster: wgpu::BindGroup,
}

struct Placeholders {
    views: [wgpu::TextureView; 3],
    sampler: wgpu::Sampler,
}

#[derive(Default)]
pub(super) struct TextureTableChunks {
    epoch: TableEpoch,
    clear_epoch: u64,
    tables: Vec<ExactTextureTable>,
    spot_views: Option<[WgpuTextureView; 3]>,
}

#[derive(Default)]
pub(super) struct ShadowTextureTable(pub TextureTableChunks);

#[derive(Default)]
pub(super) struct SceneTextureTable(pub TextureTableChunks);

impl Deref for ShadowTextureTable {
    type Target = TextureTableChunks;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for ShadowTextureTable {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Deref for SceneTextureTable {
    type Target = TextureTableChunks;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for SceneTextureTable {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct TableEpoch {
    pub generation: MaterialGenerationId,

    pub replaced_revision: u64,
}

#[derive(Default)]
pub(super) struct ExactTextureTable {
    epoch: TableEpoch,
    views: [Vec<wgpu::TextureView>; 3],
    identities: [Vec<Option<UploadedTextureIdentity>>; 3],
    identity_index: HashMap<(usize, UploadedTextureIdentity), u16>,

    sun_shadow_indices: Vec<u16>,
    samplers: Vec<wgpu::Sampler>,
    sampler_index: HashMap<SamplerKey, u16>,
    placeholders: Option<Placeholders>,
    binds: Option<TextureTableBinds>,

    pub rebuild_n: u32,
}

const fn dimension_lane(dimension: SamplerTextureDimension) -> usize {
    match dimension {
        SamplerTextureDimension::D2 => 0,
        SamplerTextureDimension::Cube => 1,
        SamplerTextureDimension::D3 => 2,
    }
}

impl ExactTextureTable {
    pub fn clear_for_epoch(&mut self, epoch: TableEpoch) {
        self.epoch = epoch;
        for lane in &mut self.views {
            lane.clear();
        }
        for lane in &mut self.identities {
            lane.clear();
        }
        self.identity_index.clear();
        self.sun_shadow_indices.clear();
        self.samplers.clear();
        self.sampler_index.clear();
        self.binds = None;
    }

    /// Refresh existing slots in-place when texture views are replaced (e.g. high-mip
    /// streaming or target resize) so numeric slot addresses stay immutable.
    /// Returns `false` if a resident identity is no longer available and requires a full clear.
    pub fn refresh_in_place(
        &mut self,
        epoch: TableEpoch,
        uploaded: &RuntimeUploadedImageRegistry,
    ) -> bool {
        let mut any_changed = false;
        for (lane_views, lane_ids) in self.views.iter_mut().zip(self.identities.iter()) {
            for (view, id) in lane_views.iter_mut().zip(lane_ids.iter()) {
                let Some(identity) = *id else {
                    continue;
                };
                let Some(current) = uploaded.current_view_for_identity(identity) else {
                    return false;
                };
                if view != current {
                    *view = current.clone();
                    any_changed = true;
                }
            }
        }
        if any_changed {
            self.binds = None;
        }
        self.epoch = epoch;
        true
    }

    fn install_spot_views(&mut self, device: &NativeDevice, views: &[WgpuTextureView; 3]) {
        self.ensure_placeholders(device);
        let identity = UploadedTextureIdentity::Code(super::CODE_TEXTURE_SHADOWMAP_SPOT);
        if !self.identity_index.contains_key(&(0, identity)) {
            assert_eq!(
                self.views[0].len(),
                1,
                "spot slots must precede material slots"
            );
            self.views[0].extend_from_slice(views);
            self.identities[0].extend([Some(identity), None, None]);
            self.identity_index
                .insert((0, identity), SPOT_FALLBACK_INDEX);
            self.binds = None;
        } else if self.views[0][1..4] != *views {
            self.views[0][1..4].clone_from_slice(views);
            self.binds = None;
        }
    }

    fn check_fit(
        &self,
        limits: TextureTableLimits,
        textures: &[UploadedTextureBind],
    ) -> Result<(), TextureTableRefusal> {
        let mut new_ids: [Vec<UploadedTextureIdentity>; 3] = Default::default();
        let mut new_samplers = Vec::<SamplerKey>::new();
        for lane in textures {
            let lane_i = dimension_lane(lane.dimension);
            let key = (lane_i, lane.identity);
            if !self.identity_index.contains_key(&key) && !new_ids[lane_i].contains(&lane.identity)
            {
                new_ids[lane_i].push(lane.identity);
            }
            let key = SamplerKey::from(&lane.sampler);
            if !self.sampler_index.contains_key(&key) && !new_samplers.contains(&key) {
                new_samplers.push(key);
            }
        }
        for (lane, dimension) in [
            SamplerTextureDimension::D2,
            SamplerTextureDimension::Cube,
            SamplerTextureDimension::D3,
        ]
        .into_iter()
        .enumerate()
        {
            let capacity = limits.texture(dimension);
            if self.views[lane].len().max(1) + new_ids[lane].len() > capacity as usize {
                return Err(TextureTableRefusal::TexturesFull {
                    dimension,
                    capacity,
                });
            }
        }
        if self.samplers.len().max(1) + new_samplers.len() > limits.samplers as usize {
            return Err(TextureTableRefusal::SamplersFull {
                capacity: limits.samplers,
            });
        }
        Ok(())
    }

    fn slot_word(
        &mut self,
        device: &NativeDevice,
        limits: TextureTableLimits,
        lane: &UploadedTextureBind,
    ) -> Result<u32, TextureTableRefusal> {
        self.ensure_placeholders(device);
        let lane_i = dimension_lane(lane.dimension);
        let id_key = (lane_i, lane.identity);
        let texture = match self.identity_index.get(&id_key) {
            Some(&index) => {
                if self.views[lane_i][usize::from(index)] != lane.view {
                    self.views[lane_i][usize::from(index)] = lane.view.clone();
                    self.binds = None;
                }
                index
            }
            None => {
                let cap = limits.texture(lane.dimension);
                let index = u32::try_from(self.views[lane_i].len()).expect("table index fits u32");
                if index >= cap {
                    return Err(TextureTableRefusal::TexturesFull {
                        dimension: lane.dimension,
                        capacity: cap,
                    });
                }
                let index = u16::try_from(index).expect("capacities fit the 16-bit slot half");
                self.views[lane_i].push(lane.view.clone());
                self.identities[lane_i].push(Some(lane.identity));
                self.identity_index.insert(id_key, index);
                if lane.identity == UploadedTextureIdentity::Code(super::CODE_TEXTURE_SHADOWMAP_SUN)
                {
                    self.sun_shadow_indices.push(index);
                }
                self.binds = None;
                index
            }
        };
        let key = SamplerKey::from(&lane.sampler);
        let sampler = match self.sampler_index.get(&key) {
            Some(&index) => index,
            None => {
                let index = u32::try_from(self.samplers.len()).expect("table index fits u32");
                if index >= limits.samplers {
                    return Err(TextureTableRefusal::SamplersFull {
                        capacity: limits.samplers,
                    });
                }
                let index = u16::try_from(index).expect("capacities fit the 16-bit slot half");
                self.samplers.push(
                    device
                        .wgpu_device()
                        .create_sampler(&lane.sampler.descriptor()),
                );
                self.sampler_index.insert(key, index);
                self.binds = None;
                index
            }
        };
        Ok(d3d9_sm3::texture_slot_word(texture, sampler))
    }

    pub fn binds(
        &mut self,
        device: &NativeDevice,
        registry: &super::exact_pipeline::ExactPipelineRegistry,
        layout: &crate::resources::pipeline::BindingLayout,
    ) -> &TextureTableBinds {
        self.ensure_placeholders(device);
        if self.binds.is_none() {
            let bgl = registry.texture_bind_group_layout(device, layout);
            let placeholder_2d = self.views[0][0].clone();
            let scene = self.create_bind_group(device, &bgl, "iw4_texture_table_scene", None);
            let sun_caster = if self.sun_shadow_indices.is_empty() {
                scene.clone()
            } else {
                self.create_bind_group(
                    device,
                    &bgl,
                    "iw4_texture_table_sun_caster",
                    Some(&placeholder_2d),
                )
            };
            self.rebuild_n = self.rebuild_n.saturating_add(1);
            self.binds = Some(TextureTableBinds { scene, sun_caster });
        }
        self.binds.as_ref().expect("built above")
    }

    pub fn views_bind_group(
        &mut self,
        device: &NativeDevice,
        bgl: &wgpu::BindGroupLayout,
        label: &'static str,
        views: &[&wgpu::TextureView],
        samplers: &[&wgpu::Sampler],
    ) -> wgpu::BindGroup {
        self.ensure_placeholders(device);
        let placeholders = self.placeholders.as_ref().expect("built above");
        device
            .wgpu_device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: bgl,
                entries: &[
                    BindGroupEntry {
                        binding: TEXTURE_TABLE_BINDING_2D,
                        resource: BindingResource::TextureViewArray(views),
                    },
                    BindGroupEntry {
                        binding: TEXTURE_TABLE_BINDING_CUBE,
                        resource: BindingResource::TextureViewArray(&[&placeholders.views[1]]),
                    },
                    BindGroupEntry {
                        binding: TEXTURE_TABLE_BINDING_3D,
                        resource: BindingResource::TextureViewArray(&[&placeholders.views[2]]),
                    },
                    BindGroupEntry {
                        binding: d3d9_sm3::TEXTURE_TABLE_BINDING_SAMPLERS,
                        resource: BindingResource::SamplerArray(samplers),
                    },
                ],
            })
    }

    fn create_bind_group(
        &self,
        device: &NativeDevice,
        bgl: &wgpu::BindGroupLayout,
        label: &'static str,
        mask_sun_shadow_with: Option<&wgpu::TextureView>,
    ) -> wgpu::BindGroup {
        let mut views_2d: Vec<&WgpuTextureView> = self.views[0].iter().collect();
        if let Some(placeholder) = mask_sun_shadow_with {
            for &index in &self.sun_shadow_indices {
                views_2d[usize::from(index)] = placeholder;
            }
        }
        let views_cube: Vec<&WgpuTextureView> = self.views[1].iter().collect();
        let views_3d: Vec<&WgpuTextureView> = self.views[2].iter().collect();
        let samplers: Vec<&WgpuSampler> = self.samplers.iter().collect();
        device
            .wgpu_device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: bgl,
                entries: &[
                    BindGroupEntry {
                        binding: TEXTURE_TABLE_BINDING_2D,
                        resource: BindingResource::TextureViewArray(&views_2d),
                    },
                    BindGroupEntry {
                        binding: TEXTURE_TABLE_BINDING_CUBE,
                        resource: BindingResource::TextureViewArray(&views_cube),
                    },
                    BindGroupEntry {
                        binding: TEXTURE_TABLE_BINDING_3D,
                        resource: BindingResource::TextureViewArray(&views_3d),
                    },
                    BindGroupEntry {
                        binding: d3d9_sm3::TEXTURE_TABLE_BINDING_SAMPLERS,
                        resource: BindingResource::SamplerArray(&samplers),
                    },
                ],
            })
    }

    fn ensure_placeholders(&mut self, device: &NativeDevice) {
        let placeholders = self.placeholders.get_or_insert_with(|| {
            let make = |label, layers, dimension, view_dimension| {
                let texture = device.wgpu_device().create_texture(&TextureDescriptor {
                    label: Some(label),
                    size: Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: layers,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension,
                    format: TextureFormat::R8Unorm,
                    usage: TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                texture.create_view(&TextureViewDescriptor {
                    label: Some(label),
                    dimension: Some(view_dimension),
                    ..Default::default()
                })
            };
            Placeholders {
                views: [
                    make(
                        "iw4_texture_table_placeholder_2d",
                        1,
                        TextureDimension::D2,
                        TextureViewDimension::D2,
                    ),
                    make(
                        "iw4_texture_table_placeholder_cube",
                        6,
                        TextureDimension::D2,
                        TextureViewDimension::Cube,
                    ),
                    make(
                        "iw4_texture_table_placeholder_3d",
                        1,
                        TextureDimension::D3,
                        TextureViewDimension::D3,
                    ),
                ],
                sampler: device.wgpu_device().create_sampler(&SamplerDescriptor {
                    label: Some("iw4_texture_table_placeholder_sampler"),
                    ..Default::default()
                }),
            }
        });
        for ((lane, ids), view) in self
            .views
            .iter_mut()
            .zip(self.identities.iter_mut())
            .zip(placeholders.views.iter())
        {
            if lane.is_empty() {
                lane.push(view.clone());
                ids.push(None);
            }
        }
        if self.samplers.is_empty() {
            self.samplers.push(placeholders.sampler.clone());
        }
    }
}

// Every camera chunk uses the same three indices. The light buffer is shared
// across chunks, so per-chunk allocation would make its texture indices invalid.
pub(super) const SPOT_FALLBACK_INDEX: u16 = 1;
pub(super) const SPOT_LARGE_INDEX: u16 = 2;
pub(super) const SPOT_SMALL_INDEX: u16 = 3;

impl TextureTableChunks {
    pub fn install_spot_views(
        &mut self,
        device: &NativeDevice,
        uploaded: &RuntimeUploadedImageRegistry,
        camera: bool,
    ) {
        let fallback = uploaded
            .spot_shadow_fallback
            .as_ref()
            .expect("fallback installed");
        let views = [
            fallback.clone(),
            uploaded
                .spot_shadow_rt10
                .as_ref()
                .filter(|_| camera)
                .and_then(|v| v.as_ref().ok())
                .unwrap_or(fallback)
                .clone(),
            uploaded
                .spot_shadow_rt11
                .as_ref()
                .filter(|_| camera)
                .and_then(|v| v.as_ref().ok())
                .unwrap_or(fallback)
                .clone(),
        ];
        // The assignment of lights to these atlas views is deliberately not
        // an epoch: steady frames do not even walk the resident chunks.
        if self.spot_views.as_ref() != Some(&views) {
            self.ensure_non_empty();
            for table in &mut self.tables {
                table.install_spot_views(device, &views);
            }
            self.spot_views = Some(views);
        }
    }

    pub fn epoch(&self) -> TableEpoch {
        self.epoch
    }

    pub fn clear_epoch(&self) -> u64 {
        self.clear_epoch
    }

    pub fn open_epoch(&mut self, epoch: TableEpoch, uploaded: &RuntimeUploadedImageRegistry) {
        if self.epoch == epoch && !self.tables.is_empty() {
            return;
        }
        let mut need_clear = self.epoch.generation != epoch.generation || self.tables.is_empty();
        if !need_clear {
            for table in &mut self.tables {
                if !table.refresh_in_place(epoch, uploaded) {
                    need_clear = true;
                    break;
                }
            }
        }
        if need_clear {
            self.epoch = epoch;
            self.clear_epoch = self.clear_epoch.wrapping_add(1);
            self.tables.clear();
            self.spot_views = None;
            let mut table = ExactTextureTable::default();
            table.clear_for_epoch(epoch);
            self.tables.push(table);
        } else {
            self.epoch = epoch;
        }
    }

    fn ensure_non_empty(&mut self) {
        if self.tables.is_empty() {
            let mut table = ExactTextureTable::default();
            table.clear_for_epoch(self.epoch);
            self.tables.push(table);
        }
    }

    pub fn slot_words(
        &mut self,
        device: &NativeDevice,
        textures: &[UploadedTextureBind],
    ) -> Result<BoundTextureSlots, TextureTableRefusal> {
        self.ensure_non_empty();
        let limits = TextureTableLimits::from_wgpu(&device.wgpu_device().limits());
        if let Some(chunk) = self
            .tables
            .iter()
            .position(|table| table.check_fit(limits, textures).is_ok())
        {
            let words = textures
                .iter()
                .map(|lane| self.tables[chunk].slot_word(device, limits, lane))
                .collect::<Result<Vec<u32>, _>>()?;
            return Ok(BoundTextureSlots {
                chunk: chunk as u32,
                words: Arc::from(words),
            });
        }
        let mut table = ExactTextureTable::default();
        table.clear_for_epoch(self.epoch);
        if let Some(views) = &self.spot_views {
            table.install_spot_views(device, views);
        }
        table.check_fit(limits, textures)?;
        let words = textures
            .iter()
            .map(|lane| table.slot_word(device, limits, lane))
            .collect::<Result<Vec<u32>, _>>()?;
        self.tables.push(table);
        Ok(BoundTextureSlots {
            chunk: (self.tables.len() - 1) as u32,
            words: Arc::from(words),
        })
    }

    fn binds(
        &mut self,
        device: &NativeDevice,
        registry: &super::exact_pipeline::ExactPipelineRegistry,
        layout: &crate::resources::pipeline::BindingLayout,
    ) -> Vec<&TextureTableBinds> {
        self.ensure_non_empty();
        self.tables
            .iter_mut()
            .map(|table| table.binds(device, registry, layout))
            .collect()
    }

    pub fn scene_binds(
        &mut self,
        device: &NativeDevice,
        registry: &super::exact_pipeline::ExactPipelineRegistry,
        layout: &crate::resources::pipeline::BindingLayout,
    ) -> Vec<&wgpu::BindGroup> {
        self.binds(device, registry, layout)
            .into_iter()
            .map(|binds| &binds.scene)
            .collect()
    }

    pub fn sun_binds(
        &mut self,
        device: &NativeDevice,
        registry: &super::exact_pipeline::ExactPipelineRegistry,
        layout: &crate::resources::pipeline::BindingLayout,
    ) -> Vec<&wgpu::BindGroup> {
        self.binds(device, registry, layout)
            .into_iter()
            .map(|binds| &binds.sun_caster)
            .collect()
    }
}

pub(super) fn array_count(count: u32) -> NonZeroU32 {
    NonZeroU32::new(count).expect("texture table capacities are non-zero")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_bindless_ignores_small_non_array_sampled_texture_limit() {
        // Intel ANV / Vulkan reports a small non-bindless sampled texture cap
        // alongside a large binding-array limit; binding arrays only count
        // against the binding-array limits.
        let limits = wgpu::Limits {
            max_sampled_textures_per_shader_stage: 64,
            max_samplers_per_shader_stage: 16,
            max_binding_array_elements_per_shader_stage: 500_000,
            max_binding_array_sampler_elements_per_shader_stage: 2048,
            ..wgpu::Limits::default()
        };
        let table = TextureTableLimits::from_wgpu(&limits);
        assert_eq!(
            table.textures,
            [
                TEXTURE_TABLE_2D_CAPACITY,
                TEXTURE_TABLE_CUBE_CAPACITY,
                TEXTURE_TABLE_3D_CAPACITY,
            ]
        );
        assert_eq!(table.samplers, TEXTURE_TABLE_SAMPLER_CAPACITY);
    }

    #[test]
    fn conservative_limits_keep_real_slots_past_placeholders_in_all_dimensions() {
        let limits = crate::resources::device::retained_renderer_limits();
        let table = TextureTableLimits::from_wgpu(&limits);
        assert!(table.textures[0] >= 2);
        assert!(table.textures[1] >= 2);
        assert!(table.textures[2] >= 2);
        assert!(table.samplers >= 2);
        assert!(
            table.textures.iter().sum::<u32>() + table.samplers
                <= limits.max_binding_array_elements_per_shader_stage
        );
        assert!(table.samplers <= limits.max_binding_array_sampler_elements_per_shader_stage);
    }
}
