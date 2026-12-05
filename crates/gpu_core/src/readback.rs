//! Native asynchronous readback of tightly packed RGBA8 pixels.
use wgpu::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub struct RgbaReadback {
    buffer: Buffer,
    width: u32,
    height: u32,
    row_stride: u32,
    bgra: bool,
}

impl RgbaReadback {
    pub fn record(
        device: &Device,
        encoder: &mut CommandEncoder,
        texture: &Texture,
    ) -> Result<Self, &'static str> {
        let bgra = match texture.format() {
            TextureFormat::Rgba8Unorm | TextureFormat::Rgba8UnormSrgb => false,
            TextureFormat::Bgra8Unorm | TextureFormat::Bgra8UnormSrgb => true,
            _ => return Err("readback requires an eight-bit colour texture"),
        };
        let size = texture.size();
        if texture.dimension() != TextureDimension::D2
            || texture.sample_count() != 1
            || size.depth_or_array_layers != 1
            || !texture.usage().contains(TextureUsages::COPY_SRC)
        {
            return Err("readback requires a resolved two dimensional copy source");
        }
        let row_stride = size
            .width
            .checked_mul(4)
            .and_then(|row| row.checked_next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT))
            .ok_or("readback row exceeds limit")?;
        let bytes = u64::from(row_stride) * u64::from(size.height);
        if bytes > device.limits().max_buffer_size {
            return Err("readback exceeds device buffer limit");
        }
        let buffer = device.create_buffer(&BufferDescriptor {
            label: Some("native RGBA readback"),
            size: bytes,
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row_stride),
                    rows_per_image: Some(size.height),
                },
            },
            size,
        );
        Ok(Self {
            buffer,
            width: size.width,
            height: size.height,
            row_stride,
            bgra,
        })
    }

    /// Call after submitting the encoder. The callback may be invoked by any
    /// thread polling the device; the allocation lives until that invocation.
    pub fn resolve(self, done: impl FnOnce(Result<RgbaFrame, BufferAsyncError>) + Send + 'static) {
        let buffer = self.buffer.clone();
        self.buffer
            .slice(..)
            .map_async(MapMode::Read, move |result| {
                let frame = result.map(|_| {
                    let mapped = buffer
                        .slice(..)
                        .get_mapped_range()
                        .expect("mapped readback");
                    let row_len = self.width as usize * 4;
                    let mut pixels = Vec::with_capacity(row_len * self.height as usize);
                    for row in mapped.chunks_exact(self.row_stride as usize) {
                        pixels.extend_from_slice(&row[..row_len]);
                    }
                    drop(mapped);
                    buffer.unmap();
                    if self.bgra {
                        for pixel in pixels.chunks_exact_mut(4) {
                            pixel.swap(0, 2);
                        }
                    }
                    RgbaFrame {
                        width: self.width,
                        height: self.height,
                        pixels,
                    }
                });
                done(frame);
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn readback_removes_pitch_and_converts_bgra() {
        let instance = Instance::new(InstanceDescriptor::new_without_display_handle());
        let adapter =
            futures_lite::future::block_on(instance.request_adapter(&Default::default())).unwrap();
        let (device, queue) =
            futures_lite::future::block_on(adapter.request_device(&Default::default())).unwrap();
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("readback test"),
            size: Extent3d {
                width: 3,
                height: 2,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Bgra8Unorm,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        drop(encoder.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::RED),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        }));
        let readback = RgbaReadback::record(&device, &mut encoder, &texture).unwrap();
        queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        readback.resolve(move |result| sender.send(result).unwrap());
        device
            .poll(PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(15)),
            })
            .unwrap();
        let frame = receiver
            .recv_timeout(std::time::Duration::from_secs(15))
            .unwrap()
            .unwrap();
        assert_eq!((frame.width, frame.height), (3, 2));
        assert_eq!(frame.pixels, [255, 0, 0, 255].repeat(6));
    }
}
