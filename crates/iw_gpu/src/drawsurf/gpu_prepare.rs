use crate::contracts::{WgpuBindLayoutEntry, WgpuPassLayout};
use asset_material::runtime::{
    ConstantBinding, ConstantSource, PackedCodeConstantLane, RuntimeShaderStage,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassConstantBuffers {
    pub vertex: Vec<[u32; 4]>,
    pub pixel: Vec<[u32; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConstantPackRefusal {
    ExecutablePairMismatch,
    MissingLocalBanks,
    DestinationPastConstantBlock {
        stage: RuntimeShaderStage,
        destination: u16,
        block_len: usize,
    },
    MissingConstantRegister {
        stage: RuntimeShaderStage,
        register: u16,
        source: ConstantSource,
    },
}

/// The numeric patch contract used by packed CPU banks and resident GPU
/// constant spans. A site identifies the original code row without changing
/// any shader arithmetic or interpreting its bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ConstantPatchSite {
    pub stage: RuntimeShaderStage,
    pub destination: u16,
    pub source_index: u16,
    pub source_row: u8,
    pub row_count: u8,
}

impl ConstantPatchSite {
    pub fn from_lane(lane: &PackedCodeConstantLane) -> Self {
        Self {
            stage: lane.stage,
            destination: lane.destination,
            source_index: lane.index,
            source_row: lane.first_row,
            row_count: lane.row_count,
        }
    }

    pub fn source_rows<'a>(&self, lane: &'a PackedCodeConstantLane) -> Option<&'a [[u32; 4]]> {
        let first = usize::from(self.source_row);
        lane.rows.get(first..first + usize::from(self.row_count))
    }
}

pub(super) fn visit_constant_patches(
    lanes: &[PackedCodeConstantLane],
    vertex_len: usize,
    pixel_len: usize,
    mut write: impl FnMut(ConstantPatchSite, &[[u32; 4]]),
) -> Result<u32, ConstantPackRefusal> {
    let mut written = 0u32;
    for lane in lanes {
        let site = ConstantPatchSite::from_lane(lane);
        let bank_len = match site.stage {
            RuntimeShaderStage::Vertex => vertex_len,
            RuntimeShaderStage::Pixel => pixel_len,
        };
        let rows = site
            .source_rows(lane)
            .ok_or(ConstantPackRefusal::MissingConstantRegister {
                stage: site.stage,
                register: site.destination,
                source: ConstantSource::Code {
                    index: site.source_index,
                    row: site.source_row,
                },
            })?;
        let end = usize::from(site.destination) + rows.len();
        if end > bank_len || end > u16::MAX as usize + 1 {
            return Err(ConstantPackRefusal::DestinationPastConstantBlock {
                stage: site.stage,
                destination: u16::try_from(end.saturating_sub(1)).unwrap_or(u16::MAX),
                block_len: bank_len,
            });
        }
        write(site, rows);
        written = written.saturating_add(u32::from(site.row_count));
    }
    Ok(written)
}

pub(super) fn overlay_packed_code_in_bytes(
    lanes: &[PackedCodeConstantLane],
    span: &mut [u8],
    vertex_len: usize,
    pixel_len: usize,
) -> Result<(), ConstantPackRefusal> {
    visit_constant_patches(lanes, vertex_len, pixel_len, |site, rows| {
        let bank_off = match site.stage {
            RuntimeShaderStage::Vertex => 0,
            RuntimeShaderStage::Pixel => vertex_len,
        };
        let at = (bank_off + usize::from(site.destination)) * 16;
        let bytes: &[u8] = bytemuck::cast_slice(rows);
        span[at..at + bytes.len()].copy_from_slice(bytes);
    })
    .map(|_| ())
}

pub(super) fn require_abi_rows_with_lanes(
    stage: RuntimeShaderStage,
    bindings: &[ConstantBinding],
    seed_written: &[bool],
    lanes: &[PackedCodeConstantLane],
) -> Result<(), ConstantPackRefusal> {
    let mut covered = [0u64; 4];
    for lane in lanes.iter().filter(|lane| lane.stage == stage) {
        let first = usize::from(lane.destination);
        for register in first..first.saturating_add(usize::from(lane.row_count)).min(256) {
            covered[register / 64] |= 1u64 << (register % 64);
        }
    }
    for binding in bindings {
        if binding.source == ConstantSource::ProgramDefined {
            continue;
        }
        let index = usize::from(binding.register);
        if index >= seed_written.len() || seed_written[index] {
            continue;
        }
        let covered = if index < 256 {
            covered[index / 64] & (1u64 << (index % 64)) != 0
        } else {
            lanes.iter().any(|lane| {
                lane.stage == stage
                    && usize::from(lane.destination) <= index
                    && index < usize::from(lane.destination) + usize::from(lane.row_count)
            })
        };
        if !covered {
            return Err(ConstantPackRefusal::MissingConstantRegister {
                stage,
                register: binding.register,
                source: binding.source,
            });
        }
    }
    Ok(())
}

pub fn overlay_packed_code_on_banks(
    vertex: &mut [[u32; 4]],
    pixel: &mut [[u32; 4]],
    lanes: &[PackedCodeConstantLane],
) -> Result<u32, ConstantPackRefusal> {
    visit_constant_patches(lanes, vertex.len(), pixel.len(), |site, rows| {
        let bank = match site.stage {
            RuntimeShaderStage::Vertex => &mut *vertex,
            RuntimeShaderStage::Pixel => &mut *pixel,
        };
        let start = usize::from(site.destination);
        bank[start..start + rows.len()].copy_from_slice(rows);
    })
}

pub fn split_bind_layout(
    layout: &WgpuPassLayout,
) -> (Vec<WgpuBindLayoutEntry>, Vec<WgpuBindLayoutEntry>) {
    let mut constants = Vec::new();
    let mut textures = Vec::new();
    for entry in &layout.bind_entries {
        match entry.group {
            0 => constants.push(*entry),
            1 => textures.push(*entry),
            _ => {}
        }
    }
    (constants, textures)
}
