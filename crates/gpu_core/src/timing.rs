//! Frame-local native CPU and GPU timestamp spans. Results are delivered only
//! after the corresponding command batch has been submitted.
use std::{collections::HashMap, sync::Mutex, thread::ThreadId, time::Instant};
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
                let staging = self.device.create_buffer(&BufferDescriptor {
                    label: Some("native timestamp readback"),
                    size: bytes,
                    usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                });
                encoder.resolve_query_set(&gpu.set, 0..count, &gpu.resolve, 0);
                encoder.copy_buffer_to_buffer(&gpu.resolve, 0, &staging, 0, bytes);
                (staging, gpu.period)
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
    gpu: Option<(Buffer, f64)>,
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
        let Some((buffer, period)) = gpu else {
            done(batch(frame, spans, None));
            return;
        };
        let mapped = buffer.clone();
        buffer.slice(..).map_async(MapMode::Read, move |result| {
            if result.is_ok() {
                let bytes = mapped.slice(..).get_mapped_range().expect("timestamp map");
                let data: Vec<u64> = bytes
                    .chunks_exact(8)
                    .map(|value| u64::from_ne_bytes(value.try_into().unwrap()))
                    .collect();
                drop(bytes);
                mapped.unmap();
                done(batch(frame, spans, Some((&data, period))));
            } else {
                done(batch(frame, spans, None));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn native_timestamp_batch_preserves_nested_spans() {
        let instance = Instance::new(InstanceDescriptor::new_without_display_handle());
        let adapter =
            futures_lite::future::block_on(instance.request_adapter(&Default::default())).unwrap();
        let required = Features::TIMESTAMP_QUERY | Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        let features = adapter.features() & required;
        let (device, queue) =
            futures_lite::future::block_on(adapter.request_device(&DeviceDescriptor {
                required_features: features,
                ..Default::default()
            }))
            .unwrap();
        let recorder = TimingRecorder::new(&device, &queue);
        recorder.begin_frame(7);
        let diagnostics = Some(&recorder);
        let mut encoder = device.create_command_encoder(&Default::default());
        let outer = diagnostics.time_span(&mut encoder, "outer");
        let inner = diagnostics.time_span(&mut encoder, "inner");
        inner.end(&mut encoder);
        outer.end(&mut encoder);
        let readback = recorder.finish(&mut encoder);
        queue.submit([encoder.finish()]);
        let (send, receive) = std::sync::mpsc::channel();
        readback.resolve(move |batch| send.send(batch).unwrap());
        device
            .poll(PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(15)),
            })
            .unwrap();
        let batch = receive
            .recv_timeout(std::time::Duration::from_secs(15))
            .unwrap();
        assert_eq!(batch.frame, 7);
        assert_eq!(batch.spans.len(), 2);
        assert!(!batch.spans[0].nested);
        assert!(batch.spans[1].nested);
        assert!(
            batch
                .spans
                .iter()
                .all(|span| span.gpu_ms.is_some() == features.contains(required))
        );
    }
}
