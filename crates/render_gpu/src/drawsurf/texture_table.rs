use render_scene::NativeDevice;
use std::num::NonZeroU32;

use super::gpu_contract::{
    TEXTURE_TABLE_2D_CAPACITY, TEXTURE_TABLE_3D_CAPACITY, TEXTURE_TABLE_CUBE_CAPACITY,
    TEXTURE_TABLE_SAMPLER_CAPACITY,
};
use super::gpu_resources::{DecodedSampler, UploadedTextureBind, UploadedTextureIdentity};
use std::ops::{Deref, DerefMut};
use bevy_ecs::prelude::*;
use d3d9_sm3::{TEXTURE_TABLE_BINDING_2D, TEXTURE_TABLE_BINDING_3D, TEXTURE_TABLE_BINDING_CUBE};
use render_material::{MaterialGenerationId, SamplerTextureDimension};
use std::collections::HashMap;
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

pub(super) struct TextureTableBinds {
    pub scene: wgpu::BindGroup,
    pub sun_caster: wgpu::BindGroup,
}

struct Placeholders {
    views: [wgpu::TextureView; 3],
    sampler: wgpu::Sampler,
}

#[derive(Resource, Default)]
pub(super) struct ShadowTextureTable(pub ExactTextureTable);

#[derive(Resource, Default)]
pub(super) struct SceneTextureTables(pub [ExactTextureTable; 4]);

impl Deref for ShadowTextureTable {
    type Target = ExactTextureTable;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for ShadowTextureTable {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Deref for SceneTextureTables {
    type Target = [ExactTextureTable; 4];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for SceneTextureTables {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}


pub(super) fn scene_table_index(after_scene_resolve: bool, srgb_write: bool) -> usize {
    usize::from(after_scene_resolve) * 2 + usize::from(srgb_write)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct TableEpoch {
    pub generation: MaterialGenerationId,

    pub replaced_revision: u64,
}

#[derive(Resource, Default)]
pub(super) struct ExactTextureTable {
    epoch: TableEpoch,
    views: [Vec<wgpu::TextureView>; 3],
    view_index: HashMap<(usize, wgpu::TextureView), u16>,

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

const fn capacity(dimension: SamplerTextureDimension) -> u32 {
    match dimension {
        SamplerTextureDimension::D2 => TEXTURE_TABLE_2D_CAPACITY,
        SamplerTextureDimension::Cube => TEXTURE_TABLE_CUBE_CAPACITY,
        SamplerTextureDimension::D3 => TEXTURE_TABLE_3D_CAPACITY,
    }
}

impl ExactTextureTable {
    pub fn epoch(&self) -> TableEpoch {
        self.epoch
    }

    pub fn open_epoch(&mut self, epoch: TableEpoch) {
        if self.epoch == epoch {
            return;
        }
        self.epoch = epoch;
        for lane in &mut self.views {
            lane.clear();
        }
        self.view_index.clear();
        self.sun_shadow_indices.clear();
        self.samplers.clear();
        self.sampler_index.clear();
        self.binds = None;
    }

    pub fn slot_word(
        &mut self,
        device: &NativeDevice,
        lane: &UploadedTextureBind,
    ) -> Result<u32, TextureTableRefusal> {
        self.ensure_placeholders(device);
        let lane_i = dimension_lane(lane.dimension);
        let view_key = (lane_i, lane.view.clone());
        let texture = match self.view_index.get(&view_key) {
            Some(&index) => index,
            None => {
                let cap = capacity(lane.dimension);
                let index = u32::try_from(self.views[lane_i].len()).expect("table index fits u32");
                if index >= cap {
                    return Err(TextureTableRefusal::TexturesFull {
                        dimension: lane.dimension,
                        capacity: cap,
                    });
                }
                let index = u16::try_from(index).expect("capacities fit the 16-bit slot half");
                self.views[lane_i].push(view_key.1.clone());
                self.view_index.insert(view_key, index);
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
                if index >= TEXTURE_TABLE_SAMPLER_CAPACITY {
                    return Err(TextureTableRefusal::SamplersFull {
                        capacity: TEXTURE_TABLE_SAMPLER_CAPACITY,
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

    pub fn census(&self) -> (usize, usize, usize, usize) {
        let n = |lane: &[wgpu::TextureView]| lane.len().saturating_sub(1);
        (
            n(&self.views[0]),
            n(&self.views[1]),
            n(&self.views[2]),
            self.samplers.len().saturating_sub(1),
        )
    }

    pub fn binds(
        &mut self,
        device: &NativeDevice,
        registry: &super::exact_pipeline::ExactPipelineRegistry,
        layout: &gpu_core::pipeline::BindingLayout,
    ) -> &TextureTableBinds {
        self.ensure_placeholders(device);
        if self.binds.is_none() {
            let bgl = registry.bind_group_layout(device, layout);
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
        for (lane, view) in self.views.iter_mut().zip(placeholders.views.iter()) {
            if lane.is_empty() {
                lane.push(view.clone());
            }
        }
        if self.samplers.is_empty() {
            self.samplers.push(placeholders.sampler.clone());
        }
    }
}

pub(super) fn array_count(count: u32) -> NonZeroU32 {
    NonZeroU32::new(count).expect("texture table capacities are non-zero")
}
