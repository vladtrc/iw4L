//! Offscreen view allocations and post-process rotation, independent of a
//! window, render graph or entity store.
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
};
use wgpu::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ViewTargetKey {
    pub width: u32,
    pub height: u32,
    pub format: TextureFormat,
    pub usage: TextureUsages,
    pub samples: u32,
}

struct Attachment {
    texture: Texture,
    view: TextureView,
    srgb_view: TextureView,
}

impl Attachment {
    fn new(device: &Device, key: ViewTargetKey, label: &str, samples: u32) -> Self {
        let alternate = key.format.add_srgb_suffix();
        let formats = [alternate];
        let texture = device.create_texture(&TextureDescriptor {
            label: Some(label),
            size: Extent3d {
                width: key.width,
                height: key.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: TextureDimension::D2,
            format: key.format,
            usage: if samples > 1 {
                TextureUsages::RENDER_ATTACHMENT
            } else {
                key.usage | TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING
            },
            view_formats: if alternate == key.format {
                &[]
            } else {
                &formats
            },
        });
        let view = texture.create_view(&Default::default());
        let srgb_view = if alternate == key.format {
            view.clone()
        } else {
            texture.create_view(&TextureViewDescriptor {
                label: Some("colour surface sRGB view"),
                format: Some(alternate),
                ..Default::default()
            })
        };
        Self {
            texture,
            view,
            srgb_view,
        }
    }
}

/// Allocation persists across frames; each view gets its own clear policy.
/// Views sharing this allocation also share the post-process rotation.
pub struct ViewTargetStorage {
    device: Device,
    key: ViewTargetKey,
    pair: [Attachment; 2],
    multisampled: Option<Attachment>,
    active: AtomicUsize,
}

impl ViewTargetStorage {
    pub fn new(device: &Device, key: ViewTargetKey) -> Arc<Self> {
        assert!(key.width > 0 && key.height > 0 && key.samples > 0);
        Arc::new(Self {
            device: device.clone(),
            key,
            pair: [
                Attachment::new(device, key, "native view A", 1),
                Attachment::new(device, key, "native view B", 1),
            ],
            multisampled: (key.samples > 1)
                .then(|| Attachment::new(device, key, "native view MSAA", key.samples)),
            active: AtomicUsize::new(0),
        })
    }

    pub fn matches(&self, device: &Device, key: ViewTargetKey) -> bool {
        self.device == *device && self.key == key
    }

    pub fn view(self: &Arc<Self>, clear: Option<Color>) -> NativeViewTarget {
        NativeViewTarget {
            storage: self.clone(),
            clear,
            cleared: [AtomicBool::new(false), AtomicBool::new(false)],
        }
    }
}

/// Frame-local load state, with explicit shared allocation ownership.
pub struct NativeViewTarget {
    storage: Arc<ViewTargetStorage>,
    clear: Option<Color>,
    cleared: [AtomicBool; 2],
}

pub struct PostProcessWrite<'a> {
    pub source: &'a TextureView,
    pub source_texture: &'a Texture,
    pub destination: &'a TextureView,
    pub destination_texture: &'a Texture,
}

impl NativeViewTarget {
    fn active(&self) -> usize {
        self.storage.active.load(Relaxed)
    }

    pub fn main_texture(&self) -> &Texture {
        &self.storage.pair[self.active()].texture
    }

    pub fn main_texture_view(&self) -> &TextureView {
        &self.storage.pair[self.active()].view
    }

    pub fn main_texture_srgb_view(&self) -> &TextureView {
        &self.storage.pair[self.active()].srgb_view
    }

    pub fn main_texture_format(&self) -> TextureFormat {
        self.storage.key.format
    }

    pub fn sampled_main_texture(&self) -> Option<&Texture> {
        self.storage.multisampled.as_ref().map(|a| &a.texture)
    }

    pub fn sampled_main_texture_view(&self) -> Option<&TextureView> {
        self.storage.multisampled.as_ref().map(|a| &a.view)
    }

    pub fn sampled_main_texture_srgb_view(&self) -> Option<&TextureView> {
        self.storage.multisampled.as_ref().map(|a| &a.srgb_view)
    }

    pub fn get_color_attachment(&self) -> RenderPassColorAttachment<'_> {
        self.attachment(true)
    }

    pub fn get_unsampled_color_attachment(&self) -> RenderPassColorAttachment<'_> {
        self.attachment(false)
    }

    fn attachment(&self, sample: bool) -> RenderPassColorAttachment<'_> {
        let active = self.active();
        let resolved = &self.storage.pair[active].view;
        let multisampled = sample.then(|| self.sampled_main_texture_view()).flatten();
        let clear = !self.cleared[active].swap(true, Relaxed);
        RenderPassColorAttachment {
            view: multisampled.unwrap_or(resolved),
            resolve_target: multisampled.map(|_| resolved),
            depth_slice: None,
            ops: Operations {
                load: if clear {
                    self.clear.map_or(LoadOp::Load, LoadOp::Clear)
                } else {
                    LoadOp::Load
                },
                store: StoreOp::Store,
            },
        }
    }

    /// Caller must write the source to the destination before further use.
    pub fn post_process_write(&self) -> PostProcessWrite<'_> {
        let old = self.storage.active.fetch_xor(1, Relaxed);
        let new = old ^ 1;
        self.cleared[new].store(true, Relaxed);
        let source = &self.storage.pair[old];
        let destination = &self.storage.pair[new];
        PostProcessWrite {
            source: &source.view,
            source_texture: &source.texture,
            destination: &destination.view,
            destination_texture: &destination.texture,
        }
    }
}
