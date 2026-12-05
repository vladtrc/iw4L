//! Native ownership of a linear colour target and its alternate sRGB view.

pub struct ColourTarget {
    pub texture: wgpu::Texture,
    pub linear: wgpu::TextureView,
    pub srgb: wgpu::TextureView,
}

impl ColourTarget {
    pub fn new(device: &wgpu::Device, label: &str, width: u32, height: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
        });
        let linear = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let srgb = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(wgpu::TextureFormat::Rgba8UnormSrgb),
            ..Default::default()
        });
        Self {
            texture,
            linear,
            srgb,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn native_texture_upload_retains_and_reuses_allocation() {
        use wgpu::*;
        let instance = Instance::new(InstanceDescriptor::new_without_display_handle());
        let adapter = futures_lite::future::block_on(
            instance.request_adapter(&RequestAdapterOptions::default()),
        )
        .unwrap();
        let (device, queue) =
            futures_lite::future::block_on(adapter.request_device(&DeviceDescriptor::default()))
                .unwrap();
        let scope = device.push_error_scope(ErrorFilter::Validation);
        let pixels = vec![1, 2, 3, 255, 4, 5, 6, 255];
        let handle = NativeTexture::upload(
            &device,
            &queue,
            TextureUpload {
                descriptor: TextureDescriptor {
                    label: Some("synthetic uploaded image"),
                    size: Extent3d {
                        width: 2,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format: TextureFormat::Rgba8Unorm,
                    usage: TextureUsages::TEXTURE_BINDING
                        | TextureUsages::COPY_SRC
                        | TextureUsages::COPY_DST,
                    view_formats: &[],
                },
                data: Some(pixels.clone()),
                data_order: Default::default(),
                view: None,
                sampler: None,
                retain_cpu: true,
            },
        );
        assert_eq!(handle.retained_texels.as_deref(), Some(pixels.as_slice()));
        assert!(handle.belongs_to(&device));
        assert_eq!(handle.dimension, TextureViewDimension::D2);
        assert_eq!(handle, handle.clone());
        let buffer = device.create_buffer(&BufferDescriptor {
            label: Some("image readback"),
            size: 256,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            handle.texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(1),
                },
            },
            handle.texture.size(),
        );
        queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (send, receive) = std::sync::mpsc::channel();
        slice.map_async(MapMode::Read, move |result| {
            let _ = send.send(result);
        });
        device
            .poll(PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(15)),
            })
            .unwrap();
        receive
            .recv_timeout(std::time::Duration::from_secs(15))
            .unwrap()
            .unwrap();
        assert_eq!(
            &slice.get_mapped_range().unwrap()[..pixels.len()],
            pixels.as_slice()
        );
        let error = futures_lite::future::block_on(scope.pop());
        assert!(error.is_none(), "{error:?}");
    }

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn depth_attachment_preserves_pending_clear_on_discard() {
        use wgpu::*;
        let instance = Instance::new(InstanceDescriptor::new_without_display_handle());
        let adapter = futures_lite::future::block_on(
            instance.request_adapter(&RequestAdapterOptions::default()),
        )
        .unwrap();
        let (device, queue) =
            futures_lite::future::block_on(adapter.request_device(&DeviceDescriptor::default()))
                .unwrap();
        let scope = device.push_error_scope(ErrorFilter::Validation);
        let target = DepthTarget::new(
            &device,
            "depth test",
            4,
            4,
            1,
            TextureFormat::Depth24PlusStencil8,
        );
        let loads = DepthPassLoads::new(Some(0.0), Some(0));
        let mut encoder = device.create_command_encoder(&Default::default());
        for (store, first) in [
            (StoreOp::Discard, true),
            (StoreOp::Store, true),
            (StoreOp::Store, false),
        ] {
            let attachment = loads.attachment(&target.attachment, store);
            assert_eq!(
                attachment.depth_ops.unwrap().load,
                if first {
                    LoadOp::Clear(0.0)
                } else {
                    LoadOp::Load
                }
            );
            assert_eq!(
                attachment.stencil_ops.unwrap().load,
                if first {
                    LoadOp::Clear(0)
                } else {
                    LoadOp::Load
                }
            );
            drop(encoder.begin_render_pass(&RenderPassDescriptor {
                depth_stencil_attachment: Some(attachment),
                ..Default::default()
            }));
        }
        queue.submit([encoder.finish()]);
        let error = futures_lite::future::block_on(scope.pop());
        assert!(error.is_none(), "{error:?}");
    }

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn colour_target_accepts_both_attachment_formats() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = futures_lite::future::block_on(
            instance.request_adapter(&wgpu::RequestAdapterOptions::default()),
        )
        .expect("native GPU adapter");
        let (device, queue) = futures_lite::future::block_on(
            adapter.request_device(&wgpu::DeviceDescriptor::default()),
        )
        .expect("native device");
        let target = ColourTarget::new(&device, "synthetic colour target", 8, 4);
        assert_eq!(target.texture.width(), 8);
        assert_eq!(target.texture.height(), 4);
        let mut views = std::collections::HashMap::new();
        views.insert(target.linear.clone(), 0);
        views.insert(target.srgb.clone(), 1);
        assert_eq!(views.get(&target.linear.clone()), Some(&0));
        assert_eq!(views.get(&target.srgb.clone()), Some(&1));
        assert_eq!(views.len(), 2);
        let mut encoder = device.create_command_encoder(&Default::default());
        for view in [&target.linear, &target.srgb] {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::GREEN),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        }
        queue.submit([encoder.finish()]);
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(15)),
            })
            .unwrap();
    }
}

/// Depth/stencil allocation shared by passes for one render target.
#[derive(Clone)]
pub struct DepthTarget {
    pub texture: wgpu::Texture,
    pub attachment: wgpu::TextureView,
    pub sampled_depth: wgpu::TextureView,
}

impl DepthTarget {
    pub fn new(
        device: &wgpu::Device,
        label: &str,
        width: u32,
        height: u32,
        samples: u32,
        format: wgpu::TextureFormat,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let attachment = texture.create_view(&Default::default());
        let sampled_depth = texture.create_view(&wgpu::TextureViewDescriptor {
            aspect: wgpu::TextureAspect::DepthOnly,
            ..Default::default()
        });
        Self {
            texture,
            attachment,
            sampled_depth,
        }
    }
}

/// Per-view attachment load policy. Discarding a pass does not consume a pending clear.
pub struct DepthPassLoads {
    depth: Option<f32>,
    depth_pending: std::sync::atomic::AtomicBool,
    stencil: Option<u32>,
    stencil_pending: std::sync::atomic::AtomicBool,
}

impl DepthPassLoads {
    pub fn new(depth: Option<f32>, stencil: Option<u32>) -> Self {
        Self {
            depth,
            depth_pending: std::sync::atomic::AtomicBool::new(depth.is_some()),
            stencil,
            stencil_pending: std::sync::atomic::AtomicBool::new(stencil.is_some()),
        }
    }
    pub fn attachment<'a>(
        &self,
        view: &'a wgpu::TextureView,
        store: wgpu::StoreOp,
    ) -> wgpu::RenderPassDepthStencilAttachment<'a> {
        use std::sync::atomic::Ordering::Relaxed;
        use wgpu::{LoadOp, Operations};
        let consume = store != wgpu::StoreOp::Store;
        let depth = self.depth_pending.fetch_and(consume, Relaxed);
        let stencil = self.stencil_pending.fetch_and(consume, Relaxed);
        wgpu::RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(Operations {
                load: if depth {
                    LoadOp::Clear(self.depth.expect("pending depth clear"))
                } else {
                    LoadOp::Load
                },
                store,
            }),
            stencil_ops: Some(Operations {
                load: if stencil {
                    LoadOp::Clear(self.stencil.expect("pending stencil clear"))
                } else {
                    LoadOp::Load
                },
                store,
            }),
        }
    }
}

/// CPU upload request. Texture ownership goes directly to the native handle,
/// with optional retention of texels for consumers that need a CPU copy.
pub struct TextureUpload<'a> {
    pub descriptor: wgpu::TextureDescriptor<'a>,
    pub data: Option<Vec<u8>>,
    pub data_order: wgpu::util::TextureDataOrder,
    pub view: Option<wgpu::TextureViewDescriptor<'a>>,
    pub sampler: Option<wgpu::SamplerDescriptor<'a>>,
    pub retain_cpu: bool,
}

pub struct NativeTexture {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub dimension: wgpu::TextureViewDimension,
    pub sampler: wgpu::Sampler,
    pub retained_texels: Option<Vec<u8>>,
    device: wgpu::Device,
}

impl NativeTexture {
    pub fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        upload: TextureUpload<'_>,
    ) -> TextureHandle {
        let _alloc = diag::alloc_scope(diag::AllocTag::GpuTextures);
        use wgpu::util::DeviceExt;
        let texture = match upload.data.as_deref() {
            Some(bytes) => {
                device.create_texture_with_data(queue, &upload.descriptor, upload.data_order, bytes)
            }
            None => device.create_texture(&upload.descriptor),
        };
        let dimension = upload
            .view
            .as_ref()
            .and_then(|view| view.dimension)
            .unwrap_or_else(|| match upload.descriptor.dimension {
                wgpu::TextureDimension::D1 => wgpu::TextureViewDimension::D1,
                wgpu::TextureDimension::D2 if upload.descriptor.size.depth_or_array_layers > 1 => {
                    wgpu::TextureViewDimension::D2Array
                }
                wgpu::TextureDimension::D2 => wgpu::TextureViewDimension::D2,
                wgpu::TextureDimension::D3 => wgpu::TextureViewDimension::D3,
            });
        let view = texture.create_view(&upload.view.unwrap_or_default());
        let sampler =
            device.create_sampler(&upload.sampler.unwrap_or_else(|| wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            }));
        std::sync::Arc::new(Self {
            texture,
            view,
            dimension,
            sampler,
            retained_texels: if upload.retain_cpu { upload.data } else { None },
            device: device.clone(),
        })
    }

    pub fn descriptor(&self) -> wgpu::TextureDescriptor<'_> {
        wgpu::TextureDescriptor {
            label: None,
            size: self.texture.size(),
            mip_level_count: self.texture.mip_level_count(),
            sample_count: self.texture.sample_count(),
            dimension: self.texture.dimension(),
            format: self.texture.format(),
            usage: self.texture.usage(),
            view_formats: &[],
        }
    }

    pub fn belongs_to(&self, device: &wgpu::Device) -> bool {
        &self.device == device
    }
}

impl std::fmt::Debug for NativeTexture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeTexture")
            .field("texture", &self.texture)
            .field("dimension", &self.dimension)
            .field(
                "retained_bytes",
                &self.retained_texels.as_ref().map(Vec::len),
            )
            .finish_non_exhaustive()
    }
}

impl PartialEq for NativeTexture {
    fn eq(&self, other: &Self) -> bool {
        self.view == other.view
    }
}
impl Eq for NativeTexture {}
impl std::hash::Hash for NativeTexture {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.view.hash(state);
    }
}

/// Cloning a handle retains the native GPU allocation, not a second upload.
pub type TextureHandle = std::sync::Arc<NativeTexture>;

/// Borrowed native colour surface for one recording sequence. The caller
/// provides the resolved texture (and optional MSAA texture); this value owns
/// the views and consumes the initial attachment load operation exactly once.
pub struct ColourSurface<'a> {
    texture: &'a wgpu::Texture,
    main_raw: wgpu::TextureView,
    main_srgb: wgpu::TextureView,
    msaa_raw: Option<wgpu::TextureView>,
    msaa_srgb: Option<wgpu::TextureView>,
    next: std::cell::Cell<wgpu::Operations<wgpu::Color>>,
}

impl<'a> ColourSurface<'a> {
    pub fn new(
        texture: &'a wgpu::Texture,
        raw: &wgpu::TextureView,
        msaa: Option<(&wgpu::Texture, &wgpu::TextureView)>,
        first: wgpu::Operations<wgpu::Color>,
    ) -> Self {
        let srgb_format = texture.format().add_srgb_suffix();
        let srgb_view = |texture: &wgpu::Texture| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("colour surface sRGB view"),
                format: Some(srgb_format),
                ..Default::default()
            })
        };
        Self {
            texture,
            main_raw: raw.clone(),
            main_srgb: srgb_view(texture),
            msaa_raw: msaa.map(|(_, raw)| raw.clone()),
            msaa_srgb: msaa.map(|(texture, _)| srgb_view(texture)),
            next: std::cell::Cell::new(first),
        }
    }

    pub fn main_texture(&self) -> &wgpu::Texture {
        self.texture
    }
    pub fn main_texture_view(&self) -> &wgpu::TextureView {
        &self.main_raw
    }
    pub fn main_texture_format(&self) -> wgpu::TextureFormat {
        self.texture.format()
    }

    pub fn attachment_views(&self, srgb: bool) -> (&wgpu::TextureView, Option<&wgpu::TextureView>) {
        let (main, msaa) = if srgb {
            (&self.main_srgb, self.msaa_srgb.as_ref())
        } else {
            (&self.main_raw, self.msaa_raw.as_ref())
        };
        if let Some(msaa) = msaa {
            (msaa, Some(main))
        } else {
            (main, None)
        }
    }

    pub fn next_ops(&self) -> wgpu::Operations<wgpu::Color> {
        let current = self.next.get();
        self.next.set(wgpu::Operations {
            load: wgpu::LoadOp::Load,
            store: current.store,
        });
        current
    }
}

#[cfg(test)]
mod colour_surface_tests {
    use super::*;
    use wgpu::*;

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn colour_surface_reuses_views_and_consumes_clear_once() {
        let instance = Instance::new(InstanceDescriptor::new_without_display_handle());
        let adapter =
            futures_lite::future::block_on(instance.request_adapter(&Default::default())).unwrap();
        let (device, queue) =
            futures_lite::future::block_on(adapter.request_device(&Default::default())).unwrap();
        let scope = device.push_error_scope(ErrorFilter::Validation);
        let target = ColourTarget::new(&device, "resolved surface", 4, 4);
        let msaa = device.create_texture(&TextureDescriptor {
            label: Some("msaa surface"),
            size: target.texture.size(),
            mip_level_count: 1,
            sample_count: 4,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[TextureFormat::Rgba8UnormSrgb],
        });
        let msaa_raw = msaa.create_view(&Default::default());
        let first = Operations {
            load: LoadOp::Clear(Color::BLACK),
            store: StoreOp::Store,
        };
        let surface = ColourSurface::new(
            &target.texture,
            &target.linear,
            Some((&msaa, &msaa_raw)),
            first,
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        for (index, srgb) in [false, true, false].into_iter().enumerate() {
            let (view, resolve_target) = surface.attachment_views(srgb);
            let ops = surface.next_ops();
            assert_eq!(ops.load, if index == 0 { first.load } else { LoadOp::Load });
            assert!(resolve_target.is_some());
            let pass = encoder.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view,
                    resolve_target,
                    ops,
                    depth_slice: None,
                })],
                ..Default::default()
            });
            drop(pass);
        }
        assert_eq!(surface.next_ops().load, LoadOp::Load);
        queue.submit([encoder.finish()]);
        let error = futures_lite::future::block_on(scope.pop());
        assert!(error.is_none(), "{error:?}");
    }
}
