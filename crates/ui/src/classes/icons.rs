use render_frontend::scene::{NativeDevice, NativeQueue, RenderSceneState};
use std::collections::HashMap;
use std::path::PathBuf;

use crate::UiState;
use crate::native_ui::{NativeTexture, TextureHandle, TextureUpload};
use futures_lite::future;
use render_gpu::resources::wgpu as rr;

use crate::classes::setup::picker_icon_stems;
use asset_game::CacItemPresentation;
use frame::showcase_classes;

#[derive(Clone, Debug, Default)]
pub struct UiAssetRoot(pub Option<PathBuf>);

#[derive(Default)]
pub struct ClassSelectIconCache {
    publication: Option<u64>,
    pub images: HashMap<String, TextureHandle>,

    pub warmed: bool,
}

impl ClassSelectIconCache {
    pub fn get(&self, stem: &str) -> Option<TextureHandle> {
        self.images.get(stem).cloned()
    }
}

pub(crate) type DecodedClassIcons = Vec<(String, u32, u32, Vec<u8>)>;

pub fn warm_class_select_icons(
    scene: &RenderSceneState,
    session: &session::SessionState,
    ui: &mut UiState,
) {
    let (Some(publication), Some(device), Some(queue)) = (
        session.active_ui_images.as_ref(),
        scene.device(),
        scene.queue(),
    ) else {
        return;
    };
    if ui.class_icon_cache.publication != Some(publication.0.id()) {
        ui.class_icon_cache.publication = Some(publication.0.id());
        ui.class_icon_cache.images.clear();
        ui.class_icon_cache.warmed = false;
        ui.icon_warm_pending = None;
    }
    if ui.class_icon_cache.warmed {
        return;
    }
    if let Some((_, task)) = ui.icon_warm_pending.as_mut() {
        if let Some(decoded) = future::block_on(future::poll_once(task)) {
            for (stem, width, height, pixels) in decoded {
                if let Some(texture) = rgba_ui_image(device, queue, width, height, pixels) {
                    ui.class_icon_cache.images.insert(stem, texture);
                }
            }
            // Publish completion only with the images so the open menu rebuilds.
            ui.class_icon_cache.warmed = true;
            ui.icon_warm_pending = None;
        }
        return;
    }
    if ui.ui_asset_root.0.is_none() {
        return;
    }
    // Archive discovery and decoding must not hold up window event processing.
    let publication = publication.0.clone();
    let id = publication.id();
    ui.icon_warm_pending = Some((
        id,
        assets::spawn_load(async move { decode_class_select_icons(&publication) }),
    ));
}

fn decode_class_select_icons(
    publication: &asset_material::UiImagePublication,
) -> DecodedClassIcons {
    let started = std::time::Instant::now();
    let mut stems = Vec::new();
    for preset in showcase_classes() {
        if let Some(stem) = CacItemPresentation::prepare_weapon(preset.primary).archive_image() {
            stems.push(stem.to_owned());
        }
        if let Some(stem) = CacItemPresentation::prepare_weapon(preset.secondary).archive_image() {
            stems.push(stem.to_owned());
        }
        if let Some(stem) = CacItemPresentation::prepare_weapon(preset.lethal).archive_image() {
            stems.push(stem.to_owned());
        }
        if let Some(stem) = CacItemPresentation::prepare_weapon(preset.tactical).archive_image() {
            stems.push(stem.to_owned());
        }
        for attach in preset.primary_attachments {
            if let Some(stem) = CacItemPresentation::prepare_attachment(attach).archive_image() {
                stems.push(stem.to_owned());
            }
        }
        for attach in preset.secondary_attachments {
            if let Some(stem) = CacItemPresentation::prepare_attachment(attach).archive_image() {
                stems.push(stem.to_owned());
            }
        }
        for perk in preset.perks {
            if let Some(stem) = CacItemPresentation::prepare_perk(perk).archive_image() {
                stems.push(stem.to_owned());
            }
        }
        if let Some(stem) = CacItemPresentation::prepare_perk(preset.deathstreak).archive_image() {
            stems.push(stem.to_owned());
        }
    }
    stems.sort_unstable();
    stems.dedup();
    for stem in picker_icon_stems() {
        if !stems.contains(&stem) {
            stems.push(stem);
        }
    }

    let mut decoded = Vec::new();
    let mut missing = 0usize;
    for stem in stems {
        let key = format!("iw4:material/{stem}");
        match asset_material::decode_ui_image(publication, &key) {
            Ok(Some((width, height, pixels))) => {
                decoded.push((stem.to_owned(), width, height, pixels));
            }
            Ok(None) => {
                missing += 1;
            }
            Err(error) => {
                diag::warn!(Ui, "class icons: {stem}: {error}");
                missing += 1;
            }
        }
    }
    diag::info!(
        Ui,
        "class icons: decoded {} from IWD ({missing} missing) in {:.1}ms on worker",
        decoded.len(),
        started.elapsed().as_secs_f64() * 1000.0
    );
    decoded
}

fn rgba_ui_image(
    device: &NativeDevice,
    queue: &NativeQueue,
    width: u32,
    height: u32,
    pixels: Vec<u8>,
) -> Option<TextureHandle> {
    let limit = device.wgpu_device().limits().max_texture_dimension_2d;
    if width == 0
        || height == 0
        || width > limit
        || height > limit
        || pixels.len() as u64 != u64::from(width) * u64::from(height) * 4
    {
        return None;
    }
    Some(NativeTexture::upload(
        device.wgpu_device(),
        queue,
        TextureUpload {
            descriptor: rr::TextureDescriptor {
                label: Some("UI icon"),
                size: rr::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: rr::TextureDimension::D2,
                format: rr::TextureFormat::Rgba8UnormSrgb,
                usage: rr::TextureUsages::TEXTURE_BINDING | rr::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            data: Some(pixels),
            data_order: Default::default(),
            view: None,
            sampler: None,
            retain_cpu: false,
        },
    ))
}
