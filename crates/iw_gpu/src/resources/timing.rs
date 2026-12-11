//! Frame-local native CPU and GPU timestamp spans. Results are delivered only
//! after the corresponding command batch has been submitted.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    thread::ThreadId,
    time::Instant,
};
use wgpu::*;

const QUERY_CAPACITY: u32 = 1024;

#[derive(Clone, Debug)]
pub struct SpanTiming {
    pub label: String,
    pub nested: bool,
    pub cpu_ms: f64,
    pub gpu_ms: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct TimingBatch {
    pub frame: u64,
    pub spans: Vec<SpanTiming>,
}

struct OpenSpan {
    label: String,
    nested: bool,
    started: Instant,
    cpu_ms: Option<f64>,
    queries: Option<[u32; 2]>,
}

#[derive(Default)]
struct Recording {
    frame: u64,
    spans: Vec<OpenSpan>,
    threads: HashMap<ThreadId, Vec<usize>>,
    next_query: u32,
}

struct GpuQueries {
    set: QuerySet,
    resolve: Buffer,
    period: f64,
    readback_pool: Arc<Mutex<Vec<Buffer>>>,
}

pub struct TimingRecorder {
    device: Device,
    queries: Option<GpuQueries>,
    recording: Mutex<Recording>,
}

impl TimingRecorder {
    pub fn new(device: &Device, queue: &Queue) -> Self {
        let required = Features::TIMESTAMP_QUERY | Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        let queries = device.features().contains(required).then(|| GpuQueries {
            set: device.create_query_set(&QuerySetDescriptor {
                label: Some("native frame timestamps"),
                ty: QueryType::Timestamp,
                count: QUERY_CAPACITY,
            }),
            resolve: device.create_buffer(&BufferDescriptor {
                label: Some("native timestamp resolve"),
                size: u64::from(QUERY_CAPACITY) * QUERY_SIZE as u64,
                usage: BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            period: f64::from(queue.get_timestamp_period()),
            readback_pool: Arc::new(Mutex::new(Vec::new())),
        });
        Self {
            device: device.clone(),
            queries,
            recording: Mutex::new(Recording::default()),
        }
    }

    pub fn belongs_to(&self, device: &Device) -> bool {
        self.device == *device
    }

    pub fn begin_frame(&self, frame: u64) {
        let mut current = self.recording.lock().expect("native timing recorder");
        current.frame = frame;
        current.spans.clear();
        current.threads.clear();
        current.next_query = 0;
    }

    fn begin(&self, encoder: &mut CommandEncoder, label: String) -> TimingSpan<'_> {
        let thread = std::thread::current().id();
        let mut current = self.recording.lock().expect("native timing recorder");
        let index = current.spans.len();
        let stack = current.threads.entry(thread).or_default();
        let nested = !stack.is_empty();
        stack.push(index);
        let queries = if self.queries.is_some() && current.next_query + 2 <= QUERY_CAPACITY {
            let first = current.next_query;
            current.next_query += 2;
            Some([first, first + 1])
        } else {
            None
        };
        current.spans.push(OpenSpan {
            label,
            nested,
            started: Instant::now(),
            cpu_ms: None,
            queries,
        });
        drop(current);
        if let (Some(gpu), Some([start, _])) = (&self.queries, queries) {
            encoder.write_timestamp(&gpu.set, start);
        }
        TimingSpan {
            recorder: Some(self),
            index,
            thread,
            queries,
        }
    }

    /// Append timestamp resolution after all producers. The returned value
    /// owns the staging allocation until the submission completes.
    pub fn finish(&self, encoder: &mut CommandEncoder) -> TimingReadback {
        let mut current = self.recording.lock().expect("native timing recorder");
        let frame = current.frame;
        let count = current.next_query;
        let spans = std::mem::take(&mut current.spans);
        current.threads.clear();
        current.next_query = 0;
        drop(current);
        let all_closed = spans.iter().all(|span| span.cpu_ms.is_some());
        let gpu = self
            .queries
            .as_ref()
            .filter(|_| all_closed && count > 0)
            .map(|gpu| {
                let bytes = u64::from(count) * QUERY_SIZE as u64;
                let capacity = u64::from(QUERY_CAPACITY) * QUERY_SIZE as u64;
                let staging = gpu
                    .readback_pool
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .pop()
                    .unwrap_or_else(|| {
                        self.device.create_buffer(&BufferDescriptor {
                            label: Some("native timestamp readback"),
                            size: capacity,
                            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
                            mapped_at_creation: false,
                        })
                    });
                encoder.resolve_query_set(&gpu.set, 0..count, &gpu.resolve, 0);
                encoder.copy_buffer_to_buffer(&gpu.resolve, 0, &staging, 0, bytes);
                (staging, bytes, gpu.period, Arc::clone(&gpu.readback_pool))
            });
        TimingReadback { frame, spans, gpu }
    }
}

pub struct TimingSpan<'a> {
    recorder: Option<&'a TimingRecorder>,
    index: usize,
    thread: ThreadId,
    queries: Option<[u32; 2]>,
}

impl TimingSpan<'_> {
    pub fn end(self, encoder: &mut CommandEncoder) {
        let Some(recorder) = self.recorder else {
            return;
        };
        if let (Some(gpu), Some([_, end])) = (&recorder.queries, self.queries) {
            encoder.write_timestamp(&gpu.set, end);
        }
        let mut current = recorder.recording.lock().expect("native timing recorder");
        let span = &mut current.spans[self.index];
        span.cpu_ms = Some(span.started.elapsed().as_secs_f64() * 1000.0);
        let stack = current
            .threads
            .get_mut(&self.thread)
            .expect("native timing stack");
        let popped = stack.pop();
        debug_assert_eq!(popped, Some(self.index));
    }
}

pub trait RecordDiagnostics {
    fn time_span(&self, encoder: &mut CommandEncoder, label: impl Into<String>) -> TimingSpan<'_>;
}

impl RecordDiagnostics for Option<&TimingRecorder> {
    fn time_span(&self, encoder: &mut CommandEncoder, label: impl Into<String>) -> TimingSpan<'_> {
        match self {
            Some(recorder) => recorder.begin(encoder, label.into()),
            None => TimingSpan {
                recorder: None,
                index: 0,
                thread: std::thread::current().id(),
                queries: None,
            },
        }
    }
}

pub struct TimingReadback {
    frame: u64,
    spans: Vec<OpenSpan>,
    gpu: Option<(Buffer, u64, f64, Arc<Mutex<Vec<Buffer>>>)>,
}

fn batch(frame: u64, spans: Vec<OpenSpan>, timestamps: Option<(&[u64], f64)>) -> TimingBatch {
    TimingBatch {
        frame,
        spans: spans
            .into_iter()
            .filter_map(|span| {
                let cpu_ms = span.cpu_ms?;
                let gpu_ms = span.queries.and_then(|[start, end]| {
                    let (values, period) = timestamps?;
                    let begin = *values.get(start as usize)?;
                    let end = *values.get(end as usize)?;
                    Some(end.saturating_sub(begin) as f64 * period / 1_000_000.0)
                });
                Some(SpanTiming {
                    label: span.label,
                    nested: span.nested,
                    cpu_ms,
                    gpu_ms,
                })
            })
            .collect(),
    }
}

impl TimingReadback {
    pub fn resolve(self, done: impl FnOnce(TimingBatch) + Send + 'static) {
        let Self { frame, spans, gpu } = self;
        let Some((buffer, bytes, period, pool)) = gpu else {
            done(batch(frame, spans, None));
            return;
        };
        let mapped = buffer.clone();
        buffer
            .slice(..bytes)
            .map_async(MapMode::Read, move |result| {
                if result.is_ok() {
                    let mapped_bytes = mapped
                        .slice(..bytes)
                        .get_mapped_range()
                        .expect("timestamp map");
                    let data: Vec<u64> = mapped_bytes
                        .chunks_exact(8)
                        .map(|value| u64::from_ne_bytes(value.try_into().unwrap()))
                        .collect();
                    drop(mapped_bytes);
                    mapped.unmap();
                    if let Ok(mut guard) = pool.lock()
                        && guard.len() < 8
                    {
                        guard.push(mapped);
                    }
                    done(batch(frame, spans, Some((&data, period))));
                } else {
                    done(batch(frame, spans, None));
                }
            });
    }
}
