use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PackedSkinVertex {
    pub packed: [u32; 8],
    pub bones: [u32; 4],
    pub weights: [f32; 4],
}

#[derive(Debug)]
pub struct PackedSkinShape {
    id: u64,
    vertices: Vec<PackedSkinVertex>,
    required_bones: usize,
    valid: bool,
}

impl PackedSkinShape {
    pub fn new(vertices: Vec<PackedSkinVertex>) -> Arc<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .expect("skin shape identity exhausted");
        let required_bones = vertices
            .iter()
            .filter(|vertex| vertex.bones[0] != u32::MAX)
            .flat_map(|vertex| {
                std::iter::once(vertex.bones[0]).chain(
                    (1..4)
                        .filter(|&extra| vertex.weights[extra] > 0.0)
                        .map(|extra| vertex.bones[extra]),
                )
            })
            .max()
            .map_or(0, |bone| bone as usize + 1);
        let valid = vertices.iter().all(|vertex| {
            vertex.packed[..3]
                .iter()
                .all(|word| f32::from_bits(*word).is_finite())
                && vertex
                    .weights
                    .iter()
                    .all(|weight| weight.is_finite() && *weight >= 0.0 && *weight <= 1.0)
                && vertex.weights[1..].iter().sum::<f32>() <= 1.0001
        });
        Arc::new(Self {
            valid,
            id,
            vertices,
            required_bones,
        })
    }

    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn required_bones(&self) -> usize {
        self.required_bones
    }
    pub fn vertices(&self) -> &[PackedSkinVertex] {
        &self.vertices
    }
}

#[derive(Clone, Debug)]
pub struct SkinVertexRange {
    pub start: u32,
    pub count: u32,
    pub rigid: bool,
}

#[derive(Clone, Debug)]
pub struct PackedSkinJob {
    pub shape: Arc<PackedSkinShape>,
    pub bones: Arc<[[[f32; 4]; 4]]>,
    pub ranges: Arc<[SkinVertexRange]>,
    pub destination: u32,
    pub offset: [f32; 3],
}

#[derive(Clone, Debug, Default)]
pub struct PackedVertexLayout {
    pub vertex_count: usize,
}

impl PackedVertexLayout {
    pub fn covers_indexed_vertices(&self, indices: &[u32], jobs: &[PackedSkinJob]) -> bool {
        let mut ranges = Vec::new();
        skin_output_ranges(jobs, self.vertex_count, &mut ranges);
        indices.iter().all(|&index| {
            let index = index as usize;
            let slot = ranges.partition_point(|range| range.end <= index);
            index < self.vertex_count && ranges.get(slot).is_some_and(|range| range.start <= index)
        })
    }
}

pub fn skin_output_ranges(
    jobs: &[PackedSkinJob],
    vertices: usize,
    out: &mut Vec<std::ops::Range<usize>>,
) {
    out.clear();
    for job in jobs {
        for range in job.ranges.iter().filter(|range| range.count != 0) {
            let start = job.destination as usize + range.start as usize;
            let end = start.saturating_add(range.count as usize);
            if end <= vertices {
                out.push(start..end);
            }
        }
    }
    out.sort_unstable_by_key(|range| range.start);
    let mut live = 0;
    for i in 0..out.len() {
        if live != 0 && out[i].start <= out[live - 1].end {
            out[live - 1].end = out[live - 1].end.max(out[i].end);
        } else {
            out[live] = out[i].clone();
            live += 1;
        }
    }
    out.truncate(live);
}

#[derive(Clone, Copy, Debug)]
pub struct SkinBatchLimits {
    pub storage_bytes: u64,
    pub buffer_bytes: u64,
    pub storage_alignment: u64,
    pub uniform_alignment: u64,
    pub dispatch_groups: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkinBatchFull {
    OutputPage,
    Palette,
    Parameters,
}

#[derive(Debug)]
pub struct SkinBatch {
    pub opened_by: Option<SkinBatchFull>,
    pub jobs: Vec<usize>,
    pub output_offset: u64,
    pub output_bytes: u64,
    pub palette_bytes: u64,
    pub parameter_bytes: u64,
}

pub fn plan_skin_batches(
    jobs: &[PackedSkinJob],
    output_bytes: u64,
    limits: SkinBatchLimits,
) -> Result<Vec<SkinBatch>, &'static str> {
    let stride = 48_u64.next_multiple_of(limits.uniform_alignment.max(1));
    let alignment = limits.storage_alignment.max(32).next_multiple_of(32);
    let mut order: Vec<usize> = (0..jobs.len())
        .filter(|index| jobs[*index].ranges.iter().any(|range| range.count != 0))
        .collect();
    order.sort_unstable_by_key(|index| {
        jobs[*index]
            .ranges
            .iter()
            .filter(|range| range.count != 0)
            .map(|range| jobs[*index].destination + range.start)
            .min()
    });
    let mut batches: Vec<SkinBatch> = Vec::new();
    let mut occupied = Vec::new();
    for index in order {
        let job = &jobs[index];
        let vertices = job.shape.vertices().len() as u64;
        if vertices == 0 || !job.shape.valid || job.offset.iter().any(|n| !n.is_finite()) {
            return Err("invalid skin shape");
        }
        if job.bones.is_empty()
            || job.shape.required_bones() > job.bones.len()
            || job.bones.iter().flatten().flatten().any(|n| !n.is_finite())
        {
            return Err("invalid skin palette");
        }
        if job.ranges.iter().any(|range| {
            range
                .start
                .checked_add(range.count)
                .is_none_or(|end| end as u64 > vertices)
        }) {
            return Err("invalid skin range");
        }
        let mut start = u64::MAX;
        let mut end = 0_u64;
        for range in job.ranges.iter().filter(|range| range.count != 0) {
            let first = u64::from(job.destination) + u64::from(range.start);
            let last = first + u64::from(range.count);
            occupied.push((first, last));
            start = start.min(first * 32);
            end = end.max(last * 32);
        }
        if end > output_bytes {
            return Err("invalid skin range");
        }
        let palette = job.bones.len() as u64 * 64;
        let parameters = job.ranges.iter().filter(|range| range.count != 0).count() as u64 * stride;
        let offset = start / alignment * alignment;
        if vertices * 64 > limits.storage_bytes
            || end - offset > limits.storage_bytes
            || palette > limits.storage_bytes
            || parameters > limits.buffer_bytes.min(u32::MAX as u64)
            || job
                .ranges
                .iter()
                .any(|range| range.count.div_ceil(64) > limits.dispatch_groups)
        {
            return Err("unsupported skin product");
        }
        let full = batches.last().and_then(|batch| {
            if end - batch.output_offset > limits.storage_bytes {
                Some(SkinBatchFull::OutputPage)
            } else if batch.palette_bytes + palette > limits.storage_bytes {
                Some(SkinBatchFull::Palette)
            } else if batch.parameter_bytes + parameters > limits.buffer_bytes.min(u32::MAX as u64)
            {
                Some(SkinBatchFull::Parameters)
            } else {
                None
            }
        });
        let append = !batches.is_empty() && full.is_none();
        if append {
            let batch = batches.last_mut().expect("batch present");
            batch.jobs.push(index);
            batch.output_bytes = batch.output_bytes.max(end - batch.output_offset);
            batch.palette_bytes += palette;
            batch.parameter_bytes += parameters;
        } else {
            batches.push(SkinBatch {
                opened_by: full,
                jobs: vec![index],
                output_offset: offset,
                output_bytes: end - offset,
                palette_bytes: palette,
                parameter_bytes: parameters,
            });
        }
    }
    occupied.sort_unstable_by_key(|&(start, _)| start);
    if occupied.windows(2).any(|ranges| ranges[0].1 > ranges[1].0) {
        return Err("overlapping skin output");
    }
    Ok(batches)
}
