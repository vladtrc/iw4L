//! Dynamic physical-resolution vector glyph atlas for HUD/menu `TextRun` quads.
//! Rasterizes glyphs at 1:1 physical screen pixels via `ab_glyph` while
//! preserving IW4 `FontDef` baseline, cap-height, and horizontal advance metrics.

use std::collections::HashMap;
use std::path::Path;

use ab_glyph::{Font, FontArc, PxScale, ScaleFont, point};
use render_gpu::resources::texture::{NativeTexture, TextureHandle, TextureUpload};
use render_gpu::resources::wgpu::{
    AddressMode, Extent3d, FilterMode, MipmapFilterMode, Origin3d, SamplerDescriptor,
    TexelCopyBufferLayout, TexelCopyTextureInfo, TextureAspect, TextureDescriptor,
    TextureDimension, TextureFormat, TextureUsages,
};

use crate::draw2d::VectorGlyphQuad;
use crate::images::HudGpuAccess;

const ATLAS_SIZE: u32 = 1024;
const PADDING: u32 = 4;
const FALLBACK_FONT_BYTES: &[u8] = include_bytes!("../../ui/assets/OpenMono-Regular.ttf");

const SYSTEM_SANS_CANDIDATES: &[&str] = &[
    // Linux (Fedora, Ubuntu, Debian, Arch, NixOS)
    "/usr/share/fonts/adwaita-sans-fonts/AdwaitaSans-Regular.ttf",
    "/usr/share/fonts/google-droid-sans-fonts/DroidSans.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
    "/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    "/usr/share/fonts/noto/NotoSans-Regular.ttf",
    "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
    // Windows
    "C:\\Windows\\Fonts\\segoeui.ttf",
    "C:\\Windows\\Fonts\\arial.ttf",
    // macOS
    "/System/Library/Fonts/Supplemental/Arial.ttf",
    "/System/Library/Fonts/Helvetica.ttc",
];

fn load_ui_font() -> (FontArc, f32) {
    for path in SYSTEM_SANS_CANDIDATES {
        if Path::new(path).is_file()
            && let Ok(bytes) = std::fs::read(path)
            && let Ok(font) = FontArc::try_from_vec(bytes)
            && font.glyph_id('H').0 != 0
            && font.glyph_id('Д').0 != 0
        {
            let ratio = cap_height_ratio(&font);
            return (font, ratio);
        }
    }
    let font = FontArc::try_from_slice(FALLBACK_FONT_BYTES).expect("bundled UI fallback font");
    let ratio = cap_height_ratio(&font);
    (font, ratio)
}

fn cap_height_ratio(font: &FontArc) -> f32 {
    let ref_px = 100.0f32;
    let scaled = font.as_scaled(PxScale::from(ref_px));
    let glyph = scaled
        .glyph_id('H')
        .with_scale_and_position(PxScale::from(ref_px), point(0.0, 0.0));
    if let Some(outlined) = font.outline_glyph(glyph) {
        let h = outlined.px_bounds().height();
        if h > 10.0 {
            return (h / ref_px).clamp(0.45, 0.95);
        }
    }
    0.72
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct GlyphKey {
    ch: char,
    px_x_q: u16,
    px_y_q: u16,
    glow_radius_px: u8,
}

#[derive(Clone, Copy, Debug)]
struct CachedGlyph {
    page: usize,
    uv: [[f32; 2]; 4],
    min_x: f32,
    min_y: f32,
    width: f32,
    height: f32,
    h_advance: f32,
}

struct AtlasPage {
    texture: TextureHandle,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
}

impl AtlasPage {
    fn new(gpu: &HudGpuAccess<'_>) -> Option<Self> {
        let device = gpu.device()?.wgpu_device();
        let queue = gpu.queue()?;
        let texture = NativeTexture::upload(
            device,
            queue,
            TextureUpload {
                descriptor: TextureDescriptor {
                    label: Some("hud_vector_font_atlas"),
                    size: Extent3d {
                        width: ATLAS_SIZE,
                        height: ATLAS_SIZE,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format: TextureFormat::Rgba8UnormSrgb,
                    usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                    view_formats: &[],
                },
                data: Some({
                    let mut blank = vec![255u8; (ATLAS_SIZE * ATLAS_SIZE * 4) as usize];
                    for px in blank.chunks_exact_mut(4) {
                        px[3] = 0;
                    }
                    blank
                }),
                data_order: Default::default(),
                view: None,
                sampler: Some(SamplerDescriptor {
                    label: Some("hud_vector_font_sampler"),
                    address_mode_u: AddressMode::ClampToEdge,
                    address_mode_v: AddressMode::ClampToEdge,
                    address_mode_w: AddressMode::ClampToEdge,
                    mag_filter: FilterMode::Linear,
                    min_filter: FilterMode::Linear,
                    mipmap_filter: MipmapFilterMode::Nearest,
                    ..Default::default()
                }),
                retain_cpu: false,
            },
        );
        Some(Self {
            texture,
            cursor_x: PADDING,
            cursor_y: PADDING,
            row_height: 0,
        })
    }

    fn reserve(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let need_w = w.checked_add(PADDING)?;
        let need_h = h.checked_add(PADDING)?;
        if need_w > ATLAS_SIZE - PADDING || need_h > ATLAS_SIZE - PADDING {
            return None;
        }
        if self.cursor_x + need_w > ATLAS_SIZE {
            self.cursor_x = PADDING;
            self.cursor_y = self.cursor_y.checked_add(self.row_height + PADDING)?;
            self.row_height = 0;
        }
        if self.cursor_y + need_h > ATLAS_SIZE {
            return None;
        }
        let pos = (self.cursor_x, self.cursor_y);
        self.cursor_x += need_w;
        self.row_height = self.row_height.max(h);
        Some(pos)
    }
}

pub(crate) struct VectorFontAtlas {
    font: Option<(FontArc, f32)>,
    pages: Vec<AtlasPage>,
    glyphs: HashMap<GlyphKey, Option<CachedGlyph>>,
}

impl Default for VectorFontAtlas {
    fn default() -> Self {
        Self {
            font: None,
            pages: Vec::new(),
            glyphs: HashMap::new(),
        }
    }
}

impl VectorFontAtlas {
    fn font(&mut self) -> (&FontArc, f32) {
        let (font, ratio) = self.font.get_or_insert_with(load_ui_font);
        (font, *ratio)
    }

    fn ensure_device(&mut self, gpu: &HudGpuAccess<'_>) {
        let Some(device) = gpu.device() else {
            return;
        };
        if let Some(first) = self.pages.first()
            && !first.texture.belongs_to(device.wgpu_device())
        {
            self.pages.clear();
            self.glyphs.clear();
        }
    }

    pub(crate) fn resolve(
        &mut self,
        vg: VectorGlyphQuad,
        gpu: &HudGpuAccess<'_>,
    ) -> Option<(TextureHandle, [[f32; 2]; 4], [[f32; 2]; 4])> {
        if vg.ch.is_whitespace() || vg.cap_h_px < 4.0 {
            return None;
        }
        self.ensure_device(gpu);
        let (font, cap_ratio) = self.font();
        let gid = font.glyph_id(vg.ch);
        if gid.0 == 0 {
            return None;
        }

        let px_y = (vg.cap_h_px / cap_ratio).clamp(8.0, 220.0);
        let mut px_x = (px_y * vg.aspect.clamp(0.4, 2.5)).clamp(8.0, 220.0);
        if vg.iw4_advance > 1.0 {
            let scaled = font.as_scaled(PxScale { x: px_x, y: px_y });
            let adv = scaled.h_advance(gid);
            if adv > vg.iw4_advance * 1.04 {
                px_x = (px_x * (vg.iw4_advance * 1.04 / adv)).max(6.0);
            }
        }

        let key = GlyphKey {
            ch: vg.ch,
            px_x_q: (px_x * 2.0).round().clamp(16.0, 440.0) as u16,
            px_y_q: (px_y * 2.0).round().clamp(16.0, 440.0) as u16,
            glow_radius_px: vg.glow_radius_px,
        };

        let cached = if let Some(entry) = self.glyphs.get(&key) {
            (*entry)?
        } else {
            let entry = self.rasterize(key, gpu);
            self.glyphs.insert(key, entry);
            entry?
        };

        let page = self.pages.get(cached.page)?;
        // Gently center narrower glyphs inside IW4's authored advance cell while
        // keeping baseline alignment exact.
        let extra_x = ((vg.iw4_advance - cached.h_advance) * 0.5).clamp(0.0, vg.iw4_advance * 0.25);
        let x0 = (vg.baseline_x + extra_x + cached.min_x + vg.offset_x).round();
        let y0 = (vg.baseline_y + cached.min_y + vg.offset_y).round();
        let x1 = x0 + cached.width;
        let y1 = y0 + cached.height;
        let xy = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        Some((page.texture.clone(), xy, cached.uv))
    }

    fn rasterize(&mut self, key: GlyphKey, gpu: &HudGpuAccess<'_>) -> Option<CachedGlyph> {
        let queue = gpu.queue()?;
        let scale = PxScale {
            x: f32::from(key.px_x_q) * 0.5,
            y: f32::from(key.px_y_q) * 0.5,
        };
        let (font, _) = self.font();
        let gid = font.glyph_id(key.ch);
        let (min_x, min_y, gw, gh, h_advance, rgba) =
            rasterize_glyph_rgba(font, gid, scale, key.glow_radius_px)?;
        if gw > ATLAS_SIZE - PADDING * 2 || gh > ATLAS_SIZE - PADDING * 2 {
            return None;
        }

        let mut slot = None;
        for (idx, page) in self.pages.iter_mut().enumerate() {
            if let Some((ax, ay)) = page.reserve(gw, gh) {
                slot = Some((idx, ax, ay));
                break;
            }
        }
        let (page_idx, ax, ay) = match slot {
            Some(found) => found,
            None => {
                let mut page = AtlasPage::new(gpu)?;
                let (ax, ay) = page.reserve(gw, gh)?;
                let idx = self.pages.len();
                self.pages.push(page);
                (idx, ax, ay)
            }
        };

        let page = &self.pages[page_idx];
        queue.write_texture(
            TexelCopyTextureInfo {
                texture: &page.texture.texture,
                mip_level: 0,
                origin: Origin3d { x: ax, y: ay, z: 0 },
                aspect: TextureAspect::All,
            },
            &rgba,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(gw * 4),
                rows_per_image: Some(gh),
            },
            Extent3d {
                width: gw,
                height: gh,
                depth_or_array_layers: 1,
            },
        );

        let inv = 1.0 / ATLAS_SIZE as f32;
        let u0 = ax as f32 * inv;
        let v0 = ay as f32 * inv;
        let u1 = (ax + gw) as f32 * inv;
        let v1 = (ay + gh) as f32 * inv;
        Some(CachedGlyph {
            page: page_idx,
            uv: [[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
            min_x,
            min_y,
            width: gw as f32,
            height: gh as f32,
            h_advance,
        })
    }
}

fn rasterize_glyph_rgba(
    font: &FontArc,
    gid: ab_glyph::GlyphId,
    scale: PxScale,
    glow_radius_px: u8,
) -> Option<(f32, f32, u32, u32, f32, Vec<u8>)> {
    let h_advance = font.as_scaled(scale).h_advance(gid);
    let outlined = font.outline_glyph(gid.with_scale_and_position(scale, point(0.0, 0.0)))?;
    let bb = outlined.px_bounds();
    let base_w = bb.width().ceil().max(1.0) as u32;
    let base_h = bb.height().ceil().max(1.0) as u32;
    if glow_radius_px == 0 {
        let mut rgba = vec![255u8; (base_w * base_h * 4) as usize];
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 0;
        }
        outlined.draw(|x, y, cov| {
            if x < base_w && y < base_h {
                let p = ((y * base_w + x) * 4) as usize;
                rgba[p + 3] = (cov.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        });
        return Some((bb.min.x, bb.min.y, base_w, base_h, h_advance, rgba));
    }

    let r = i32::from(glow_radius_px);
    let pad = u32::from(glow_radius_px);
    let gw = base_w + pad * 2;
    let gh = base_h + pad * 2;
    let mut alpha = vec![0.0f32; (gw * gh) as usize];
    outlined.draw(|x, y, cov| {
        if x < base_w && y < base_h {
            let idx = ((y + pad) * gw + (x + pad)) as usize;
            alpha[idx] = cov.clamp(0.0, 1.0);
        }
    });

    let sigma = (f32::from(glow_radius_px) * 0.45).max(0.8);
    let inv_2s2 = 0.5 / (sigma * sigma);
    let mut kernel = Vec::with_capacity((r * 2 + 1) as usize);
    let mut ksum = 0.0f32;
    for d in -r..=r {
        let w = (-(d * d) as f32 * inv_2s2).exp();
        kernel.push(w);
        ksum += w;
    }
    for w in &mut kernel {
        *w /= ksum;
    }

    let mut tmp = vec![0.0f32; (gw * gh) as usize];
    for y in 0..gh as i32 {
        let row = (y as u32 * gw) as usize;
        for x in 0..gw as i32 {
            let mut acc = 0.0f32;
            for (ki, d) in (-r..=r).enumerate() {
                let sx = (x + d).clamp(0, gw as i32 - 1) as usize;
                acc += alpha[row + sx] * kernel[ki];
            }
            tmp[row + x as usize] = acc;
        }
    }

    let mut rgba = vec![255u8; (gw * gh * 4) as usize];
    for y in 0..gh as i32 {
        for x in 0..gw as i32 {
            let mut acc = 0.0f32;
            for (ki, d) in (-r..=r).enumerate() {
                let sy = (y + d).clamp(0, gh as i32 - 1) as u32;
                acc += tmp[(sy * gw + x as u32) as usize] * kernel[ki];
            }
            // Gentle gain so blurred vector glow matches IW4's pre-baked *_glow visibility.
            let a = (acc * 1.45).clamp(0.0, 1.0);
            let p = ((y as u32 * gw + x as u32) * 4) as usize;
            rgba[p + 3] = (a * 255.0 + 0.5) as u8;
        }
    }

    Some((
        bb.min.x - pad as f32,
        bb.min.y - pad as f32,
        gw,
        gh,
        h_advance,
        rgba,
    ))
}
