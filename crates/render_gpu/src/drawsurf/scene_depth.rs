use bevy::camera::NormalizedRenderTarget;
use bevy::camera::{Camera3d, Camera3dDepthLoadOp};
use bevy::prelude::{Commands, Component, Entity, Local, Query, Res};
use bevy::render::camera::ExtractedCamera;
use bevy::render::renderer::RenderDevice;
use bevy::render::view::Msaa;
use gpu_core::texture::{DepthPassLoads, DepthTarget};
use std::collections::{HashMap, HashSet};
use wgpu::*;

pub const SCENE_DEPTH_FORMAT: TextureFormat = TextureFormat::Depth24PlusStencil8;

#[derive(Component)]
pub struct SceneDepthTexture {
    pub texture: Texture,
    attachment: TextureView,
    sampled: TextureView,
    loads: DepthPassLoads,
}

impl SceneDepthTexture {
    pub fn view(&self) -> &TextureView {
        &self.sampled
    }

    pub fn get_attachment(&self, store: StoreOp) -> RenderPassDepthStencilAttachment<'_> {
        self.loads.attachment(&self.attachment, store)
    }
}

#[derive(Default)]
pub(crate) struct SceneDepthAllocations {
    device: Option<wgpu::Device>,
    targets: HashMap<(Option<NormalizedRenderTarget>, u32), DepthTarget>,
}

pub(crate) fn prepare_scene_depth(
    mut commands: Commands,
    device: Res<RenderDevice>,
    mut allocations: Local<SceneDepthAllocations>,
    views: Query<(Entity, &ExtractedCamera, &Camera3d, &Msaa)>,
) {
    let device = device.wgpu_device();
    if allocations.device.as_ref() != Some(device) {
        allocations.targets.clear();
        allocations.device = Some(device.clone());
    }
    let mut live = HashSet::new();
    for (entity, camera, settings, msaa) in &views {
        let Some(size) = camera.physical_target_size else {
            commands.entity(entity).remove::<SceneDepthTexture>();
            continue;
        };
        if size.x == 0 || size.y == 0 {
            commands.entity(entity).remove::<SceneDepthTexture>();
            continue;
        }
        let key = (camera.target.clone(), msaa.samples());
        live.insert(key.clone());
        let target = allocations.targets.entry(key).or_insert_with(|| {
            DepthTarget::new(
                device,
                "scene_depth_stencil",
                size.x,
                size.y,
                msaa.samples(),
                SCENE_DEPTH_FORMAT,
            )
        });
        if target.texture.width() != size.x || target.texture.height() != size.y {
            *target = DepthTarget::new(
                device,
                "scene_depth_stencil",
                size.x,
                size.y,
                msaa.samples(),
                SCENE_DEPTH_FORMAT,
            );
        }
        commands.entity(entity).insert(SceneDepthTexture {
            texture: target.texture.clone(),
            attachment: target.attachment.clone(),
            sampled: target.sampled_depth.clone(),
            loads: DepthPassLoads::new(
                match settings.depth_load_op {
                    Camera3dDepthLoadOp::Clear(value) => Some(value),
                    Camera3dDepthLoadOp::Load => None,
                },
                Some(0),
            ),
        });
    }
    allocations.targets.retain(|key, _| live.contains(key));
}

pub(crate) fn stencil_state(bits: u32) -> StencilState {
    if bits & 0x40 == 0 {
        return StencilState::default();
    }
    let op = |value: u32| match value & 7 {
        0 => StencilOperation::Keep,
        1 => StencilOperation::Zero,
        2 => StencilOperation::Replace,
        3 => StencilOperation::IncrementClamp,
        4 => StencilOperation::DecrementClamp,
        5 => StencilOperation::Invert,
        6 => StencilOperation::IncrementWrap,
        _ => StencilOperation::DecrementWrap,
    };
    let face = |shift: u32| {
        let value = bits >> shift;
        StencilFaceState {
            pass_op: op(value),
            fail_op: op(value >> 3),
            depth_fail_op: op(value >> 6),
            compare: match (value >> 9) & 7 {
                0 => CompareFunction::Never,
                1 => CompareFunction::Less,
                2 => CompareFunction::Equal,
                3 => CompareFunction::LessEqual,
                4 => CompareFunction::Greater,
                5 => CompareFunction::NotEqual,
                6 => CompareFunction::GreaterEqual,
                _ => CompareFunction::Always,
            },
        }
    };
    let front = face(8);
    StencilState {
        front,
        back: if bits & 0x80 != 0 { face(20) } else { front },
        read_mask: 0xff,
        write_mask: 0xff,
    }
}
