//! Native camera state, target routing and projection. The temporary component
//! annotations do not affect its mathematical or GPU-side contract.
use glam::{Mat4, UVec2, Vec2, Vec3};
use gpu_core::colour::Rgba;
use gpu_core::{present::SourceColour, wgpu};
#[cfg(feature = "bevy-compat")]
use runtime_contracts::pose::LocalPose;
use runtime_contracts::{pose::WorldPose, window::NativeWindowId};
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ClearColorConfig {
    #[default]
    Default,
    Custom(Rgba),
    None,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Copy, Debug)]
pub struct ClearColor(pub Rgba);

impl Default for ClearColor {
    fn default() -> Self {
        Self(Rgba::srgb(0.25, 0.25, 0.25))
    }
}

#[derive(Clone, Copy, Debug)]
pub enum CameraOutputMode {
    Write {
        blend_state: Option<wgpu::BlendState>,
        clear_color: ClearColorConfig,
    },
    Skip,
}

impl Default for CameraOutputMode {
    fn default() -> Self {
        Self::Write {
            blend_state: None,
            clear_color: ClearColorConfig::Default,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ManualTextureViewHandle(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderTarget {
    Window,
    TextureView(ManualTextureViewHandle),
    None { size: UVec2 },
}

impl Default for RenderTarget {
    fn default() -> Self {
        Self::Window
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum NormalizedRenderTarget {
    Window(NativeWindowId),
    TextureView(ManualTextureViewHandle),
    None { width: u32, height: u32 },
}

impl RenderTarget {
    pub fn normalize(self, primary: Option<NativeWindowId>) -> Option<NormalizedRenderTarget> {
        match self {
            Self::Window => primary.map(NormalizedRenderTarget::Window),
            Self::TextureView(handle) => Some(NormalizedRenderTarget::TextureView(handle)),
            Self::None { size } => Some(NormalizedRenderTarget::None {
                width: size.x,
                height: size.y,
            }),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Viewport {
    pub physical_position: UVec2,
    pub physical_size: UVec2,
    pub depth: Range<f32>,
}

impl Viewport {
    pub fn clamp_to_size(&mut self, target: UVec2) {
        self.physical_position = self
            .physical_position
            .min(target.saturating_sub(UVec2::ONE));
        self.physical_size = self
            .physical_size
            .min(target.saturating_sub(self.physical_position));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderTargetInfo {
    pub physical_size: UVec2,
    pub scale_factor: f32,
}

#[derive(Clone, Debug)]
pub struct ComputedCameraValues {
    pub clip_from_view: Mat4,
    pub target_info: Option<RenderTargetInfo>,
    pub old_viewport_size: Option<UVec2>,
}

impl Default for ComputedCameraValues {
    fn default() -> Self {
        Self {
            clip_from_view: Mat4::IDENTITY,
            target_info: None,
            old_viewport_size: None,
        }
    }
}

#[cfg_attr(
    feature = "bevy-compat",
    derive(bevy_ecs::prelude::Component),
    require(LocalPose)
)]
#[derive(Clone, Debug)]
pub struct Camera {
    pub target: RenderTarget,
    pub viewport: Option<Viewport>,
    pub order: isize,
    pub is_active: bool,
    pub output_mode: CameraOutputMode,
    pub clear_color: ClearColorConfig,
    pub usage: wgpu::TextureUsages,
    pub source: SourceColour,
    pub hdr: bool,
    pub computed: ComputedCameraValues,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            target: RenderTarget::default(),
            viewport: None,
            order: 0,
            is_active: true,
            output_mode: CameraOutputMode::default(),
            clear_color: ClearColorConfig::Default,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            source: SourceColour::Linear,
            hdr: false,
            computed: ComputedCameraValues::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectionError {
    MissingViewport,
    Behind,
    Clipped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportRect {
    pub min: UVec2,
    pub max: UVec2,
}

impl Camera {
    pub fn physical_target_size(&self) -> Option<UVec2> {
        self.computed.target_info.map(|info| info.physical_size)
    }

    pub fn physical_viewport_size(&self) -> Option<UVec2> {
        let target = self.physical_target_size()?;
        Some(
            self.viewport
                .as_ref()
                .map_or(target, |viewport| viewport.physical_size),
        )
    }

    pub fn physical_viewport_rect(&self) -> Option<ViewportRect> {
        let size = self.physical_viewport_size()?;
        let min = self
            .viewport
            .as_ref()
            .map_or(UVec2::ZERO, |viewport| viewport.physical_position);
        Some(ViewportRect {
            min,
            max: min.saturating_add(size),
        })
    }

    pub fn logical_viewport_size(&self) -> Option<Vec2> {
        let scale = self.computed.target_info?.scale_factor;
        (scale > 0.0).then_some(self.physical_viewport_size()?.as_vec2() / scale)
    }

    pub fn clip_from_view(&self) -> Mat4 {
        self.computed.clip_from_view
    }

    pub fn world_to_viewport(
        &self,
        transform: &WorldPose,
        position: Vec3,
    ) -> Result<Vec2, ProjectionError> {
        self.project_world_pose(*transform, position)
    }

    pub fn project_world_pose(
        &self,
        pose: WorldPose,
        position: Vec3,
    ) -> Result<Vec2, ProjectionError> {
        let size = self
            .logical_viewport_size()
            .ok_or(ProjectionError::MissingViewport)?;
        let scale = self
            .computed
            .target_info
            .ok_or(ProjectionError::MissingViewport)?
            .scale_factor;
        let origin = self.viewport.as_ref().map_or(Vec2::ZERO, |viewport| {
            viewport.physical_position.as_vec2() / scale
        });
        let view_from_world = pose.try_inverse_matrix().ok_or(ProjectionError::Behind)?;
        let clip = self.computed.clip_from_view * view_from_world * position.extend(1.0);
        if !clip.is_finite() || clip.w <= 0.0 {
            return Err(ProjectionError::Behind);
        }
        let ndc = clip.truncate() / clip.w;
        if !(0.0..=1.0).contains(&ndc.z) {
            return Err(ProjectionError::Clipped);
        }
        Ok(origin + Vec2::new(ndc.x + 1.0, 1.0 - ndc.y) * size * 0.5)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PerspectiveProjection {
    pub fov: f32,
    pub near: f32,
    pub far: f32,
    pub aspect_ratio: f32,
}

impl Default for PerspectiveProjection {
    fn default() -> Self {
        Self {
            fov: std::f32::consts::FRAC_PI_4,
            near: 0.1,
            far: 1000.0,
            aspect_ratio: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct OrthographicProjection {
    pub size: Vec2,
    pub near: f32,
    pub far: f32,
}

impl Default for OrthographicProjection {
    fn default() -> Self {
        Self {
            size: Vec2::ONE,
            near: -1000.0,
            far: 1000.0,
        }
    }
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Component))]
#[derive(Clone, Debug)]
pub enum Projection {
    Perspective(PerspectiveProjection),
    Orthographic(OrthographicProjection),
}

impl Default for Projection {
    fn default() -> Self {
        Self::Perspective(PerspectiveProjection::default())
    }
}

impl Projection {
    pub fn orthographic() -> Self {
        Self::Orthographic(OrthographicProjection::default())
    }

    pub fn update(&mut self, width: f32, height: f32) {
        match self {
            Self::Perspective(lens) => lens.aspect_ratio = width / height,
            Self::Orthographic(lens) => lens.size = Vec2::new(width, height),
        }
    }

    pub fn get_clip_from_view(&self) -> Mat4 {
        match self {
            Self::Perspective(lens) => {
                glam::camera::rh::proj::directx::perspective_infinite_reverse(
                    lens.fov,
                    lens.aspect_ratio,
                    lens.near,
                )
            }
            Self::Orthographic(lens) => glam::camera::rh::proj::directx::orthographic(
                -lens.size.x * 0.5,
                lens.size.x * 0.5,
                -lens.size.y * 0.5,
                lens.size.y * 0.5,
                lens.far,
                lens.near,
            ),
        }
    }
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Component), require(Camera, Projection = Projection::orthographic()))]
#[derive(Clone, Copy, Debug, Default)]
pub struct Camera2d;

#[cfg_attr(
    feature = "bevy-compat",
    derive(bevy_ecs::prelude::Component),
    require(Camera, Projection)
)]
#[derive(Clone, Copy, Debug)]
pub struct Camera3d {
    pub depth_clear: Option<f32>,
}

impl Default for Camera3d {
    fn default() -> Self {
        Self {
            depth_clear: Some(0.0),
        }
    }
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Component))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SceneVisibility {
    #[default]
    Visible,
    Hidden,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::SystemSet))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CameraUpdateSystems;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_respects_viewport_origin_and_display_scale() {
        let mut camera = Camera::default();
        let mut lens = Projection::default();
        camera.viewport = Some(Viewport {
            physical_position: UVec2::new(100, 80),
            physical_size: UVec2::new(600, 400),
            depth: 0.0..1.0,
        });
        camera.computed.target_info = Some(RenderTargetInfo {
            physical_size: UVec2::new(800, 600),
            scale_factor: 2.0,
        });
        let size = camera.logical_viewport_size().unwrap();
        lens.update(size.x, size.y);
        camera.computed.clip_from_view = lens.get_clip_from_view();
        assert_eq!(size, Vec2::new(300.0, 200.0));
        assert_eq!(
            camera.project_world_pose(WorldPose::IDENTITY, Vec3::new(0.0, 0.0, -1.0)),
            Ok(Vec2::new(200.0, 140.0)),
        );
        assert_eq!(
            camera.project_world_pose(WorldPose::IDENTITY, Vec3::new(0.0, 0.0, 1.0)),
            Err(ProjectionError::Behind),
        );
        assert_eq!(
            camera.project_world_pose(WorldPose::IDENTITY, Vec3::new(0.0, 0.0, -0.05)),
            Err(ProjectionError::Clipped),
        );
    }
}

pub fn gpu_clear_color(color: Rgba, source: SourceColour) -> wgpu::Color {
    color.clear(source)
}
