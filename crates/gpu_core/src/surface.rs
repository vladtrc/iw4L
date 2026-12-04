//! Surface configuration, acquisition and explicit presentation ownership.
use wgpu::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SurfaceSettings {
    pub width: u32,
    pub height: u32,
    pub present_mode: PresentMode,
    pub alpha_mode: CompositeAlphaMode,
    pub frame_latency: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AcquireFailure {
    Timeout,
    Occluded,
    Outdated,
    Lost,
    Validation,
}

pub struct SurfaceFrame {
    pub texture: SurfaceTexture,
    pub view: TextureView,
    pub format: TextureFormat,
}

impl SurfaceFrame {
    pub fn present(self, queue: &Queue) {
        queue.present(self.texture);
    }
}

pub struct SurfaceSession {
    surface: Surface<'static>,
    configuration: Option<SurfaceConfiguration>,
    settings: Option<SurfaceSettings>,
    device: Option<Device>,
    reconfigure: bool,
}

impl SurfaceSession {
    pub fn new(surface: Surface<'static>) -> Self {
        Self {
            surface,
            configuration: None,
            settings: None,
            device: None,
            reconfigure: false,
        }
    }

    /// The previous frame and any output views must have been released before
    /// changing the surface configuration.
    pub fn configure(
        &mut self,
        adapter: &Adapter,
        device: &Device,
        settings: SurfaceSettings,
    ) -> Result<bool, &'static str> {
        if settings.width == 0 || settings.height == 0 {
            self.settings = None;
            return Ok(false);
        }
        if self.device.as_ref() == Some(device)
            && self.settings == Some(settings)
            && !self.reconfigure
        {
            return Ok(true);
        }
        let caps = self.surface.get_capabilities(adapter);
        let configuration = select_configuration(&caps, settings)?;
        self.surface.configure(device, &configuration);
        self.configuration = Some(configuration);
        self.settings = Some(settings);
        self.device = Some(device.clone());
        self.reconfigure = false;
        Ok(true)
    }

    pub fn format(&self) -> Option<TextureFormat> {
        self.configuration.as_ref().map(|config| config.format)
    }

    /// Each returned frame must be submitted and presented, or discarded,
    /// before acquiring the next frame.
    pub fn acquire(&mut self) -> Result<SurfaceFrame, AcquireFailure> {
        let Some(configuration) = self.configuration.as_ref() else {
            return Err(AcquireFailure::Outdated);
        };
        let texture = match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(texture) => texture,
            CurrentSurfaceTexture::Suboptimal(texture) => {
                self.reconfigure = true;
                texture
            }
            CurrentSurfaceTexture::Timeout => return Err(AcquireFailure::Timeout),
            CurrentSurfaceTexture::Occluded => return Err(AcquireFailure::Occluded),
            CurrentSurfaceTexture::Outdated => {
                self.reconfigure = true;
                return Err(AcquireFailure::Outdated);
            }
            CurrentSurfaceTexture::Lost => return Err(AcquireFailure::Lost),
            CurrentSurfaceTexture::Validation => return Err(AcquireFailure::Validation),
        };
        let format = configuration.format.add_srgb_suffix();
        let view = texture.texture.create_view(&TextureViewDescriptor {
            format: Some(format),
            ..Default::default()
        });
        Ok(SurfaceFrame {
            texture,
            view,
            format,
        })
    }
}

fn select_configuration(
    caps: &SurfaceCapabilities,
    settings: SurfaceSettings,
) -> Result<SurfaceConfiguration, &'static str> {
    let format = caps
        .formats
        .iter()
        .find(|f| f.is_srgb())
        .or_else(|| caps.formats.first())
        .copied()
        .ok_or("no compatible surface format")?;
    let alpha_mode = if settings.alpha_mode == CompositeAlphaMode::Auto
        || caps.alpha_modes.contains(&settings.alpha_mode)
    {
        settings.alpha_mode
    } else {
        *caps.alpha_modes.first().ok_or("no surface alpha mode")?
    };
    let fallbacks: &[PresentMode] = match settings.present_mode {
        PresentMode::AutoVsync => &[PresentMode::FifoRelaxed, PresentMode::Fifo],
        PresentMode::AutoNoVsync => &[
            PresentMode::Immediate,
            PresentMode::Mailbox,
            PresentMode::Fifo,
        ],
        PresentMode::Mailbox => &[
            PresentMode::Mailbox,
            PresentMode::Immediate,
            PresentMode::Fifo,
        ],
        _ => &[settings.present_mode, PresentMode::Fifo],
    };
    let present_mode = fallbacks
        .iter()
        .copied()
        .find(|mode| caps.present_modes.contains(mode))
        .ok_or("no compatible present mode")?;
    let alternate = format.add_srgb_suffix();
    Ok(SurfaceConfiguration {
        usage: TextureUsages::RENDER_ATTACHMENT,
        format,
        width: settings.width,
        height: settings.height,
        present_mode,
        desired_maximum_frame_latency: settings.frame_latency.max(1),
        alpha_mode,
        view_formats: if alternate == format {
            vec![]
        } else {
            vec![alternate]
        },
        color_space: SurfaceColorSpace::Auto,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_settings_negotiate_format_mode_and_latency() {
        let caps = SurfaceCapabilities {
            formats: vec![TextureFormat::Rgba8Unorm, TextureFormat::Bgra8UnormSrgb],
            present_modes: vec![PresentMode::Fifo, PresentMode::Mailbox],
            alpha_modes: vec![CompositeAlphaMode::Opaque],
            usages: TextureUsages::RENDER_ATTACHMENT,
            format_capabilities: Default::default(),
        };
        let settings = SurfaceSettings {
            width: 640,
            height: 480,
            present_mode: PresentMode::AutoNoVsync,
            alpha_mode: CompositeAlphaMode::PreMultiplied,
            frame_latency: 0,
        };
        let config = select_configuration(&caps, settings).unwrap();
        assert_eq!(config.format, TextureFormat::Bgra8UnormSrgb);
        assert_eq!(config.present_mode, PresentMode::Mailbox);
        assert_eq!(config.alpha_mode, CompositeAlphaMode::Opaque);
        assert_eq!(config.desired_maximum_frame_latency, 1);
        assert!(config.view_formats.is_empty());
        let linear_only = SurfaceCapabilities {
            formats: vec![TextureFormat::Rgba8Unorm],
            ..caps
        };
        let config = select_configuration(&linear_only, settings).unwrap();
        assert_eq!(config.view_formats, [TextureFormat::Rgba8UnormSrgb]);
    }
}

/// Shared output view for a single composed frame. Each attachment call after
/// the first must load the already composed pixels.
#[derive(Clone)]
pub struct OutputAttachment {
    pub view: TextureView,
    pub view_format: TextureFormat,
    written: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl OutputAttachment {
    pub fn new(view: TextureView, view_format: TextureFormat) -> Self {
        Self {
            view,
            view_format,
            written: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    pub fn get_attachment(&self, clear: Option<Color>) -> RenderPassColorAttachment<'_> {
        let first = !self
            .written
            .swap(true, std::sync::atomic::Ordering::Relaxed);
        RenderPassColorAttachment {
            view: &self.view,
            resolve_target: None,
            depth_slice: None,
            ops: Operations {
                load: if first {
                    clear.map_or(LoadOp::Load, LoadOp::Clear)
                } else {
                    LoadOp::Load
                },
                store: StoreOp::Store,
            },
        }
    }

    pub fn needs_present(&self) -> bool {
        self.written.load(std::sync::atomic::Ordering::Relaxed)
    }
}
