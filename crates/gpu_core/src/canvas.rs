//! Native immediate-mode 2D draw list and text renderer.
//! Coordinates are logical pixels; the target is owned by the caller.
use std::collections::HashMap;
use std::sync::{Arc, Weak};

use ab_glyph::{Font, FontArc, Glyph, GlyphId, PxScale, ScaleFont, point};
use bytemuck::{Pod, Zeroable};
use wgpu::*;

use crate::{
    BufferStream,
    texture::{NativeTexture, TextureHandle},
};

#[derive(Clone, Debug)]
pub enum Draw {
    Rect {
        rect: [f32; 4],
        colour: [f32; 4],
    },
    Text {
        origin: [f32; 2],
        size: f32,
        colour: [f32; 4],
        value: String,
    },
    Image {
        rect: [f32; 4],
        tint: [f32; 4],
        texture: TextureHandle,
    },
}

#[derive(Clone, Debug, Default)]
pub struct Canvas {
    pub width: f32,
    pub height: f32,
    pub draws: Vec<Draw>,
}

impl Canvas {
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            draws: Vec::new(),
        }
    }
    pub fn rect(&mut self, rect: [f32; 4], colour: [f32; 4]) {
        self.draws.push(Draw::Rect { rect, colour });
    }
    pub fn text(
        &mut self,
        origin: [f32; 2],
        size: f32,
        colour: [f32; 4],
        value: impl Into<String>,
    ) {
        self.draws.push(Draw::Text {
            origin,
            size,
            colour,
            value: value.into(),
        });
    }
    pub fn image(&mut self, rect: [f32; 4], tint: [f32; 4], texture: TextureHandle) {
        self.draws.push(Draw::Image {
            rect,
            tint,
            texture,
        });
    }
    pub fn is_empty(&self) -> bool {
        self.draws.is_empty()
    }
}

pub fn text_width(font: &FontArc, size: f32, text: &str) -> f32 {
    let font = font.as_scaled(PxScale::from(size));
    text.lines()
        .map(|line| {
            let mut width = 0.0;
            let mut previous = None;
            for c in line.chars() {
                let glyph = font.glyph_id(c);
                if let Some(last) = previous {
                    width += font.kern(last, glyph);
                }
                width += font.h_advance(glyph);
                previous = Some(glyph);
            }
            width
        })
        .fold(0.0, f32::max)
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct Vertex {
    position: [f32; 2],
    uv: [f32; 2],
    colour: [f32; 4],
    conversion: f32,
}

const ATLAS_SIZE: u32 = 1024;

struct AtlasPage {
    texture: Texture,
    bind: BindGroup,
    x: u32,
    y: u32,
    row: u32,
}

impl AtlasPage {
    fn reserve(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        // One transparent texel of padding on all sides avoids sampling a neighbour.
        let w = width.checked_add(2)?;
        let h = height.checked_add(2)?;
        if w > ATLAS_SIZE || h > ATLAS_SIZE {
            return None;
        }
        if self.x + w > ATLAS_SIZE {
            self.x = 0;
            self.y += self.row;
            self.row = 0;
        }
        if self.y + h > ATLAS_SIZE {
            return None;
        }
        let result = (self.x + 1, self.y + 1);
        self.x += w;
        self.row = self.row.max(h);
        Some(result)
    }
}

#[derive(Clone, Copy)]
struct GlyphCell {
    page: usize,
    uv: [f32; 4],
    offset: [f32; 2],
    size: [f32; 2],
}

#[derive(Clone)]
struct Batch {
    bind: BindGroup,
    first: u32,
    count: u32,
}

pub struct CanvasRenderer {
    device: Device,
    font: FontArc,
    layout: BindGroupLayout,
    shader: ShaderModule,
    sampler: Sampler,
    pages: Vec<AtlasPage>,
    glyphs: HashMap<(GlyphId, u16), Option<GlyphCell>>,
    pipelines: HashMap<TextureFormat, RenderPipeline>,
    images: HashMap<usize, (Weak<NativeTexture>, BindGroup)>,
    vertices: Vec<Vertex>,
    batches: Vec<Batch>,
    stream: BufferStream,
}

impl CanvasRenderer {
    pub fn new(device: &Device, queue: &Queue, font: FontArc) -> Self {
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("native canvas texture"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("native canvas"),
            source: ShaderSource::Wgsl(include_str!("canvas.wgsl").into()),
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let mut out = Self {
            device: device.clone(),
            font,
            layout,
            shader,
            sampler,
            pages: Vec::new(),
            glyphs: HashMap::new(),
            pipelines: HashMap::new(),
            images: HashMap::new(),
            vertices: Vec::new(),
            batches: Vec::new(),
            stream: BufferStream::default(),
        };
        let mut page = out.new_page();
        let (x, y) = page.reserve(1, 1).expect("white texel fits");
        debug_assert_eq!((x, y), (1, 1));
        write_pixels(queue, &page.texture, x, y, 1, 1, &[255; 4]);
        out.pages.push(page);
        out
    }

    pub fn belongs_to(&self, device: &Device) -> bool {
        &self.device == device
    }

    fn bind(&self, view: &TextureView, sampler: &Sampler) -> BindGroup {
        self.device.create_bind_group(&BindGroupDescriptor {
            label: Some("native canvas image"),
            layout: &self.layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    fn image_bind(&mut self, texture: &TextureHandle) -> BindGroup {
        let key = Arc::as_ptr(texture) as usize;
        if let Some((owner, bind)) = self.images.get(&key) {
            if owner
                .upgrade()
                .is_some_and(|existing| Arc::ptr_eq(&existing, texture))
            {
                return bind.clone();
            }
        }
        let bind = self.bind(&texture.view, &texture.sampler);
        self.images
            .insert(key, (Arc::downgrade(texture), bind.clone()));
        bind
    }

    fn new_page(&self) -> AtlasPage {
        let texture = self.device.create_texture(&TextureDescriptor {
            label: Some("native canvas glyph atlas"),
            size: Extent3d {
                width: ATLAS_SIZE,
                height: ATLAS_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let bind = self.bind(&view, &self.sampler);
        AtlasPage {
            texture,
            bind,
            x: 0,
            y: 0,
            row: 0,
        }
    }

    fn glyph(&mut self, queue: &Queue, id: GlyphId, qsize: u16) -> Option<GlyphCell> {
        let key = (id, qsize);
        if let Some(cell) = self.glyphs.get(&key) {
            return *cell;
        }
        let cell = (|| {
            let scale = PxScale::from(f32::from(qsize) * 0.25);
            let outlined = self.font.outline_glyph(Glyph {
                id,
                scale,
                position: point(0.0, 0.0),
            })?;
            let bounds = outlined.px_bounds();
            let width = bounds.width() as u32;
            let height = bounds.height() as u32;
            if width == 0 || height == 0 || width + 2 > ATLAS_SIZE || height + 2 > ATLAS_SIZE {
                return None;
            }
            let (page, x, y) = if let Some((x, y)) = self.pages.last_mut()?.reserve(width, height) {
                (self.pages.len() - 1, x, y)
            } else {
                let mut page = self.new_page();
                let (x, y) = page.reserve(width, height)?;
                self.pages.push(page);
                (self.pages.len() - 1, x, y)
            };
            let stride = width + 2;
            let mut rgba = vec![255; (stride * (height + 2) * 4) as usize];
            // Transparent pixels carry white RGB, matching straight-alpha blending.
            for p in rgba.chunks_exact_mut(4) {
                p[3] = 0;
            }
            outlined.draw(|x, y, a| {
                rgba[(((y + 1) * stride + x + 1) * 4 + 3) as usize] =
                    (a.clamp(0.0, 1.0) * 255.0).round() as u8
            });
            write_pixels(
                queue,
                &self.pages[page].texture,
                x - 1,
                y - 1,
                stride,
                height + 2,
                &rgba,
            );
            let d = ATLAS_SIZE as f32;
            Some(GlyphCell {
                page,
                uv: [
                    x as f32 / d,
                    y as f32 / d,
                    (x + width) as f32 / d,
                    (y + height) as f32 / d,
                ],
                offset: [bounds.min.x, bounds.min.y],
                size: [width as f32, height as f32],
            })
        })();
        self.glyphs.insert(key, cell);
        cell
    }

    fn quad(
        &mut self,
        size: [f32; 2],
        rect: [f32; 4],
        uv: [f32; 4],
        colour: [f32; 4],
        conversion: f32,
        bind: BindGroup,
    ) {
        let [x, y, w, h] = rect;
        if w <= 0.0 || h <= 0.0 || !rect.iter().all(|v| v.is_finite()) {
            return;
        }
        let [u0, v0, u1, v1] = uv;
        let xy = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
        let st = [[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
        let first = self.vertices.len() as u32;
        self.vertices.extend([0, 1, 2, 0, 2, 3].map(|i| Vertex {
            position: [
                2.0 * xy[i][0] / size[0] - 1.0,
                1.0 - 2.0 * xy[i][1] / size[1],
            ],
            uv: st[i],
            colour,
            conversion,
        }));
        if let Some(last) = self.batches.last_mut()
            && last.bind == bind
        {
            last.count += 6;
        } else {
            self.batches.push(Batch {
                bind,
                first,
                count: 6,
            });
        }
    }

    fn text(
        &mut self,
        queue: &Queue,
        extent: [f32; 2],
        origin: [f32; 2],
        size: f32,
        colour: [f32; 4],
        text: &str,
    ) {
        if !size.is_finite() || size <= 0.0 {
            return;
        }
        let qsize = (size * 4.0).round().clamp(1.0, 2048.0) as u16;
        let scale = PxScale::from(f32::from(qsize) * 0.25);
        let font = self.font.clone();
        let scaled = font.as_scaled(scale);
        let line_height = scaled.height() + scaled.line_gap();
        let mut x = origin[0];
        let mut baseline = origin[1] + scaled.ascent();
        let mut previous = None;
        for c in text.chars() {
            if c == '\n' {
                x = origin[0];
                baseline += line_height;
                previous = None;
                continue;
            }
            let id = scaled.glyph_id(c);
            if let Some(last) = previous {
                x += scaled.kern(last, id);
            }
            if let Some(cell) = self.glyph(queue, id, qsize) {
                self.quad(
                    extent,
                    [
                        x + cell.offset[0],
                        baseline + cell.offset[1],
                        cell.size[0],
                        cell.size[1],
                    ],
                    cell.uv,
                    colour,
                    0.0,
                    self.pages[cell.page].bind.clone(),
                );
            }
            x += scaled.h_advance(id);
            previous = Some(id);
        }
    }

    fn pipeline(&mut self, format: TextureFormat) -> RenderPipeline {
        self.pipelines.entry(format).or_insert_with(|| {
            let layout = self.device.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: Some("native canvas pipeline"), bind_group_layouts: &[Some(&self.layout)], immediate_size: 0,
            });
            self.device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some("native canvas pipeline"), layout: Some(&layout),
                vertex: VertexState {
                    module: &self.shader, entry_point: Some("vs"),
                    buffers: &[Some(VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: VertexStepMode::Vertex,
                        attributes: &vertex_attr_array![0=>Float32x2, 1=>Float32x2, 2=>Float32x4, 3=>Float32],
                    })], compilation_options: Default::default(),
                },
                fragment: Some(FragmentState {
                    module: &self.shader, entry_point: Some("fs"),
                    targets: &[Some(ColorTargetState { format, blend: Some(BlendState::ALPHA_BLENDING), write_mask: ColorWrites::ALL })],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(), depth_stencil: None, multisample: Default::default(), multiview_mask: None, cache: None,
            })
        }).clone()
    }

    /// Record a full canvas into an existing colour attachment without clearing it.
    pub fn record(
        &mut self,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        target: &TextureView,
        format: TextureFormat,
        canvas: &Canvas,
    ) {
        self.record_layers(queue, encoder, target, format, std::iter::once(canvas));
    }

    /// Composite all owned draw lists using one vertex upload and one pass.
    /// Layers are traversed in their provided order without copying their text
    /// or image handles into a temporary combined canvas.
    pub fn record_layers<'a>(
        &mut self,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        target: &TextureView,
        format: TextureFormat,
        layers: impl IntoIterator<Item = &'a Canvas>,
    ) {
        self.vertices.clear();
        self.batches.clear();
        self.images
            .retain(|_, (owner, _)| owner.strong_count() != 0);
        let colour = |c: [f32; 4]| {
            if format.is_srgb() {
                [
                    srgb_to_linear(c[0]),
                    srgb_to_linear(c[1]),
                    srgb_to_linear(c[2]),
                    c[3],
                ]
            } else {
                c
            }
        };
        let white_uv = [1.5 / ATLAS_SIZE as f32; 4];
        for canvas in layers {
            if canvas.width <= 0.0 || canvas.height <= 0.0 || canvas.is_empty() {
                continue;
            }
            let extent = [canvas.width, canvas.height];
            for draw in &canvas.draws {
                match draw {
                    Draw::Rect { rect, colour: c } => self.quad(
                        extent,
                        *rect,
                        white_uv,
                        colour(*c),
                        0.0,
                        self.pages[0].bind.clone(),
                    ),
                    Draw::Text {
                        origin,
                        size,
                        colour: c,
                        value,
                    } => self.text(queue, extent, *origin, *size, colour(*c), value),
                    Draw::Image {
                        rect,
                        tint,
                        texture,
                    } if texture.belongs_to(&self.device)
                        && texture.dimension == TextureViewDimension::D2
                        && texture.texture.sample_count() == 1 =>
                    {
                        let conversion =
                            match (format.is_srgb(), texture.texture.format().is_srgb()) {
                                (true, false) => 1.0,
                                (false, true) => -1.0,
                                _ => 0.0,
                            };
                        let bind = self.image_bind(texture);
                        self.quad(
                            extent,
                            *rect,
                            [0., 0., 1., 1.],
                            colour(*tint),
                            conversion,
                            bind,
                        );
                    }
                    Draw::Image { .. } => {}
                }
            }
        }
        if self.vertices.is_empty() {
            return;
        }
        let stride = std::mem::size_of::<Vertex>();
        if !self.stream.reserve(
            &self.device,
            "canvas vertices",
            BufferUsages::VERTEX,
            self.vertices.len(),
            stride,
        ) || !self
            .stream
            .write_at(queue, 0, bytemuck::cast_slice(&self.vertices))
        {
            return;
        }
        let pipeline = self.pipeline(format);
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("native canvas"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: Operations {
                    load: LoadOp::Load,
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_vertex_buffer(0, self.stream.buffer().expect("reserved").slice(..));
        for batch in &self.batches {
            pass.set_bind_group(0, &batch.bind, &[]);
            pass.draw(batch.first..batch.first + batch.count, 0..1);
        }
    }
}

fn srgb_to_linear(x: f32) -> f32 {
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

fn write_pixels(
    queue: &Queue,
    texture: &Texture,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    rgba: &[u8],
) {
    queue.write_texture(
        TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: Origin3d { x, y, z: 0 },
            aspect: TextureAspect::All,
        },
        rgba,
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn canvas_draws_rect_and_glyphs() {
        let instance = Instance::new(InstanceDescriptor::new_without_display_handle());
        let adapter =
            futures_lite::future::block_on(instance.request_adapter(&Default::default())).unwrap();
        let (device, queue) =
            futures_lite::future::block_on(adapter.request_device(&Default::default())).unwrap();
        let scope = device.push_error_scope(ErrorFilter::Validation);
        let font = FontArc::try_from_slice(include_bytes!("../../ui/assets/OpenMono-Regular.ttf"))
            .unwrap();
        let mut renderer = CanvasRenderer::new(&device, &queue, font);
        let format = TextureFormat::Rgba8Unorm;
        let target = device.create_texture(&TextureDescriptor {
            label: Some("canvas test target"),
            size: Extent3d {
                width: 64,
                height: 64,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let image = NativeTexture::upload(
            &device,
            &queue,
            crate::texture::TextureUpload {
                descriptor: TextureDescriptor {
                    label: Some("canvas image test"),
                    size: Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format,
                    usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                    view_formats: &[],
                },
                data: Some(vec![0, 255, 0, 255]),
                data_order: Default::default(),
                view: None,
                sampler: None,
                retain_cpu: false,
            },
        );
        let first_bind = renderer.image_bind(&image);
        assert_eq!(first_bind, renderer.image_bind(&image));
        let mut canvas = Canvas::new(64., 64.);
        canvas.rect([0., 0., 64., 64.], [0., 0., 0., 1.]);
        canvas.rect([0., 0., 8., 8.], [1., 0., 0., 1.]);
        canvas.text([12., 12.], 24., [1.; 4], "UI");
        canvas.image([0., 8., 8., 8.], [1.; 4], image.clone());
        let mut overlay = Canvas::new(64., 64.);
        overlay.rect([4., 0., 4., 8.], [0., 0., 1., 1.]);
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.record_layers(
            &queue,
            &mut encoder,
            &target.create_view(&Default::default()),
            format,
            [&canvas, &overlay],
        );
        let buffer = device.create_buffer(&BufferDescriptor {
            label: None,
            size: 64 * 256,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(64),
                },
            },
            target.size(),
        );
        queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (send, recv) = std::sync::mpsc::channel();
        slice.map_async(MapMode::Read, move |result| {
            let _ = send.send(result);
        });
        device
            .poll(PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(15)),
            })
            .unwrap();
        recv.recv_timeout(std::time::Duration::from_secs(15))
            .unwrap()
            .unwrap();
        let data = slice.get_mapped_range().unwrap();
        assert_eq!(&data[..4], &[255, 0, 0, 255]);
        assert_eq!(&data[16..20], &[0, 0, 255, 255]);
        assert_eq!(&data[8 * 256..8 * 256 + 4], &[0, 255, 0, 255]);
        assert!(
            data.chunks_exact(4)
                .any(|p| p[0] > 100 && p[1] > 100 && p[2] > 100),
            "glyph coverage is missing"
        );
        let error = futures_lite::future::block_on(scope.pop());
        assert!(error.is_none(), "{error:?}");
    }
}
