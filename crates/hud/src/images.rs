use render_frontend::scene::{NativeDevice, NativeQueue};
use render_gpu::resources::texture::{NativeTexture, TextureHandle, TextureUpload};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use asset_core::FamilyId;
use asset_game::{BloodOverlayAssets, HUD_CHROME_MENUS, MenuCatalog};
use asset_material::{TS_2D, TS_COLOR_MAP};
use assets::{NamespaceTrees, SessionCompass};
use gamemode_iw4::DAMAGE_FEEDBACK_SHADER;
use hud_iw4::{COMPASS_ENEMY_FIRING_PING_IMAGE, COMPASS_RADAR_LINE_IMAGE};
use render_gpu::resources::wgpu::{Extent3d, TextureDimension, TextureFormat};

pub const HUD_CHROME_NAMESPACE: FamilyId = FamilyId::IW4;

const DATA_SAMPLED_IMAGES: &[&str] = &[
    "blood_defocus_mask",
    "blood_defocus_color",
    "blood_defocus_mask_sp",
    "blood_defocus_color_sp",
];

pub(crate) fn hud_sampling_for(name: &str) -> HudSampling {
    let key = cache_key(name);
    if DATA_SAMPLED_IMAGES.iter().any(|mask| *mask == key) {
        HudSampling::Data
    } else {
        HudSampling::Color
    }
}

fn cache_key(name: &str) -> String {
    asset_core::AssetRef::bare_name(name).to_ascii_lowercase()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HudSampling {
    #[default]
    Color,

    Data,
}

impl HudSampling {
    fn texture_format(self) -> TextureFormat {
        match self {
            Self::Color => TextureFormat::Rgba8UnormSrgb,
            Self::Data => TextureFormat::Rgba8Unorm,
        }
    }
}

type IwdKey = (FamilyId, String, HudSampling, Option<u8>);

type CachedRgba = Option<(u32, u32, Vec<u8>)>;

fn iwd_key(ns: FamilyId, name: &str, sampling: HudSampling, sampler: Option<u8>) -> IwdKey {
    (ns, cache_key(name), sampling, sampler)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BloodMaterialBinding {
    pub assets: BloodOverlayAssets,
    pub state: asset_material::runtime::CompiledPassState,
    pub color_sampler: u8,
    pub mask_sampler: u8,
}

fn blood_material_binding(
    catalog: &MenuCatalog,
    assets: BloodOverlayAssets,
) -> Result<BloodMaterialBinding, String> {
    let pass = format!("{}/unlit/pass 0", assets.material);
    let plan = catalog
        .material_2d_plans()
        .get(assets.material)
        .ok_or_else(|| format!("{pass}: material plan missing"))?;
    if plan.unlit_pass_count != Some(1) || plan.unlit_pass_states.len() != 1 {
        return Err(format!(
            "{pass}: exactly one scanned pass and state row required"
        ));
    }
    if plan.textures.len() != 2 {
        return Err(format!("{pass}: expected two texture bindings"));
    }
    let [color, mask] = &plan.textures[..] else {
        unreachable!();
    };
    if color.semantic != TS_COLOR_MAP
        || mask.semantic != TS_COLOR_MAP
        || color.image.as_deref() != Some(assets.color)
        || mask.image.as_deref() != Some(assets.mask)
    {
        return Err(format!(
            "{pass}: color/mask color-map bindings missing or out of order"
        ));
    }
    let state =
        asset_material::compile_material_state(HUD_CHROME_NAMESPACE, plan.unlit_pass_states[0])
            .map_err(|error| error.to_string())?;
    if let Some(fields) = state.unsupported_host_fields() {
        return Err(format!("{pass}: unsupported material state: {fields:?}"));
    }
    Ok(BloodMaterialBinding {
        assets,
        state,
        color_sampler: color.sampler_state,
        mask_sampler: mask.sampler_state,
    })
}

#[derive(Default)]
pub struct HudImages {
    ui_images: asset_material::UiImagePublication,
    games_root: PathBuf,

    trees: NamespaceTrees,
    adopted_zone: Option<PathBuf>,

    map_namespace: Option<FamilyId>,
    native_images: HashMap<IwdKey, Option<TextureHandle>>,
    rgba_by_name: HashMap<(FamilyId, String), CachedRgba>,
    zone_rgba: HashMap<String, (u32, u32, Arc<Vec<u8>>)>,
    zone_image_name: HashMap<String, String>,
    material_images: HashMap<String, String>,
    zone_states: HashMap<String, Option<asset_material::runtime::CompiledPassState>>,
    zone_srgb_reads: HashMap<String, bool>,
    zone_samplers: HashMap<String, u8>,
    blood_plan: Option<Result<BloodMaterialBinding, String>>,
    zone_installed: bool,
    zone_identity: Option<(asset_game::ImageProductRevision, asset_core::RuntimeProfile)>,
    zone_uploaded: bool,
    iwd_warmed: bool,
    vector_font: crate::vector_font::VectorFontAtlas,
}

/// Device and queue access for the native HUD texture publication.
#[derive(Clone, Copy)]
pub struct HudGpuAccess<'w> {
    gpu: Option<(&'w NativeDevice, &'w NativeQueue)>,
}

pub(crate) fn prepare_hud_upload(
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    sampling: HudSampling,
) -> (u32, u32, u32, Vec<u8>) {
    let enhance = crate::upscale2d::hud_2d_upscale_enabled()
        && sampling == HudSampling::Color
        && (width > 1 || height > 1);
    if enhance {
        let mut src = rgba;
        crate::upscale2d::rgb_bleed_transparent(width, height, &mut src);
        let scale = crate::upscale2d::load_time_upscale_factor(width, height);
        let (w, h, mut pixels) = if scale > 1 {
            crate::upscale2d::upscale_diag_ewa_catmull(width, height, &src, scale)
        } else {
            (width, height, src)
        };
        crate::upscale2d::rgb_bleed_transparent(w, h, &mut pixels);
        let (levels, chain) = crate::upscale2d::build_rgba_mip_chain(w, h, &pixels, true);
        (w, h, levels, chain)
    } else {
        (width, height, 1, rgba)
    }
}

impl<'w> HudGpuAccess<'w> {
    pub fn from_scene(scene: &'w render_frontend::scene::RenderSceneState) -> Self {
        Self {
            gpu: scene.gpu.as_ref().map(|g| (&g.device, &g.queue)),
        }
    }

    pub(crate) fn device(&self) -> Option<&NativeDevice> {
        self.gpu.map(|(device, _)| device)
    }

    pub(crate) fn queue(&self) -> Option<&NativeQueue> {
        self.gpu.map(|(_, queue)| queue)
    }

    pub(crate) fn upload_prepared(
        &self,
        up_w: u32,
        up_h: u32,
        mip_levels: u32,
        upload_bytes: Vec<u8>,
        sampling: HudSampling,
        sampler: Option<u8>,
    ) -> Option<TextureHandle> {
        let (device, queue) = self.gpu?;
        let mut data = asset_material::TextureData::new_uninit(
            Extent3d {
                width: up_w,
                height: up_h,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            sampling.texture_format(),
            false,
        );
        data.texture_descriptor.mip_level_count = mip_levels;
        data.data = Some(upload_bytes.into());
        Some(NativeTexture::upload_shared(
            device.wgpu_device(),
            queue,
            TextureUpload {
                descriptor: data.texture_descriptor,
                data: data.data,
                data_order: data.data_order,
                view: data.texture_view_descriptor,
                sampler: sampler
                    .map(|state| asset_material::sampler_from_iw4(state, mip_levels, false)),
                retain_cpu: false,
            },
        ))
    }

    pub(crate) fn upload(
        &self,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        sampling: HudSampling,
        sampler: Option<u8>,
    ) -> Option<TextureHandle> {
        let _ = self.gpu?;
        let (up_w, up_h, mip_levels, upload_bytes) =
            prepare_hud_upload(width, height, rgba, sampling);
        self.upload_prepared(up_w, up_h, mip_levels, upload_bytes, sampling, sampler)
    }
}

pub(crate) struct HudImageLoader<'w> {
    pub(crate) cache: &'w mut HudImages,
    pub(crate) gpu: HudGpuAccess<'w>,
}

impl HudImageLoader<'_> {
    pub(crate) fn load(&mut self, namespace: FamilyId, material: &str) -> Option<TextureHandle> {
        self.cache.get_native(namespace, material, &self.gpu)
    }

    pub(crate) fn zone_image_name(&self, material: &str) -> Option<&str> {
        self.cache.zone_image_name(material)
    }

    pub(crate) fn miss_reason(&self) -> &'static str {
        self.cache.miss_reason()
    }
}

impl HudImages {
    pub fn adopt_ui_images(&mut self, publication: &asset_material::UiImagePublication) {
        if self.ui_images.id() == publication.id() {
            return;
        }
        self.ui_images = publication.clone();
        self.native_images.clear();
        self.rgba_by_name.clear();
        self.iwd_warmed = false;
    }

    pub fn set_games_root(&mut self, root: &Path) {
        if self.games_root == root {
            return;
        }
        self.games_root = root.to_path_buf();
        self.trees = NamespaceTrees::discover(&asset_transport::GamesRoot(self.games_root.clone()));
        self.adopted_zone = None;
        self.native_images.clear();
        self.rgba_by_name.clear();
        self.zone_uploaded = false;
        self.iwd_warmed = false;
        self.log_trees();
    }

    pub fn adopt_map_zone(&mut self, zone_ff: &Path) {
        if self.adopted_zone.as_deref() == Some(zone_ff) {
            return;
        }
        self.adopted_zone = Some(zone_ff.to_path_buf());
        let Some(namespace) = asset_transport::zone_game_for_path(zone_ff) else {
            return;
        };
        let mut trees = self.trees.clone();
        trees.adopt_zone(zone_ff);
        if trees == self.trees && Some(namespace) == self.map_namespace {
            return;
        }
        self.trees = trees;
        self.map_namespace = Some(namespace);
        self.native_images.clear();
        self.rgba_by_name.clear();
        self.iwd_warmed = false;
        self.log_trees();
    }

    pub fn map_namespace(&self) -> Option<FamilyId> {
        self.map_namespace
    }

    fn log_trees(&self) {
        for line in self.trees.report_lines() {
            diag::info!(Ui, "hud: {line}");
        }
    }

    pub fn has_games_root(&self) -> bool {
        !self.games_root.as_os_str().is_empty()
    }

    pub fn clear_zone_catalog(&mut self) {
        self.zone_rgba.clear();
        self.zone_image_name.clear();
        self.material_images.clear();
        self.zone_states.clear();
        self.zone_srgb_reads.clear();
        self.zone_samplers.clear();
        self.blood_plan = None;
        self.zone_installed = false;
        self.zone_identity = None;
        self.zone_uploaded = false;
        self.native_images.clear();
        self.rgba_by_name.clear();
        self.iwd_warmed = false;
    }

    pub fn install_zone_catalog(
        &mut self,
        catalog: &MenuCatalog,
        profile: asset_core::RuntimeProfile,
    ) {
        let identity = catalog
            .image_revision()
            .unwrap_or_else(|| asset_game::ImageProductRevision(catalog.image_identity()));
        if self.zone_identity == Some((identity, profile)) {
            return;
        }
        self.clear_zone_catalog();
        self.zone_installed = true;
        self.zone_identity = Some((identity, profile));
        self.zone_uploaded = false;
        self.blood_plan = Some(blood_material_binding(
            catalog,
            BloodOverlayAssets::for_profile(profile),
        ));
        self.zone_srgb_reads.extend(
            catalog
                .material_srgb_reads()
                .iter()
                .map(|(name, &srgb)| (cache_key(name), srgb)),
        );
        self.material_images.extend(
            catalog
                .material_images()
                .iter()
                .map(|(material, image)| (cache_key(material), image.clone())),
        );
        for (name, plan) in catalog.material_2d_plans() {
            let binding =
                plan.textures
                    .iter()
                    .rev()
                    .find(|binding| binding.semantic == TS_2D && binding.image.is_some())
                    .or_else(|| {
                        plan.textures.iter().rev().find(|binding| {
                            binding.semantic == TS_COLOR_MAP && binding.image.is_some()
                        })
                    });
            if let Some(binding) = binding
                && catalog.material_images().get(name) == binding.image.as_ref()
            {
                self.zone_samplers
                    .insert(cache_key(name), binding.sampler_state);
            }
        }
        for (name, state) in catalog.material_state_bits() {
            let compiled = state.agreed().and_then(|words| {
                let compiled =
                    match asset_material::compile_material_state(HUD_CHROME_NAMESPACE, words) {
                        Ok(state) => state,
                        Err(error) => {
                            diag::warn!(Ui, "hud material state refused: {name}: {error}");
                            return None;
                        }
                    };
                if let Some(fields) = compiled.unsupported_host_fields() {
                    diag::warn!(Ui, "hud material state refused: {name}: {fields:?}");
                    None
                } else {
                    Some(compiled)
                }
            });
            self.zone_states.insert(name.clone(), compiled);
            if catalog.zone_images().contains_key(name) && state.agreed().is_none() {
                diag::warn!(Ui, "hud material state gap: {name}: {state:?}");
            }
        }
        for (key, atlas) in catalog.zone_images() {
            self.zone_rgba
                .insert(key.clone(), (atlas.width, atlas.height, atlas.rgba.clone()));
            self.zone_image_name
                .insert(key.clone(), atlas.image.clone());
            self.native_images.retain(|(_, name, _, _), _| name != key);
            self.rgba_by_name.retain(|(_, name), _| name != key);
        }
    }

    pub fn material_state(
        &self,
        ns: FamilyId,
        name: &str,
    ) -> Option<asset_material::runtime::CompiledPassState> {
        if ns == HUD_CHROME_NAMESPACE {
            self.zone_states.get(&cache_key(name)).copied().flatten()
        } else {
            self.ui_images.zone_material_state(ns, name)
        }
    }

    pub(crate) fn blood_material_binding(&self) -> Result<BloodMaterialBinding, &str> {
        self.blood_plan
            .as_ref()
            .ok_or("splatter_alt/unlit/pass 0: menu catalog missing")?
            .as_ref()
            .map(|binding| *binding)
            .map_err(String::as_str)
    }

    pub fn zone_installed(&self) -> bool {
        self.zone_installed
    }

    pub fn zone_image_name(&self, material: &str) -> Option<&str> {
        let key = cache_key(material);
        self.zone_image_name.get(&key).map(String::as_str)
    }

    pub fn miss_reason(&self) -> &'static str {
        if self.has_games_root() || self.zone_installed || !self.trees.is_empty() {
            "not a zone atlas and not in the IWD"
        } else {
            "no games root is set"
        }
    }

    pub(crate) fn resolve_vector_glyph(
        &mut self,
        vg: crate::draw2d::VectorGlyphQuad,
        gpu: &HudGpuAccess,
    ) -> Option<(TextureHandle, [[f32; 2]; 4], [[f32; 2]; 4])> {
        self.vector_font.resolve(vg, gpu)
    }

    pub(crate) fn get_native(
        &mut self,
        ns: FamilyId,
        name: &str,
        gpu: &HudGpuAccess,
    ) -> Option<TextureHandle> {
        let srgb = ns == HUD_CHROME_NAMESPACE
            && self
                .zone_srgb_reads
                .get(&cache_key(name))
                .copied()
                .unwrap_or(false);
        let sampler = (ns == HUD_CHROME_NAMESPACE)
            .then(|| self.zone_samplers.get(&cache_key(name)).copied())
            .flatten();
        self.get_sampled_native(
            ns,
            name,
            if srgb {
                HudSampling::Color
            } else {
                HudSampling::Data
            },
            sampler,
            gpu,
        )
    }

    pub(crate) fn get_sampled_native(
        &mut self,
        ns: FamilyId,
        name: &str,
        sampling: HudSampling,
        sampler: Option<u8>,
        gpu: &HudGpuAccess,
    ) -> Option<TextureHandle> {
        let icon = frame::ControllerIcon::ALL
            .into_iter()
            .find(|icon| icon.material() == name);
        let (sampling, sampler) = if icon.is_some() {
            (HudSampling::Color, None)
        } else {
            (sampling, sampler)
        };
        let key = iwd_key(ns, name, sampling, sampler);
        if icon.is_none()
            && ns == HUD_CHROME_NAMESPACE
            && self.zone_states.get(&key.1) == Some(&None)
        {
            return None;
        }
        if let Some(cached) = self.native_images.get(&key)
            && cached.as_ref().is_none_or(|image| {
                gpu.device()
                    .is_some_and(|dev| image.belongs_to(dev.wgpu_device()))
            })
        {
            return cached.clone();
        }
        let decoded = if let Some(icon) = icon {
            Some((
                crate::controller_icons::SIZE,
                crate::controller_icons::SIZE,
                crate::controller_icons::rasterize(icon),
            ))
        } else if ns == HUD_CHROME_NAMESPACE
            && let Some((w, h, rgba)) = self.zone_lookup(name)
        {
            Some((w, h, rgba.as_ref().clone()))
        } else {
            self.decode_iwd_rgba(ns, name)
        };
        let uploaded = decoded.and_then(|(w, h, rgba)| gpu.upload(w, h, rgba, sampling, sampler));
        self.native_images.insert(key, uploaded.clone());
        uploaded
    }

    pub fn ensure_rgba(&mut self, ns: FamilyId, name: &str) {
        let key = (ns, cache_key(name));
        if ns == HUD_CHROME_NAMESPACE && self.zone_states.get(&key.1) == Some(&None) {
            self.rgba_by_name.insert(key, None);
            return;
        }
        if self.rgba_by_name.contains_key(&key) {
            return;
        }
        if ns == HUD_CHROME_NAMESPACE
            && let Some((width, height, rgba)) = self.zone_lookup(name)
        {
            self.rgba_by_name
                .insert(key, Some((width, height, rgba.to_vec())));
            return;
        }
        let decoded = self.decode_iwd_rgba(ns, name);
        self.rgba_by_name.insert(key, decoded);
    }

    pub fn rgba(&self, ns: FamilyId, name: &str) -> Option<&(u32, u32, Vec<u8>)> {
        self.rgba_by_name
            .get(&(ns, cache_key(name)))
            .and_then(Option::as_ref)
    }

    pub fn warm_present_stems(
        &mut self,
        gpu: &HudGpuAccess,
        catalog: Option<&MenuCatalog>,
        compass: Option<&SessionCompass>,
    ) {
        self.upload_pending_zone(gpu);
        if self.iwd_warmed {
            return;
        }
        if self.trees.is_empty() {
            return;
        }

        let blood = self.blood_material_binding().ok();
        let blood_assets = BloodOverlayAssets::for_profile(
            self.zone_identity
                .map_or(Default::default(), |(_, profile)| profile),
        );
        for (name, sampling, sampler) in [
            (
                blood_assets.color,
                HudSampling::Data,
                blood.map(|b| b.color_sampler),
            ),
            (
                blood_assets.mask,
                HudSampling::Data,
                blood.map(|b| b.mask_sampler),
            ),
            ("stance_stand", HudSampling::Color, None),
            ("stance_crouch", HudSampling::Color, None),
            ("stance_prone", HudSampling::Color, None),
            ("stance_flash", HudSampling::Color, None),
            (DAMAGE_FEEDBACK_SHADER, HudSampling::Color, None),
            (COMPASS_ENEMY_FIRING_PING_IMAGE, HudSampling::Color, None),
            (COMPASS_RADAR_LINE_IMAGE, HudSampling::Color, None),
        ] {
            let _ = self.get_sampled_native(HUD_CHROME_NAMESPACE, name, sampling, sampler, gpu);
        }
        if let Some(compass) = compass
            && let Some(name) = compass.declaration.image.as_deref()
            && let Some(ns) = self.map_namespace
        {
            let _ = self.get_native(ns, name, gpu);
            self.ensure_rgba(ns, name);
        }
        if let Some(catalog) = catalog {
            for font in catalog.fonts.values() {
                if !font.material.is_empty() {
                    let _ = self.get_native(HUD_CHROME_NAMESPACE, &font.material, gpu);
                }
            }
            for menu_name in HUD_CHROME_MENUS {
                let Some(menu) = catalog.get(menu_name) else {
                    continue;
                };
                if !menu.window_background.is_empty() {
                    let _ = self.get_native(HUD_CHROME_NAMESPACE, &menu.window_background, gpu);
                }
                for item in &menu.items {
                    if !item.background.is_empty() {
                        let _ = self.get_native(HUD_CHROME_NAMESPACE, &item.background, gpu);
                    }
                }
            }
        }
        self.iwd_warmed = true;
    }

    fn upload_pending_zone(&mut self, gpu: &HudGpuAccess) {
        if self.zone_uploaded || !self.zone_installed {
            return;
        }
        let blood = self.blood_material_binding().ok();
        let blood_assets = BloodOverlayAssets::for_profile(
            self.zone_identity
                .map_or(Default::default(), |(_, profile)| profile),
        );
        let mut pending = Vec::new();
        for (name, (w, h, rgba)) in &self.zone_rgba {
            let sampling = hud_sampling_for(name);
            let sampler = if name == blood_assets.color {
                blood.map(|binding| binding.color_sampler)
            } else if name == blood_assets.mask {
                blood.map(|binding| binding.mask_sampler)
            } else {
                None
            };
            let key = iwd_key(HUD_CHROME_NAMESPACE, name, sampling, sampler);
            if self.zone_states.get(&key.1) == Some(&None) {
                continue;
            }
            if let Some(cached) = self.native_images.get(&key)
                && cached.as_ref().is_none_or(|image| {
                    gpu.device()
                        .is_some_and(|dev| image.belongs_to(dev.wgpu_device()))
                })
            {
                continue;
            }
            pending.push((key, *w, *h, Arc::clone(rgba), sampling, sampler));
        }
        if !pending.is_empty() && gpu.device().is_some() {
            let mut results: Vec<
                Option<(IwdKey, HudSampling, Option<u8>, u32, u32, u32, Vec<u8>)>,
            > = (0..pending.len()).map(|_| None).collect();
            frame::workers::load_pool().in_place_scope(|scope| {
                for (slot, (key, w, h, rgba, sampling, sampler)) in
                    results.iter_mut().zip(pending.into_iter())
                {
                    scope.spawn(move |_| {
                        let (up_w, up_h, levels, bytes) =
                            prepare_hud_upload(w, h, rgba.as_ref().clone(), sampling);
                        *slot = Some((key, sampling, sampler, up_w, up_h, levels, bytes));
                    });
                }
            });
            for item in results.into_iter().flatten() {
                let (key, sampling, sampler, up_w, up_h, levels, bytes) = item;
                let uploaded = gpu.upload_prepared(up_w, up_h, levels, bytes, sampling, sampler);
                self.native_images.insert(key, uploaded);
            }
        }
        self.zone_uploaded = true;
    }

    fn decode_iwd_rgba(&self, ns: FamilyId, name: &str) -> CachedRgba {
        if cache_key(name) == "white" {
            return Some((1, 1, vec![255; 4]));
        }
        if self.ui_images.has_zone_image(ns, name) {
            return self
                .ui_images
                .zone_image(ns, name)
                .map(|(width, height, rgba)| (width, height, rgba.as_ref().clone()));
        }
        let requested = if ns == HUD_CHROME_NAMESPACE {
            self.material_images
                .get(&cache_key(name))
                .map(String::as_str)
                .unwrap_or(name)
        } else {
            name
        };
        let key = format!("{}:material/{requested}", ns.as_str());
        match asset_material::decode_ui_image(&self.ui_images, &key) {
            Ok(image) => return image,
            Err(error) => diag::warn!(Ui, "hud: {key}: {error}"),
        }
        None
    }

    fn zone_lookup(&self, name: &str) -> Option<(u32, u32, Arc<Vec<u8>>)> {
        self.zone_rgba.get(&cache_key(name)).cloned()
    }
}
