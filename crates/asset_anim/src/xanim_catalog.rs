use std::collections::HashMap;
use std::ops::Deref;
use std::sync::{Arc, Mutex};

use asset_iw4::size as sz;
use fastfile_iw4::{
    AssetLinkSink, AssetType, Ptr, Result, ScriptStrings, XAnimPartsGeometry, ZoneStream,
};

use crate::asset_graph::ZoneOwner;
use crate::xanim_clip::{AnimClip, ClipNotify, RawDeltaQuat, RawDeltaTrans, RawXAnimParts};
use asset_core::FamilyId;

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct XAnimKey {
    pub namespace: FamilyId,
    pub name: String,
}

impl XAnimKey {
    pub fn new(namespace: FamilyId, name: &str) -> Self {
        Self {
            namespace,
            name: ascii_lower(name),
        }
    }

    pub fn display(&self) -> String {
        format!("{}:anim/{}", self.namespace.as_str(), self.name)
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CapturedXAnim {
    pub namespace: FamilyId,
    pub parts: Arc<RawXAnimParts>,
}

impl CapturedXAnim {
    pub fn key(&self) -> XAnimKey {
        XAnimKey::new(self.namespace, &self.parts.name)
    }
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct XAnimCatalog {
    entries: Vec<CapturedXAnim>,

    indices: HashMap<XAnimKey, usize>,

    order: Vec<XAnimKey>,

    zones: Vec<ZoneOwner>,

    #[serde(skip)]
    decoded: Mutex<Vec<Option<Arc<AnimClip>>>>,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct XAnimBuild {
    catalog: XAnimCatalog,
    capture_zone: ZoneOwner,
    capture_ns: Option<FamilyId>,
    pub capture_gaps: usize,
    #[serde(skip)]
    strings: ScriptStrings,
}

impl Clone for XAnimCatalog {
    fn clone(&self) -> Self {
        let decoded = self
            .decoded
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
        Self {
            entries: self.entries.clone(),
            indices: self.indices.clone(),
            order: self.order.clone(),
            zones: self.zones.clone(),
            decoded: Mutex::new(decoded),
        }
    }
}

impl Deref for XAnimBuild {
    type Target = XAnimCatalog;

    fn deref(&self) -> &Self::Target {
        &self.catalog
    }
}

impl XAnimBuild {
    pub fn restore_cooked_decode_slots(&mut self) {
        let decoded = self.catalog.decoded.get_mut().unwrap_or_else(|e| e.into_inner());
        decoded.resize(self.catalog.entries.len(), None);
    }
}

impl XAnimCatalog {
    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn get(&self, ns: FamilyId, name: &str) -> Option<&CapturedXAnim> {
        self.entries.get(self.index_by_name(ns, name)?)
    }

    pub fn hint_edge(
        &self,
        hint: Option<&str>,
        ns: FamilyId,
    ) -> asset_core::AssetEdge<asset_core::XAnimSpace> {
        match hint.filter(|name| !name.is_empty()) {
            None => asset_core::AssetEdge::Absent,
            Some(name) => match self.index_by_name(ns, name) {
                Some(index) => asset_core::AssetEdge::bind_order(index, self.zone_of(index)),
                None => asset_core::AssetEdge::Unresolved(asset_core::AssetEdgeReason::CatalogMiss),
            },
        }
    }

    fn has_key(&self, key: &XAnimKey) -> bool {
        self.indices.contains_key(key)
    }

    pub fn index_by_name(&self, ns: FamilyId, name: &str) -> Option<usize> {
        self.indices.get(&XAnimKey::new(ns, name)).copied()
    }

    pub fn zone_of(&self, index: usize) -> ZoneOwner {
        self.zones
            .get(index)
            .copied()
            .unwrap_or(asset_core::ZoneOwner::UNKNOWN)
    }

    pub fn name_at(&self, index: usize) -> Option<&str> {
        self.order.get(index).map(|k| k.name.as_str())
    }

    pub fn clip_at(&self, index: usize) -> Option<Arc<AnimClip>> {
        let captured = self.entries.get(index)?;
        {
            let decoded = self
                .decoded
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            if let Some(clip) = decoded.get(index).and_then(Option::as_ref) {
                return Some(Arc::clone(clip));
            }
        }
        let arc = Arc::new(AnimClip::from_parts(&captured.parts).ok()?);
        let mut decoded = self
            .decoded
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let slot = decoded.get_mut(index)?;
        Some(Arc::clone(slot.get_or_insert(arc)))
    }

    pub fn clip(&self, ns: FamilyId, name: &str) -> Option<Arc<AnimClip>> {
        self.clip_at(self.index_by_name(ns, name)?)
    }

    pub fn decode(&self, ns: FamilyId, name: &str) -> Option<AnimClip> {
        let captured = self.get(ns, name)?;
        AnimClip::from_parts(&captured.parts).ok()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.order.iter().map(|k| k.name.as_str())
    }

    pub fn namespace_count(&self, ns: FamilyId) -> usize {
        self.order.iter().filter(|k| k.namespace == ns).count()
    }

    pub fn collide_name_count(&self) -> usize {
        let mut seen: HashMap<&str, std::collections::BTreeSet<FamilyId>> = HashMap::new();
        for key in &self.order {
            seen.entry(&key.name).or_default().insert(key.namespace);
        }
        seen.values().filter(|families| families.len() >= 2).count()
    }
}

impl XAnimBuild {
    pub fn publish(self) -> XAnimCatalog {
        self.catalog
    }

    pub fn set_strings(&mut self, strings: ScriptStrings) {
        self.strings = strings;
    }

    pub fn set_capture_ns(&mut self, ns: FamilyId) {
        self.capture_ns = Some(ns);
    }

    pub fn set_capture_zone(&mut self, zone: ZoneOwner) {
        self.capture_zone = zone;
    }

    pub fn insert_captured(&mut self, captured: CapturedXAnim) {
        self.insert_in(
            self.capture_ns
                .expect("asset capture requires an explicit family"),
            captured,
        );
    }

    pub fn insert_in(&mut self, ns: FamilyId, mut captured: CapturedXAnim) {
        captured.namespace = ns;
        let key = captured.key();
        self.retain(key, captured);
    }

    fn retain(&mut self, key: XAnimKey, captured: CapturedXAnim) {
        let mut decoded = self
            .catalog
            .decoded
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(&pos) = self.catalog.indices.get(&key) {
            self.catalog.zones[pos] = self.capture_zone;
            self.catalog.entries[pos] = captured;
            decoded[pos] = None;
        } else {
            self.catalog
                .indices
                .insert(key.clone(), self.catalog.entries.len());
            self.catalog.order.push(key.clone());
            self.catalog.zones.push(self.capture_zone);
            self.catalog.entries.push(captured);
            decoded.push(None);
        }
    }

    pub fn absorb(&mut self, mut local: Self) -> usize {
        self.capture_gaps = self.capture_gaps.saturating_add(local.capture_gaps);
        let saved_zone = self.capture_zone;
        let saved_ns = self.capture_ns;
        let mut added = 0;
        let order = std::mem::take(&mut local.catalog.order);
        let entries = std::mem::take(&mut local.catalog.entries);
        for (i, (key, captured)) in order.into_iter().zip(entries).enumerate() {
            let vacant = !self.catalog.has_key(&key);
            self.capture_zone = local
                .catalog
                .zones
                .get(i)
                .copied()
                .unwrap_or(local.capture_zone);
            self.capture_ns = Some(key.namespace);
            self.retain(key, captured);
            if vacant {
                added += 1;
            }
        }
        self.capture_zone = saved_zone;
        self.capture_ns = saved_ns;
        added
    }

    pub fn absorb_local(&mut self, local: Self) {
        let _ = self.absorb(local);
    }
}

impl XAnimBuild {
    pub fn absorb_vacant(&mut self, mut local: Self) -> (Vec<String>, usize) {
        let order = std::mem::take(&mut local.catalog.order);
        let entries = std::mem::take(&mut local.catalog.entries);
        let (mut added, mut kept) = (Vec::new(), 0);
        for (key, captured) in order.into_iter().zip(entries) {
            if self.catalog.has_key(&key) {
                kept += 1;
            } else {
                added.push(key.name.clone());
                self.retain(key, captured);
            }
        }
        (added, kept)
    }
}

impl AssetLinkSink for XAnimBuild {
    fn loaded(
        &mut self,
        _s: &ZoneStream<'_>,
        _ty: AssetType,
        _slot: Ptr,
        _insert_slot: Option<Ptr>,
    ) -> Result<()> {
        Ok(())
    }

    fn alias(&mut self, _ty: AssetType, _slot: Ptr, _target: Ptr) -> Result<()> {
        Ok(())
    }

    fn capture_xanim(&mut self, s: &ZoneStream<'_>, geometry: XAnimPartsGeometry) -> Result<()> {
        let Some(name_ptr) = geometry.name else {
            self.capture_gaps += 1;
            return Ok(());
        };
        let Ok(name) = s.cstr(name_ptr) else {
            self.capture_gaps += 1;
            return Ok(());
        };
        if name.is_empty() {
            self.capture_gaps += 1;
            return Ok(());
        }

        let track_count = geometry.bone_count[9] as usize;
        let mut names = Vec::with_capacity(track_count);
        if let Some(arr) = geometry.names {
            for i in 0..track_count {
                let sid = s.u16_at(arr, i * 2).unwrap_or(0);
                names.push(self.strings.get(s, sid).unwrap_or("").to_owned());
            }
        } else if track_count > 0 {
            self.capture_gaps += 1;
            return Ok(());
        }

        let mut notifies = Vec::with_capacity(geometry.notify_count);
        if let Some(arr) = geometry.notify {
            for i in 0..geometry.notify_count {
                let b = arr.at(i * sz::XANIM_NOTIFY_INFO);
                let sid = s.u16_at(b, 0).unwrap_or(0);
                let time = s.f32_at(b, 4).unwrap_or(0.0);
                notifies.push(ClipNotify {
                    name: self.strings.get(s, sid).unwrap_or("").to_owned(),
                    time,
                });
            }
        }

        let data_byte = copy_u8(s, geometry.data_byte, geometry.data_byte_count);
        let data_short = copy_u16(s, geometry.data_short, geometry.data_short_count);
        let data_int = copy_u32(s, geometry.data_int, geometry.data_int_count);
        let random_data_short = copy_u16(
            s,
            geometry.random_data_short,
            geometry.random_data_short_count,
        );
        let random_data_byte = copy_u8(
            s,
            geometry.random_data_byte,
            geometry.random_data_byte_count,
        );
        let random_data_int = copy_u32(s, geometry.random_data_int, geometry.random_data_int_count);
        let indices = if geometry.indices_are_bytes {
            copy_u8(s, geometry.indices, geometry.index_count)
                .into_iter()
                .map(u16::from)
                .collect()
        } else {
            copy_u16(s, geometry.indices, geometry.index_count)
        };
        let delta_trans = copy_delta_trans(s, geometry.delta_trans);

        self.insert_captured(CapturedXAnim {
            namespace: FamilyId::IW4,
            parts: Arc::new(RawXAnimParts {
                name: name.to_owned(),
                data_byte,
                data_short,
                data_int,
                random_data_byte,
                random_data_short,
                random_data_int,
                numframes: geometry.numframes,
                flags: geometry.flags,
                bone_count: geometry.bone_count,
                framerate: geometry.framerate,
                names,
                notifies,
                indices,
                delta_trans,
                delta_quat2: copy_delta_quat(s, geometry.delta_quat2, 2),
                delta_quat: copy_delta_quat(s, geometry.delta_quat, 4),
            }),
        });
        let _ = geometry.frequency;
        Ok(())
    }
}

fn ascii_lower(name: &str) -> String {
    name.to_ascii_lowercase()
}

fn copy_u8(s: &ZoneStream<'_>, ptr: Option<Ptr>, count: usize) -> Vec<u8> {
    let Some(p) = ptr else {
        return Vec::new();
    };
    s.slice_at(p, 0, count)
        .map(|b| b.to_vec())
        .unwrap_or(Vec::new())
}

fn copy_u16(s: &ZoneStream<'_>, ptr: Option<Ptr>, count: usize) -> Vec<u16> {
    let Some(p) = ptr else {
        return Vec::new();
    };
    let Ok(bytes) = s.slice_at(p, 0, count * 2) else {
        return Vec::new();
    };
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect()
}

fn copy_u32(s: &ZoneStream<'_>, ptr: Option<Ptr>, count: usize) -> Vec<u32> {
    let Some(p) = ptr else {
        return Vec::new();
    };
    let Ok(bytes) = s.slice_at(p, 0, count * 4) else {
        return Vec::new();
    };
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

fn copy_f32_3(s: &ZoneStream<'_>, ptr: Ptr, off: usize) -> Option<[f32; 3]> {
    let bytes = s.slice_at(ptr, off, 12).ok()?;
    Some([
        f32::from_le_bytes(bytes[0..4].try_into().ok()?),
        f32::from_le_bytes(bytes[4..8].try_into().ok()?),
        f32::from_le_bytes(bytes[8..12].try_into().ok()?),
    ])
}

fn copy_delta_trans(
    s: &ZoneStream<'_>,
    geo: fastfile_iw4::XAnimDeltaTransGeometry,
) -> Option<RawDeltaTrans> {
    if let Some(constant) = geo.constant {
        let mins = copy_f32_3(s, constant, 0)?;
        return Some(RawDeltaTrans {
            size: 0,
            small: geo.small != 0,
            mins,
            step: [0.0; 3],
            indices: Vec::new(),
            packed: Vec::new(),
        });
    }
    let mins_step = geo.mins_step?;
    let mins = copy_f32_3(s, mins_step, 0)?;
    let step = copy_f32_3(s, mins_step, 12)?;
    let n = geo.size as usize + 1;
    let indices = if geo.indices_are_bytes {
        copy_u8(s, geo.indices, n)
            .into_iter()
            .map(u16::from)
            .collect()
    } else {
        copy_u16(s, geo.indices, n)
    };
    let packed_n = if geo.small != 0 { 3 * n } else { 6 * n };
    let packed = copy_u8(s, geo.frames, packed_n);
    Some(RawDeltaTrans {
        size: geo.size,
        small: geo.small != 0,
        mins,
        step,
        indices,
        packed,
    })
}

fn copy_delta_quat(
    s: &ZoneStream<'_>,
    geo: fastfile_iw4::XAnimDeltaQuatGeometry,
    components: usize,
) -> Option<RawDeltaQuat> {
    if geo.constant.is_none() && geo.frames.is_none() && geo.indices.is_none() {
        return None;
    }
    let pointer = geo.constant.or(geo.frames);
    let count = usize::from(geo.size) + 1;
    let packed = copy_u16(s, pointer, count * components);
    let values = packed
        .chunks_exact(components)
        .map(|chunk| {
            if components == 2 {
                [0, 0, chunk[0] as i16, chunk[1] as i16]
            } else {
                [
                    chunk[0] as i16,
                    chunk[1] as i16,
                    chunk[2] as i16,
                    chunk[3] as i16,
                ]
            }
        })
        .collect();
    let indices = if geo.size == 0 {
        Vec::new()
    } else if geo.indices_are_bytes {
        copy_u8(s, geo.indices, count)
            .into_iter()
            .map(u16::from)
            .collect()
    } else {
        copy_u16(s, geo.indices, count)
    };
    Some(RawDeltaQuat {
        size: geo.size,
        indices,
        values,
    })
}
