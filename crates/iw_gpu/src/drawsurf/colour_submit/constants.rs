use crate::contracts::{NativeDevice, NativeQueue};
type ConstantPackCache = HashMap<(usize, usize), (u32, Arc<PassConstantBuffers>, Arc<[u32]>, u32)>;

use super::as_u32;
use super::constant_patch::{ConstantPatchBatch, ConstantSourceKey, GpuConstantPatches};
use crate::drawsurf::exact_pipeline::ExactPipelineRegistry;
use crate::drawsurf::gpu_prepare::{ConstantPackRefusal, ConstantPatchSite, PassConstantBuffers};
use crate::drawsurf::gpu_resources::padded_upload_len;
use asset_material::runtime::{
    ExecutablePassView, PackedCodeConstantLane, PortId, RuntimeShaderStage,
};
use frame::collections::HashMap;
use std::sync::Arc;
use wgpu::BindGroup;
use wgpu::{
    BindGroupEntry, BindingResource, Buffer, BufferBinding, BufferDescriptor, BufferUsages,
};

#[derive(Default)]
pub(super) struct GpuConstantArena {
    buffer: Option<Buffer>,
    capacity: u64,
    pub(super) bind_group: Option<BindGroup>,
    uploaded_len: usize,
    dirty_scratch: Vec<(usize, usize)>,
    material_buffer: Option<Buffer>,
    material_capacity: u64,
    material_uploaded: usize,
    constant_patches: GpuConstantPatches,
}

pub(super) type ArenaDirty = (usize, usize);

fn coalesce_gpu_dirty(ranges: &mut Vec<(usize, usize)>) {
    if ranges.is_empty() {
        return;
    }
    ranges.sort_unstable_by_key(|range| range.0);
    let mut merged = 0;
    for i in 1..ranges.len() {
        let (start, end) = ranges[i];
        const MAX_UPLOAD_GAP: usize = 16 * 1024;
        if start.saturating_sub(ranges[merged].1) <= MAX_UPLOAD_GAP {
            ranges[merged].1 = ranges[merged].1.max(end);
        } else {
            merged += 1;
            ranges[merged] = (start, end);
        }
    }
    ranges.truncate(merged + 1);
}

fn aligned_backing_span(start: usize, end: usize, backing_len: usize) -> Option<(usize, usize)> {
    if start >= end || start >= backing_len {
        return None;
    }
    let end = end.min(backing_len);
    let start = start / 4 * 4;
    let end = end.next_multiple_of(4).min(backing_len);
    if start >= end || !(end - start).is_multiple_of(4) {
        return None;
    }
    Some((start, end))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PlacedPackKey {
    placement_domain: u32,
    port: PortId,
    local: usize,
    slots: usize,
    drawsurf_key: u64,
    pass_index: u32,
    gpu_owner: Option<u64>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ResidentConstantSpan {
    slot: usize,
    base: u32,
    revision: u64,
}

#[derive(Clone, Debug)]
enum PatchRowSource {
    Direct { index: u16, row: u16 },
    MaterialColor(Arc<[u16]>),
}

#[derive(Clone, Debug)]
struct PlacedSpan {
    base: u32,
    len: usize,
    stamp: u32,
    version: u64,

    vertex_len: u32,
    pixel_len: u32,

    lanes: Vec<ConstantPatchSite>,
    patch_rows: Vec<(u32, PatchRowSource)>,
    patch_revision: u64,
}

pub(super) struct PlacedConstants {
    pub(super) drawsurf_key: u64,
    pub(super) execution_pass_index: u32,
    pub(super) placement_domain: u32,
    pub(super) gpu_owner: Option<u64>,
}

impl PlacedConstants {
    fn key(&self, executable: ExecutablePassView<'_>, slots: &Arc<[u32]>) -> PlacedPackKey {
        PlacedPackKey {
            placement_domain: self.placement_domain,
            port: executable.port,
            local: executable
                .local_banks
                .map(|banks| Arc::as_ptr(banks) as usize)
                .unwrap_or(0),
            slots: Arc::as_ptr(slots).cast::<u32>() as usize,
            drawsurf_key: self.drawsurf_key,
            pass_index: self.execution_pass_index,
            gpu_owner: self.gpu_owner,
        }
    }
}

type FreeSpans = HashMap<usize, Vec<u32>>;

fn take_exact_free(free: &mut FreeSpans, need: usize) -> Option<u32> {
    free.get_mut(&need)?.pop()
}

fn recycle_span(free: &mut FreeSpans, base: u32, len: usize) {
    free.entry(len).or_default().push(base);
}

struct SpanSource<'a, F> {
    lanes: &'a [PackedCodeConstantLane],
    vertex_len: usize,
    pixel_len: usize,
    material_base: Option<u32>,
    uber_class: Option<asset_material::runtime::uber::UberClass>,
    gpu_patch: bool,
    pack: F,
}

impl<F> SpanSource<'_, F> {
    fn sites(&self) -> Vec<ConstantPatchSite> {
        self.lanes
            .iter()
            .map(ConstantPatchSite::from_lane)
            .collect()
    }

    /// Final ordered source for every destination. A compute invocation
    /// owns a whole row, so overlapping authored code writes cannot race.
    fn patch_rows(&self) -> Result<Vec<(u32, PatchRowSource)>, ConstantPackRefusal> {
        if !self.gpu_patch {
            return Ok(Vec::new());
        }
        let mut rows = vec![None; self.vertex_len + self.pixel_len];
        if let Some(class) = self.uber_class {
            let mut color = Vec::new();
            super::super::admitted::visit_uber_code_rows(
                class,
                self.lanes,
                |dst, lane, row, conditional| {
                    if conditional {
                        color.push(row);
                    } else {
                        rows[dst as usize] = Some(PatchRowSource::Direct {
                            index: lane.index,
                            row,
                        });
                    }
                },
            )?;
            if !color.is_empty() {
                rows[14] = Some(PatchRowSource::MaterialColor(color.into()));
            }
        } else {
            for lane in self.lanes {
                let site = ConstantPatchSite::from_lane(lane);
                let bank_off = if site.stage == RuntimeShaderStage::Pixel {
                    self.vertex_len
                } else {
                    0
                };
                let first = usize::from(site.destination);
                for offset in 0..usize::from(site.row_count) {
                    if let Some(row) = rows.get_mut(bank_off + first + offset) {
                        *row = Some(PatchRowSource::Direct {
                            index: site.source_index,
                            row: u16::from(site.source_row) + offset as u16,
                        });
                    }
                }
            }
        }
        Ok(rows
            .into_iter()
            .enumerate()
            .filter_map(|(dst, row)| {
                row.map(|source| (u32::try_from(dst).expect("constant row index"), source))
            })
            .collect())
    }

    fn resident_layout_matches(&self, recorded: &[ConstantPatchSite]) -> bool {
        self.gpu_patch
            && recorded.len() == self.lanes.len()
            && recorded.iter().zip(self.lanes).all(|(site, lane)| {
                *site == ConstantPatchSite::from_lane(lane) && site.source_rows(lane).is_some()
            })
    }

    fn patch_span(
        &self,
        span: &mut [u8],
        span_start: usize,
        recorded: &[ConstantPatchSite],
        dirty: &mut Vec<(usize, usize)>,
    ) -> Option<()> {
        if self.uber_class.is_some() {
            return None;
        }
        let vertex_len = self.vertex_len;
        let pixel_len = self.pixel_len;
        let material_row = self.material_base.map(|base| [base, 0, 0, 0]);
        if recorded.len() != self.lanes.len() {
            return None;
        }
        let mut touched: Option<(usize, usize)> = None;
        let mark = |at: usize, end: usize, touched: &mut Option<(usize, usize)>| match touched {
            Some((lo, hi)) => {
                *lo = (*lo).min(at);
                *hi = (*hi).max(end);
            }
            None => *touched = Some((at, end)),
        };
        for (site, lane) in recorded.iter().zip(self.lanes) {
            if *site != ConstantPatchSite::from_lane(lane) {
                return None;
            }
            let rows = site.source_rows(lane)?;
            let (bank_off, bank_len) = if site.stage == RuntimeShaderStage::Pixel {
                (vertex_len, pixel_len)
            } else {
                (0, vertex_len)
            };
            let first = usize::from(site.destination);
            let count = usize::from(site.row_count);
            if first.saturating_add(count) > bank_len || rows.len() != count {
                return None;
            }
            let at = (bank_off + first) * 16;
            let end = at + count * 16;
            if end > span.len() {
                return None;
            }
            let bytes: &[u8] = bytemuck::cast_slice(rows);
            if span[at..end] != *bytes {
                span[at..end].copy_from_slice(bytes);
                mark(at, end, &mut touched);
            }
        }
        let tail = (vertex_len + pixel_len) * 16;
        let bytes: &[u8] = material_row.as_ref().map_or(&[], bytemuck::bytes_of);
        if tail + bytes.len() > span.len() {
            return None;
        }
        if span[tail..tail + bytes.len()] != *bytes {
            span[tail..tail + bytes.len()].copy_from_slice(bytes);
            mark(tail, tail + bytes.len(), &mut touched);
        }
        if let Some((lo, hi)) = touched {
            dirty.push((span_start + lo, span_start + hi));
        }
        Some(())
    }
}

fn place_span(placed: &mut Vec<u8>, free: &mut FreeSpans, packed: &[u8]) -> (u32, usize) {
    if let Some(base) = take_exact_free(free, packed.len()) {
        let start = base as usize * 16;
        placed[start..start + packed.len()].copy_from_slice(packed);
        (base, start)
    } else {
        let start = placed.len();
        placed.extend_from_slice(packed);
        (
            u32::try_from(start / 16).expect("exact constant arena row fits u32"),
            start,
        )
    }
}

/// Stable GPU offsets for resolved material bindings. A variant includes the
/// scene-dependent lightmap, probe and code-texture slots.
pub(super) struct MaterialSlotRows {
    rows: Vec<u32>,
    index: HashMap<Arc<[u32]>, u32>,
}

impl Default for MaterialSlotRows {
    fn default() -> Self {
        Self {
            rows: vec![0],
            index: HashMap::default(),
        }
    }
}

impl MaterialSlotRows {
    pub(super) fn intern(&mut self, slots: &Arc<[u32]>) -> Option<u32> {
        if slots.is_empty() {
            return None;
        }
        if let Some(&base) = self.index.get(slots.as_ref()) {
            return Some(base);
        }
        let base = u32::try_from(self.rows.len()).expect("material slot index fits u32");
        self.rows.extend_from_slice(slots);
        self.index.insert(Arc::clone(slots), base);
        Some(base)
    }

    pub(super) fn rows(&self) -> &[u32] {
        &self.rows
    }
}

#[derive(Default)]
pub(super) struct ArenaPack {
    material_slots: MaterialSlotRows,
    bytes: Vec<u8>,
    seen: ConstantPackCache,

    // Cold admission uses the key; resident draws hold a numbered span slot.
    // A recycled slot always receives a new patch revision.
    placed_index: HashMap<PlacedPackKey, usize>,
    placed_spans: Vec<Option<(PlacedPackKey, PlacedSpan)>>,
    placed_slots_free: Vec<usize>,
    free: FreeSpans,
    stamp: u32,
    dirty: Vec<ArenaDirty>,

    pack_scratch: Vec<u8>,
    placed_dirty_scratch: Vec<(usize, usize)>,
    constant_patches: ConstantPatchBatch,
    patch_revision: u64,
    patch_active: Vec<(u32, u64, u64)>,
    patch_source_shape: u64,
    patch_active_scratch: Vec<(u32, u64, u64)>,
}

impl ArenaPack {
    fn intern_placed_span<F>(
        &mut self,
        key: PlacedPackKey,
        version: u64,
        source: SpanSource<'_, F>,
    ) -> Result<u32, ConstantPackRefusal>
    where
        F: FnOnce(&mut Vec<u8>) -> Result<(), ConstantPackRefusal>,
    {
        let Self {
            placed_index: intern,
            placed_spans: spans,
            placed_slots_free: free_slots,
            bytes: placed,
            stamp,
            placed_dirty_scratch: dirty,
            free,
            pack_scratch: scratch,
            patch_revision,
            ..
        } = self;
        let stamp = *stamp;
        if let Some(&slot) = intern.get(&key) {
            let (_, entry) = spans[slot].as_mut().expect("indexed placed span");
            entry.stamp = stamp;
            if entry.version == version {
                return Ok(entry.base);
            }
            if entry.vertex_len as usize == source.vertex_len
                && entry.pixel_len as usize == source.pixel_len
                && source.resident_layout_matches(&entry.lanes)
            {
                entry.version = version;
                return Ok(entry.base);
            }
            let start = entry.base as usize * 16;
            if start.saturating_add(entry.len) <= placed.len()
                && entry.vertex_len as usize == source.vertex_len
                && entry.pixel_len as usize == source.pixel_len
                && !source.gpu_patch
                && source
                    .patch_span(
                        &mut placed[start..start + entry.len],
                        start,
                        &entry.lanes,
                        dirty,
                    )
                    .is_some()
            {
                entry.version = version;
                return Ok(entry.base);
            }
            scratch.clear();
            let patch_rows = source.patch_rows()?;
            let packed = scratch;
            (source.pack)(packed)?;
            if packed.len() == entry.len && start.saturating_add(entry.len) <= placed.len() {
                placed[start..start + entry.len].copy_from_slice(packed);
                entry.version = version;
                entry.lanes.clear();
                entry
                    .lanes
                    .extend(source.lanes.iter().map(ConstantPatchSite::from_lane));
                entry.vertex_len = as_u32(source.vertex_len);
                entry.pixel_len = as_u32(source.pixel_len);
                entry.patch_rows = patch_rows;
                *patch_revision = patch_revision.wrapping_add(1);
                entry.patch_revision = *patch_revision;
                dirty.push((start, start + entry.len));
                return Ok(entry.base);
            }
            recycle_span(free, entry.base, entry.len);
            let (base, start) = place_span(placed, free, packed);
            entry.base = base;
            entry.len = packed.len();
            entry.version = version;
            entry.lanes.clear();
            entry
                .lanes
                .extend(source.lanes.iter().map(ConstantPatchSite::from_lane));
            entry.vertex_len = as_u32(source.vertex_len);
            entry.pixel_len = as_u32(source.pixel_len);
            entry.patch_rows = patch_rows;
            *patch_revision = patch_revision.wrapping_add(1);
            entry.patch_revision = *patch_revision;
            dirty.push((start, start + packed.len()));
            return Ok(base);
        }
        scratch.clear();
        let sites = source.sites();
        let patch_rows = source.patch_rows()?;
        let vertex_len = source.vertex_len;
        let pixel_len = source.pixel_len;
        let packed = scratch;
        (source.pack)(packed)?;
        let (base, start) = place_span(placed, free, packed);
        *patch_revision = patch_revision.wrapping_add(1);
        let entry = (
            key,
            PlacedSpan {
                base,
                len: packed.len(),
                stamp,
                version,
                vertex_len: as_u32(vertex_len),
                pixel_len: as_u32(pixel_len),
                lanes: sites,
                patch_rows,
                patch_revision: *patch_revision,
            },
        );
        let slot = if let Some(slot) = free_slots.pop() {
            spans[slot] = Some(entry);
            slot
        } else {
            let slot = spans.len();
            spans.push(Some(entry));
            slot
        };
        intern.insert(key, slot);
        dirty.push((start, start + packed.len()));
        Ok(base)
    }

    pub(super) fn prepare_constant_patches(
        &mut self,
        source_shape: u64,
        mut canonicalize: impl FnMut(ConstantSourceKey) -> ConstantSourceKey,
        lookup: impl FnMut(ConstantSourceKey) -> Option<[u32; 4]>,
    ) {
        self.patch_active_scratch.clear();
        // Slot order is stable for the same admitted set; no hash iteration sort.
        for (key, span) in self.placed_spans.iter().flatten() {
            if let Some(owner) = key.gpu_owner
                && span.stamp == self.stamp
            {
                self.patch_active_scratch
                    .push((span.base, owner, span.patch_revision));
            }
        }
        if self.patch_active != self.patch_active_scratch || self.patch_source_shape != source_shape
        {
            self.patch_source_shape = source_shape;
            std::mem::swap(&mut self.patch_active, &mut self.patch_active_scratch);
            self.constant_patches.begin_program();
            for (key, span) in self.placed_spans.iter().flatten() {
                let Some(owner) = key.gpu_owner.filter(|_| span.stamp == self.stamp) else {
                    continue;
                };
                for (destination, source) in &span.patch_rows {
                    let destination = span
                        .base
                        .checked_add(*destination)
                        .expect("constant patch destination");
                    match source {
                        PatchRowSource::Direct { index, row } => self.constant_patches.push(
                            destination,
                            canonicalize(ConstantSourceKey {
                                owner,
                                index: *index,
                                row: *row,
                            }),
                        ),
                        PatchRowSource::MaterialColor(rows) => {
                            let key = canonicalize(ConstantSourceKey {
                                owner,
                                index: 0x24,
                                row: 0,
                            });
                            self.constant_patches.push_material_color(
                                destination,
                                key.owner,
                                Arc::clone(rows),
                            );
                        }
                    }
                }
            }
        }
        self.update_patch_values(lookup);
    }

    pub(super) fn update_patch_values(
        &mut self,
        lookup: impl FnMut(ConstantSourceKey) -> Option<[u32; 4]>,
    ) {
        self.constant_patches.update_values(lookup);
    }

    pub(super) fn upload(
        &mut self,
        arena: &mut GpuConstantArena,
        layout: Option<&crate::resources::pipeline::BindingLayout>,
        registry: &ExactPipelineRegistry,
        device: &NativeDevice,
        queue: &NativeQueue,
        label: &'static str,
    ) {
        let mut dirty = std::mem::take(&mut self.dirty);
        arena.upload(
            PackedArenaUpdate {
                material_slots: self.material_slots.rows(),
                bytes: &self.bytes,
                dirty: &dirty,
            },
            layout,
            registry,
            device,
            queue,
            label,
        );
        if let Some(buffer) = arena.buffer.as_ref() {
            arena
                .constant_patches
                .upload(&self.constant_patches, buffer, device, queue);
        }
        dirty.clear();
        self.dirty = dirty;
    }

    pub(super) fn begin_list(&mut self) {
        let live = self.stamp;
        let free = &mut self.free;
        self.seen.retain(|_, (base, constants, slots, stamp)| {
            if *stamp == live {
                return true;
            }
            let len = std::mem::size_of_val(constants.vertex.as_slice())
                + std::mem::size_of_val(constants.pixel.as_slice())
                + usize::from(!slots.is_empty()) * 16;
            recycle_span(free, *base, len);
            false
        });
        for (slot, entry) in self.placed_spans.iter_mut().enumerate() {
            if entry.as_ref().is_some_and(|(_, span)| span.stamp != live) {
                let (key, span) = entry.take().expect("expired placed span");
                recycle_span(free, span.base, span.len);
                self.placed_index.remove(&key);
                self.placed_slots_free.push(slot);
            }
        }
        self.stamp = self.stamp.wrapping_add(1);
    }

    pub(super) fn base_for(
        &mut self,
        constants: &Arc<PassConstantBuffers>,
        slots: &Arc<[u32]>,
    ) -> u32 {
        let key = (
            Arc::as_ptr(constants) as usize,
            Arc::as_ptr(slots).cast::<u32>() as usize,
        );
        if let Some((base, _, _, stamp)) = self.seen.get_mut(&key) {
            *stamp = self.stamp;
            return *base;
        }
        self.pack_scratch.clear();
        let material_base = self.material_slots.intern(slots);
        append_constant_span(&mut self.pack_scratch, constants, material_base);
        let span = &self.pack_scratch;
        let (base, start) = place_span(&mut self.bytes, &mut self.free, span);
        self.seen.insert(
            key,
            (base, Arc::clone(constants), Arc::clone(slots), self.stamp),
        );
        self.dirty.push((start, start + span.len()));
        base
    }

    pub(super) fn append_hit(
        &mut self,
        port: &crate::drawsurf::AdmittedExactPort,
        executable: ExecutablePassView<'_>,
        slots: &Arc<[u32]>,
        placed: PlacedConstants,
    ) -> Result<(u32, Option<ResidentConstantSpan>), ConstantPackRefusal> {
        let key = placed.key(executable, slots);
        let version = executable.code_constant_id;
        let Some(banks) = executable.local_banks else {
            return Err(ConstantPackRefusal::MissingLocalBanks);
        };
        self.placed_dirty_scratch.clear();
        let (vertex_len, pixel_len) = if port.uber_class.is_some() {
            (
                asset_material::runtime::uber::UBER_VERTEX_CONST_LEN,
                asset_material::runtime::uber::UBER_PIXEL_CONST_LEN,
            )
        } else {
            (banks.vertex.len(), banks.pixel.len())
        };
        let material_base = self.material_slots.intern(slots);
        let base = self.intern_placed_span(
            key,
            version,
            SpanSource {
                lanes: executable.code_constants,
                vertex_len,
                pixel_len,
                material_base,
                uber_class: port.uber_class,
                gpu_patch: key.gpu_owner.is_some(),
                pack: |placed: &mut Vec<u8>| {
                    port.pack_hit_into(executable, placed)?;
                    append_material_base(placed, material_base);
                    Ok(())
                },
            },
        )?;
        for (start, end) in self.placed_dirty_scratch.drain(..) {
            self.dirty.push((start, end));
        }
        let resident = key
            .gpu_owner
            .and_then(|_| self.placed_index.get(&key).copied())
            .map(|slot| {
                let (_, span) = self.placed_spans[slot]
                    .as_ref()
                    .expect("indexed placed span");
                ResidentConstantSpan {
                    slot,
                    base: span.base,
                    revision: span.patch_revision,
                }
            });
        Ok((base, resident))
    }

    pub(super) fn hold_resident(&mut self, handle: ResidentConstantSpan) -> Option<u32> {
        let (_, span) = self.placed_spans.get_mut(handle.slot)?.as_mut()?;
        if span.base != handle.base || span.patch_revision != handle.revision {
            return None;
        }
        span.stamp = self.stamp;
        Some(span.base)
    }
}

pub(super) fn append_constant_span(
    bytes: &mut Vec<u8>,
    constants: &PassConstantBuffers,
    material_base: Option<u32>,
) {
    bytes.extend_from_slice(bytemuck::cast_slice(constants.vertex.as_slice()));
    bytes.extend_from_slice(bytemuck::cast_slice(constants.pixel.as_slice()));
    append_material_base(bytes, material_base);
}

fn append_material_base(bytes: &mut Vec<u8>, material_base: Option<u32>) {
    if let Some(base) = material_base {
        bytes.extend_from_slice(bytemuck::bytes_of(&[base, 0, 0, 0]));
    }
}

// A camera lane typically uses tens of KiB. Allocate headroom on its first
// publication and retain the high-water mark thereafter.
fn arena_capacity(required: usize) -> u64 {
    u64::try_from(required.max(128 * 1024))
        .expect("exact constant arena size fits u64")
        .next_power_of_two()
}

#[derive(Debug, PartialEq, Eq)]
enum ArenaUploadPlan {
    Idle,
    Full,
    Ranges,
}

fn plan_arena_upload(
    old_len: usize,
    total_len: usize,
    resize: bool,
    dirty_empty: bool,
) -> ArenaUploadPlan {
    if resize {
        return ArenaUploadPlan::Full;
    }
    if total_len == 0 || (old_len == total_len && dirty_empty) {
        return ArenaUploadPlan::Idle;
    }
    ArenaUploadPlan::Ranges
}

pub(super) struct PackedArenaUpdate<'a> {
    pub(super) material_slots: &'a [u32],
    pub(super) bytes: &'a [u8],
    pub(super) dirty: &'a [ArenaDirty],
}

impl GpuConstantArena {
    pub(super) fn encode_constant_patches(&self, encoder: &mut wgpu::CommandEncoder) {
        self.constant_patches.encode(encoder);
    }

    pub(super) fn upload(
        &mut self,
        update: PackedArenaUpdate<'_>,
        layout: Option<&crate::resources::pipeline::BindingLayout>,
        registry: &ExactPipelineRegistry,
        device: &NativeDevice,
        queue: &NativeQueue,
        label: &'static str,
    ) -> usize {
        let PackedArenaUpdate {
            material_slots,
            bytes,
            dirty,
        } = update;
        let arena = self;
        let total_len = bytes.len();
        let required = padded_upload_len(total_len);
        let resize = arena.buffer.is_none()
            || u64::try_from(required).expect("constant arena size fits u64") > arena.capacity;
        if resize {
            arena.capacity = arena_capacity(required);
            arena.buffer = Some(device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size: arena.capacity,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            arena.bind_group = None;
            arena.uploaded_len = 0;
            perf::counter!("arena_realloc", "iw4l.render", 1.0);
        }

        let material_bytes: &[u8] = bytemuck::cast_slice(material_slots);
        let material_size = material_bytes.len() as u64;
        if arena.material_buffer.is_none() || material_size > arena.material_capacity {
            arena.material_capacity = arena_capacity(material_bytes.len());
            arena.material_buffer = Some(device.create_buffer(&BufferDescriptor {
                label: Some("resolved_gpu_material_slots"),
                size: arena.material_capacity,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            arena.bind_group = None;
            arena.material_uploaded = 0;
        }
        let start = if arena.material_uploaded > material_bytes.len() {
            0
        } else {
            arena.material_uploaded
        };
        if start < material_bytes.len() {
            queue.write_buffer(
                arena
                    .material_buffer
                    .as_ref()
                    .expect("material arena exists"),
                start as u64,
                &material_bytes[start..],
            );
        }
        arena.material_uploaded = material_bytes.len();

        let old_len = arena.uploaded_len;
        let plan = plan_arena_upload(old_len, total_len, resize, dirty.is_empty());
        perf::counter!("arena_used_bytes", "iw4l.render", total_len as f64);
        perf::counter!("arena_capacity_bytes", "iw4l.render", arena.capacity as f64);
        let logical_dirty_bytes: usize = dirty
            .iter()
            .copied()
            .map(|(start, end)| end.saturating_sub(start))
            .sum();
        perf::counter!(
            "arena_dirty_bytes",
            "iw4l.render",
            logical_dirty_bytes as f64
        );
        let mut uploaded_bytes: usize = 0;
        let mut upload_calls: u32 = 0;

        match plan {
            ArenaUploadPlan::Idle => {}
            ArenaUploadPlan::Full => {
                if total_len > 0 {
                    queue.write_buffer(
                        arena.buffer.as_ref().expect("constant arena exists"),
                        0,
                        bytes,
                    );
                    arena.uploaded_len = total_len;
                    uploaded_bytes = total_len;
                    upload_calls = 1;
                    perf::counter!("arena_full_resize", "iw4l.render", 1.0);
                }
            }
            ArenaUploadPlan::Ranges => {
                let grew = total_len > old_len;
                arena.uploaded_len = total_len;
                let mut gpu_ranges = std::mem::take(&mut arena.dirty_scratch);
                gpu_ranges.clear();
                gpu_ranges.extend_from_slice(dirty);
                if grew {
                    gpu_ranges.push((old_len, total_len));
                }
                coalesce_gpu_dirty(&mut gpu_ranges);
                for &(start, end) in gpu_ranges.iter() {
                    let Some((start, end)) = aligned_backing_span(start, end, total_len) else {
                        continue;
                    };
                    upload_calls = upload_calls.saturating_add(1);
                    uploaded_bytes = uploaded_bytes.saturating_add(end.saturating_sub(start));
                    queue.write_buffer(
                        arena.buffer.as_ref().expect("constant arena exists"),
                        start as u64,
                        &bytes[start..end],
                    );
                }
                gpu_ranges.clear();
                arena.dirty_scratch = gpu_ranges;
            }
        }
        perf::counter!("arena_uploaded_bytes", "iw4l.render", uploaded_bytes as f64);
        perf::counter!("arena_upload_calls", "iw4l.render", f64::from(upload_calls));
        if arena.bind_group.is_none()
            && let Some(layout_source) = layout
        {
            let bgl = registry.bind_group_layout(device, layout_source);
            let bind_group = device
                .wgpu_device()
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("iw4_exact_constant_arena"),
                    layout: &bgl,
                    entries: &[
                        BindGroupEntry {
                            binding: 0,
                            resource: BindingResource::Buffer(BufferBinding {
                                buffer: arena.buffer.as_ref().expect("constant arena exists"),
                                offset: 0,
                                size: None,
                            }),
                        },
                        BindGroupEntry {
                            binding: 1,
                            resource: BindingResource::Buffer(BufferBinding {
                                buffer: arena
                                    .material_buffer
                                    .as_ref()
                                    .expect("material arena exists"),
                                offset: 0,
                                size: None,
                            }),
                        },
                    ],
                });
            arena.bind_group = Some(bind_group);
        }
        total_len
    }
}
