use super::decode::{DecodedCubemap, DecodedMips, MipStorage};
use super::sampler_from_iw4;
use crate::{SharedTexels, TextureData};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use wgpu_types::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};

static RESIDENT_PAYLOAD_BYTES: AtomicU64 = AtomicU64::new(0);
pub(super) fn resident_payload_bytes() -> u64 {
    RESIDENT_PAYLOAD_BYTES.load(Ordering::Relaxed)
}

enum PayloadData {
    Mips(std::sync::Mutex<PreparedMip>),
    Cubemap(DecodedCubemap),
}

struct PreparedMip {
    mips: DecodedMips,
    images: Vec<(WrapRecipe, Arc<TextureData>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WrapRecipe {
    pub(super) sampler_state: u8,
    pub(super) is_normal: bool,
    pub(super) alpha_test_color: bool,
    pub(super) force_linear: bool,
    pub(super) use_srgb_reads: bool,
}

impl WrapRecipe {
    pub(super) fn new(
        (sampler_state, is_normal, alpha_test_color, force_linear): (u8, bool, bool, bool),
        use_srgb_reads: bool,
    ) -> Self {
        Self {
            sampler_state,
            is_normal,
            alpha_test_color,
            force_linear,
            use_srgb_reads,
        }
    }

    fn linear(self) -> bool {
        self.is_normal || !self.use_srgb_reads || self.force_linear
    }
}

pub(super) struct PreparedPayload {
    data: PayloadData,
}

impl PreparedPayload {
    pub(super) fn cubemap(cube: DecodedCubemap) -> Self {
        Self {
            data: PayloadData::Cubemap(cube),
        }
    }
    pub(super) fn mips(mips: DecodedMips) -> Self {
        Self {
            data: PayloadData::Mips(std::sync::Mutex::new(PreparedMip {
                mips,
                images: Vec::new(),
            })),
        }
    }

    pub(super) fn bytes(&self) -> u64 {
        match &self.data {
            PayloadData::Mips(state) => {
                let state = state.lock().unwrap_or_else(|poison| poison.into_inner());
                state
                    .images
                    .first()
                    .map_or(state.mips.payload().len() as u64, |(_, image)| {
                        image_bytes(image)
                    })
            }
            PayloadData::Cubemap(cube) => cube.texels.len() as u64,
        }
    }

    pub(super) fn owned(self) -> Arc<Self> {
        RESIDENT_PAYLOAD_BYTES.fetch_add(self.bytes(), Ordering::Relaxed);
        Arc::new(self)
    }
}

impl Drop for PreparedPayload {
    fn drop(&mut self) {
        let bytes = self.bytes();
        if bytes > 0 {
            RESIDENT_PAYLOAD_BYTES.fetch_sub(bytes, Ordering::Relaxed);
        }
    }
}

type Prepared = (std::sync::Mutex<PreparedPayloads>, std::sync::Condvar);

type PayloadKey = (u64, u64);

#[derive(Default)]
struct PreparedPayloads {
    live: HashMap<PayloadKey, std::sync::Weak<PreparedPayload>>,
    decoding: HashSet<PayloadKey>,
}

fn prepared() -> &'static Prepared {
    static PREPARED: std::sync::OnceLock<Prepared> = std::sync::OnceLock::new();
    PREPARED.get_or_init(Default::default)
}

static SHARED_PAYLOADS: AtomicU64 = AtomicU64::new(0);
static SHARED_BYTES: AtomicU64 = AtomicU64::new(0);
static MOVED_BYTES: AtomicU64 = AtomicU64::new(0);

pub(super) fn share_or_decode<E>(
    payload: u64,
    decode: impl FnOnce() -> Result<PreparedPayload, E>,
) -> Result<(Arc<PreparedPayload>, bool), E> {
    let payload = (asset_transport::iwpack::selection_id(), payload);
    let (lock, signal) = prepared();
    let mut state = lock.lock().unwrap_or_else(|poison| poison.into_inner());
    loop {
        if let Some(live) = state.live.get(&payload) {
            if let Some(prepared) = live.upgrade() {
                SHARED_PAYLOADS.fetch_add(1, Ordering::Relaxed);
                SHARED_BYTES.fetch_add(prepared.bytes(), Ordering::Relaxed);
                return Ok((prepared, true));
            }
            state.live.remove(&payload);
        }
        if !state.decoding.contains(&payload) {
            break;
        }
        state = signal
            .wait(state)
            .unwrap_or_else(|poison| poison.into_inner());
    }
    state.decoding.insert(payload);
    drop(state);

    // Held across the decode so that a panic in it wakes the askers waiting on
    // this payload instead of parking them for the life of the process. It is
    // dropped *after* the result is published, so a waiter that wakes finds the
    // payload rather than an empty slot it would decode again.
    let flight = Flight(payload);
    let prepared = decode().map(|prepared| {
        let prepared = prepared.owned();
        lock.lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .live
            .insert(payload, Arc::downgrade(&prepared));
        (prepared, false)
    });
    drop(flight);
    prepared
}

struct Flight(PayloadKey);

impl Drop for Flight {
    fn drop(&mut self) {
        let (lock, signal) = prepared();
        lock.lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .decoding
            .remove(&self.0);
        signal.notify_all();
    }
}

pub(super) fn wrap_payload(payload: &PreparedPayload, wrap: WrapRecipe) -> Arc<TextureData> {
    match &payload.data {
        PayloadData::Cubemap(cube) => Arc::new(pack_material_cubemap(
            cube,
            wrap.use_srgb_reads && !wrap.force_linear,
        )),
        PayloadData::Mips(state) => {
            let mut state = state.lock().expect("prepared mip cache is not poisoned");
            if let Some((_, image)) = state.images.iter().find(|(recipe, image)| {
                *recipe == wrap
                    || (image.texture_descriptor.format
                        == texture_format(state.mips.layout().storage, wrap.linear())
                        && image.sampler
                            == Some(sampler_from_iw4(
                                wrap.sampler_state,
                                state.mips.layout().levels,
                                wrap.alpha_test_color,
                            )))
            }) {
                return Arc::clone(image);
            }
            if state.images.is_empty() {
                // Keep the residency charge while the cached image owns these bytes.
                let packed = state.mips.take_payload();
                MOVED_BYTES.fetch_add(packed.len() as u64, Ordering::Relaxed);
                let image = Arc::new(wrap_mips(&state.mips, packed, wrap));
                state.images.push((wrap, Arc::clone(&image)));
                return image;
            }
            let data = state.images[0]
                .1
                .data
                .as_ref()
                .expect("prepared image owns its payload")
                .clone();
            let image = Arc::new(wrap_mips(&state.mips, data, wrap));
            state.images.push((wrap, Arc::clone(&image)));
            image
        }
    }
}

pub(super) fn texture_format(storage: MipStorage, linear: bool) -> TextureFormat {
    match (storage, linear) {
        (MipStorage::R32Float, _) => TextureFormat::R32Float,
        (MipStorage::Rgba8, true) => TextureFormat::Rgba8Unorm,
        (MipStorage::Rgba8, false) => TextureFormat::Rgba8UnormSrgb,
        (MipStorage::Bc1, true) => TextureFormat::Bc1RgbaUnorm,
        (MipStorage::Bc1, false) => TextureFormat::Bc1RgbaUnormSrgb,
        (MipStorage::Bc2, true) => TextureFormat::Bc2RgbaUnorm,
        (MipStorage::Bc2, false) => TextureFormat::Bc2RgbaUnormSrgb,
        (MipStorage::Bc3, true) => TextureFormat::Bc3RgbaUnorm,
        (MipStorage::Bc3, false) => TextureFormat::Bc3RgbaUnormSrgb,
        (MipStorage::Bc5, _) => TextureFormat::Bc5RgUnorm,
    }
}

pub(super) fn wrap_mips(mips: &DecodedMips, data: SharedTexels, wrap: WrapRecipe) -> TextureData {
    let mut image = mip_metadata(mips, wrap);
    image.data = Some(data);
    image
}

fn mip_metadata(mips: &DecodedMips, wrap: WrapRecipe) -> TextureData {
    mip_metadata_with(
        mips,
        texture_format(mips.layout().storage, wrap.linear()),
        Some(sampler_from_iw4(
            wrap.sampler_state,
            mips.layout().levels,
            wrap.alpha_test_color,
        )),
    )
}

pub(super) fn mip_metadata_with(
    mips: &DecodedMips,
    format: TextureFormat,
    sampler: Option<wgpu_types::SamplerDescriptor<Option<&'static str>>>,
) -> TextureData {
    let layout = mips.layout();
    let mut image = TextureData::new_uninit(
        Extent3d {
            width: layout.width,
            height: layout.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        format,
        false,
    );
    image.texture_descriptor.mip_level_count = layout.levels;
    image.sampler = sampler;
    image.high_mip_cache_key = mips.high_mip_cache_key();
    image
}

pub(super) fn pack_material_cubemap(cube: &DecodedCubemap, srgb: bool) -> TextureData {
    let mut image = cubemap_metadata(cube.size, srgb, false);
    image.data = Some(cube.texels.clone());
    image
}

pub(super) fn cubemap_metadata(size: u32, srgb: bool, retain_cpu: bool) -> TextureData {
    let mut image = TextureData::new_uninit(
        Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        if srgb {
            TextureFormat::Rgba8UnormSrgb
        } else {
            TextureFormat::Rgba8Unorm
        },
        retain_cpu,
    );
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..Default::default()
    });
    let mut sampler = crate::linear_sampler();
    sampler.address_mode_u = wgpu_types::AddressMode::ClampToEdge;
    sampler.address_mode_v = wgpu_types::AddressMode::ClampToEdge;
    sampler.address_mode_w = wgpu_types::AddressMode::ClampToEdge;
    image.sampler = Some(sampler);
    image
}

pub(super) fn image_bytes(image: &TextureData) -> u64 {
    image.data.as_ref().map_or(0, |data| data.len()) as u64
}
