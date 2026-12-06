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
pub struct TextureUpload<'a, T = Vec<u8>> {
    pub descriptor: wgpu::TextureDescriptor<'a>,
    pub data: Option<T>,
    pub data_order: wgpu::util::TextureDataOrder,
    pub view: Option<wgpu::TextureViewDescriptor<'a>>,
    pub sampler: Option<wgpu::SamplerDescriptor<'a>>,
    pub retain_cpu: bool,
}

/// Owns either the original upload buffer or a shared CPU image owner.
pub struct RetainedTexels(Box<dyn AsRef<[u8]> + Send + Sync>);

impl std::ops::Deref for RetainedTexels {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.0.as_ref().as_ref()
    }
}

pub struct NativeTexture {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub dimension: wgpu::TextureViewDimension,
    pub sampler: wgpu::Sampler,
    pub retained_texels: Option<RetainedTexels>,
    device: wgpu::Device,
}

impl NativeTexture {
    pub fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        upload: TextureUpload<'_>,
    ) -> TextureHandle {
        Self::upload_shared(device, queue, upload)
    }

    /// Upload directly from an owned or shared byte source without copying it.
    /// If CPU retention is requested, the handle keeps the source itself.
    pub fn upload_shared<T: AsRef<[u8]> + Send + Sync + 'static>(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        upload: TextureUpload<'_, T>,
    ) -> TextureHandle {
        let _alloc = diag::alloc_scope(diag::AllocTag::GpuTextures);
        use wgpu::util::DeviceExt;
        let texture = match upload.data.as_ref().map(AsRef::as_ref) {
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
            retained_texels: if upload.retain_cpu {
                upload.data.map(|data| RetainedTexels(Box::new(data)))
            } else {
                None
            },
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
                &self.retained_texels.as_ref().map(|data| data.len()),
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

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct SamplerKey {
    address_mode_u: wgpu::AddressMode,
    address_mode_v: wgpu::AddressMode,
    address_mode_w: wgpu::AddressMode,
    mag_filter: wgpu::FilterMode,
    min_filter: wgpu::FilterMode,
    mipmap_filter: wgpu::MipmapFilterMode,
    lod_min_clamp: u32,
    lod_max_clamp: u32,
    compare: Option<wgpu::CompareFunction>,
    anisotropy_clamp: u16,
    border_color: Option<wgpu::SamplerBorderColor>,
}

impl SamplerKey {
    fn from_desc(desc: &wgpu::SamplerDescriptor<'_>) -> Self {
        Self {
            address_mode_u: desc.address_mode_u,
            address_mode_v: desc.address_mode_v,
            address_mode_w: desc.address_mode_w,
            mag_filter: desc.mag_filter,
            min_filter: desc.min_filter,
            mipmap_filter: desc.mipmap_filter,
            lod_min_clamp: desc.lod_min_clamp.to_bits(),
            lod_max_clamp: desc.lod_max_clamp.to_bits(),
            compare: desc.compare,
            anisotropy_clamp: desc.anisotropy_clamp,
            border_color: desc.border_color,
        }
    }
}

/// Deduplicates `wgpu::Sampler` creation across bulk texture uploads.
#[derive(Default)]
pub struct SamplerCache {
    device: Option<wgpu::Device>,
    by_key: std::collections::HashMap<SamplerKey, wgpu::Sampler>,
}

impl SamplerCache {
    pub fn get_or_create(
        &mut self,
        device: &wgpu::Device,
        desc: Option<wgpu::SamplerDescriptor<'_>>,
    ) -> wgpu::Sampler {
        if self.device.as_ref() != Some(device) {
            self.by_key.clear();
            self.device = Some(device.clone());
        }
        let desc = desc.unwrap_or_else(|| wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let key = SamplerKey::from_desc(&desc);
        self.by_key
            .entry(key)
            .or_insert_with(|| device.create_sampler(&desc))
            .clone()
    }
}

/// Uploads textures using a shared `SamplerCache` (avoiding thousands of
/// redundant Vulkan sampler allocations) and periodically flushes wgpu's
/// internal staging belt so PCIe DMA overlaps with CPU upload prep and peak
/// staging memory stays bounded.
pub struct BatchedTextureUploader<'a> {
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
    samplers: &'a mut SamplerCache,
    pending_bytes: u64,
}

const TEXTURE_UPLOAD_FLUSH_BYTES: u64 = 32 * 1024 * 1024;

impl<'a> BatchedTextureUploader<'a> {
    pub fn new(
        device: &'a wgpu::Device,
        queue: &'a wgpu::Queue,
        samplers: &'a mut SamplerCache,
    ) -> Self {
        Self {
            device,
            queue,
            samplers,
            pending_bytes: 0,
        }
    }

    pub fn push_shared<T: AsRef<[u8]> + Send + Sync + 'static>(
        &mut self,
        upload: TextureUpload<'_, T>,
    ) -> TextureHandle {
        let _alloc = diag::alloc_scope(diag::AllocTag::GpuTextures);
        use wgpu::util::DeviceExt;
        let texture = match upload.data.as_ref().map(AsRef::as_ref) {
            Some(bytes) => {
                self.pending_bytes = self.pending_bytes.saturating_add(bytes.len() as u64);
                self.device.create_texture_with_data(
                    self.queue,
                    &upload.descriptor,
                    upload.data_order,
                    bytes,
                )
            }
            None => self.device.create_texture(&upload.descriptor),
        };
        if self.pending_bytes >= TEXTURE_UPLOAD_FLUSH_BYTES {
            self.flush();
        }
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
        let sampler = self.samplers.get_or_create(self.device, upload.sampler);
        std::sync::Arc::new(NativeTexture {
            texture,
            view,
            dimension,
            sampler,
            retained_texels: if upload.retain_cpu {
                upload.data.map(|data| RetainedTexels(Box::new(data)))
            } else {
                None
            },
            device: self.device.clone(),
        })
    }

    pub fn flush(&mut self) {
        if self.pending_bytes > 0 {
            self.queue.submit(std::iter::empty());
            let _ = self.device.poll(wgpu::PollType::Poll);
            self.pending_bytes = 0;
        }
    }
}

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
    /// Zero-allocation constructor using pre-created sRGB views cached on `ViewTargetStorage`.
    pub fn from_cached_views(
        texture: &'a wgpu::Texture,
        raw: &wgpu::TextureView,
        srgb: &wgpu::TextureView,
        msaa: Option<(&wgpu::TextureView, &wgpu::TextureView)>,
        first: wgpu::Operations<wgpu::Color>,
    ) -> Self {
        Self {
            texture,
            main_raw: raw.clone(),
            main_srgb: srgb.clone(),
            msaa_raw: msaa.map(|(raw, _)| raw.clone()),
            msaa_srgb: msaa.map(|(_, srgb)| srgb.clone()),
            next: std::cell::Cell::new(first),
        }
    }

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
