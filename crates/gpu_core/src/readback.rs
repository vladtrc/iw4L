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
