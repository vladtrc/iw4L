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
        Self { texture, view }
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

    pub fn main_texture_format(&self) -> TextureFormat {
        self.storage.key.format
    }

    pub fn sampled_main_texture(&self) -> Option<&Texture> {
        self.storage.multisampled.as_ref().map(|a| &a.texture)
    }

    pub fn sampled_main_texture_view(&self) -> Option<&TextureView> {
        self.storage.multisampled.as_ref().map(|a| &a.view)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn allocation_tracks_post_process_and_frame_clear() {
        let instance = Instance::new(InstanceDescriptor::new_without_display_handle());
        let adapter =
            futures_lite::future::block_on(instance.request_adapter(&Default::default())).unwrap();
        let (device, queue) =
            futures_lite::future::block_on(adapter.request_device(&Default::default())).unwrap();
        let scope = device.push_error_scope(ErrorFilter::Validation);
        let key = ViewTargetKey {
            width: 8,
            height: 8,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::COPY_SRC | TextureUsages::COPY_DST,
            samples: 4,
        };
        let storage = ViewTargetStorage::new(&device, key);
        assert!(storage.matches(&device, key));
        assert!(!storage.matches(&device, ViewTargetKey { width: 16, ..key }));
        let view = storage.view(Some(Color::RED));
        let original = view.main_texture().clone();
        let mut encoder = device.create_command_encoder(&Default::default());
        let attachment = view.get_color_attachment();
        assert_eq!(attachment.ops.load, LoadOp::Clear(Color::RED));
        assert!(attachment.resolve_target.is_some());
        drop(encoder.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(attachment)],
            ..Default::default()
        }));
        assert_eq!(view.get_color_attachment().ops.load, LoadOp::Load);
        let other = storage.view(None);
        let post = view.post_process_write();
        assert_eq!(post.source_texture, &original);
        assert_eq!(other.main_texture(), post.destination_texture);
        encoder.copy_texture_to_texture(
            post.source_texture.as_image_copy(),
            post.destination_texture.as_image_copy(),
            original.size(),
        );
        let attachment = view.get_unsampled_color_attachment();
        assert_eq!(attachment.ops.load, LoadOp::Load);
        assert!(attachment.resolve_target.is_none());
        drop(encoder.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(attachment)],
            ..Default::default()
        }));
        queue.submit([encoder.finish()]);
        let next_frame = storage.view(Some(Color::BLUE));
        assert_eq!(
            next_frame.get_color_attachment().ops.load,
            LoadOp::Clear(Color::BLUE)
        );
        assert_eq!(next_frame.main_texture(), view.main_texture());
        device
            .poll(PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(15)),
            })
            .unwrap();
        assert!(futures_lite::future::block_on(scope.pop()).is_none());
    }
}
