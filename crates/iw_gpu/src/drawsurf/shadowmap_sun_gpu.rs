use crate::contracts::NativeDevice;
use wgpu::{
    Extent3d, Texture, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
    TextureView, TextureViewDescriptor,
};

use super::backend::partition::D3dScissorRect;
use crate::contracts::SUN_SHADOW_FORCED_PROFILE;

pub const SHADOWMAP_SUN_COLOR_FORMAT: TextureFormat = TextureFormat::R32Float;

pub const SHADOWMAP_SUN_DEPTH_FORMAT: TextureFormat = TextureFormat::Depth24PlusStencil8;

struct ShadowmapSunGpuTarget {
    _color: Texture,
    color_view: TextureView,
    _depth: Texture,
    depth_view: TextureView,
    width: u32,
    height: u32,
}

#[derive(Default)]
pub(super) struct ShadowmapSunGpu {
    target: Option<ShadowmapSunGpuTarget>,
}

impl ShadowmapSunGpu {
    pub(super) fn depth_view(&self) -> Option<&TextureView> {
        self.target.as_ref().map(|target| &target.depth_view)
    }
}

pub(super) fn ensure_shadowmap_sun_target(
    gpu: &mut ShadowmapSunGpu,
    device: &NativeDevice,
) -> (Option<TextureView>, bool) {
    let profile = SUN_SHADOW_FORCED_PROFILE;
    let width = profile.gpu_width();
    let height = profile.gpu_height();
    let resized = gpu
        .target
        .as_ref()
        .is_none_or(|target| target.width != width || target.height != height);
    if !resized {
        return (
            gpu.target.as_ref().map(|target| target.color_view.clone()),
            false,
        );
    }
    let color = device.wgpu_device().create_texture(&TextureDescriptor {
        label: Some("iw4_shadowmap_sun"),
        size: Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: SHADOWMAP_SUN_COLOR_FORMAT,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let color_view = color.create_view(&TextureViewDescriptor {
        label: Some("iw4_shadowmap_sun_color"),
        ..Default::default()
    });
    let depth = device.wgpu_device().create_texture(&TextureDescriptor {
        label: Some("iw4_shadowmap_sun_depth"),
        size: Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: SHADOWMAP_SUN_DEPTH_FORMAT,
        usage: TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let depth_view = depth.create_view(&TextureViewDescriptor {
        label: Some("iw4_shadowmap_sun_depth"),
        ..Default::default()
    });
    gpu.target = Some(ShadowmapSunGpuTarget {
        _color: color,
        color_view: color_view.clone(),
        _depth: depth,
        depth_view,
        width,
        height,
    });
    (Some(color_view), true)
}

pub fn scissor_xywh(scissor: D3dScissorRect) -> (u32, u32, u32, u32) {
    (
        scissor.left,
        scissor.top,
        scissor.right.saturating_sub(scissor.left),
        scissor.bottom.saturating_sub(scissor.top),
    )
}
