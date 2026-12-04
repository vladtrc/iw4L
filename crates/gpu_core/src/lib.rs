//! Native GPU resource ownership with no window or ECS dependency.
use std::num::NonZeroU64;
pub mod blit;
pub mod canvas;
pub mod colour;
pub mod commands;
pub mod device;
pub use wgpu;
pub mod pipeline;
pub mod present;
pub mod readback;
pub mod surface;
pub mod texture;
pub mod timing;
pub mod view_target;
pub mod worker;

pub const UPLOAD_GRANULE: usize = 64 * 1024;
const RANGE_GRANULE: usize = 4096;

pub fn padded_upload_len(len: usize) -> usize {
    len.next_multiple_of(UPLOAD_GRANULE)
}

pub fn write_buffer_padded(queue: &wgpu::Queue, buffer: &wgpu::Buffer, bytes: &[u8]) {
    let Some(size) = NonZeroU64::new(padded_upload_len(bytes.len()) as u64) else {
        return;
    };
    let mut view = queue
        .write_buffer_with(buffer, 0, size)
        .expect("padded upload fits its buffer");
    view.slice(..bytes.len()).copy_from_slice(bytes);
    view.slice(bytes.len()..).fill(0);
}

pub fn write_buffer_range(queue: &wgpu::Queue, buffer: &wgpu::Buffer, offset: u64, bytes: &[u8]) {
    let Some(size) = NonZeroU64::new(bytes.len() as u64) else {
        return;
    };
    debug_assert_eq!(offset % 4, 0, "buffer range offset is aligned");
    debug_assert_eq!(bytes.len() % 4, 0, "buffer range length is aligned");
    let mut view = queue
        .write_buffer_with(buffer, offset, size)
        .expect("range upload fits its buffer");
    view.copy_from_slice(bytes);
}

/// Capacity includes growth slack but never exceeds the device limit.
fn stream_capacity(required: u64, limit: u64) -> Option<u64> {
    let granule = RANGE_GRANULE as u64;
    let limit = limit / granule * granule;
    let minimum = required.checked_next_multiple_of(granule)?;
    if minimum > limit {
        return None;
    }
    let slack = required.saturating_add(required / 2);
    let padded = slack
        .checked_next_multiple_of(UPLOAD_GRANULE as u64)
        .map_or(limit, |value| value.min(limit));
    Some(padded.max(minimum))
}

/// A growable GPU stream owns its buffer and the device that allocated it.
/// Consumers retain an allocation generation rather than relying on ECS
/// change detection.
#[derive(Default)]
pub struct BufferStream {
    buffer: Option<wgpu::Buffer>,
    capacity: u64,
    len: usize,
    stride: usize,
    allocation: u64,
    device: Option<wgpu::Device>,
}

impl BufferStream {
    pub fn buffer(&self) -> Option<&wgpu::Buffer> {
        self.buffer.as_ref()
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn allocation(&self) -> u64 {
        self.allocation
    }
    fn fits(&self, bytes: u64) -> bool {
        self.buffer.is_some() && bytes <= self.capacity
    }
    pub fn holds(&self, elements: usize) -> bool {
        self.fits(u64::try_from(elements.saturating_mul(self.stride)).unwrap_or(u64::MAX))
    }
    pub fn reserve(
        &mut self,
        device: &wgpu::Device,
        label: &'static str,
        usage: wgpu::BufferUsages,
        elements: usize,
        stride: usize,
    ) -> bool {
        if self.device.as_ref() != Some(device) {
            self.buffer = None;
            self.capacity = 0;
            self.device = Some(device.clone());
        }
        self.stride = stride;
        let bytes = u64::try_from(elements.saturating_mul(stride)).unwrap_or(u64::MAX);
        if self.fits(bytes) {
            return true;
        }
        let Some(capacity) = stream_capacity(bytes, device.limits().max_buffer_size) else {
            self.buffer = None;
            self.capacity = 0;
            return false;
        };
        self.capacity = capacity;
        self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: self.capacity,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
        self.allocation = self
            .allocation
            .checked_add(1)
            .expect("GPU allocation generation exhausted");
        true
    }
    pub fn set_len(&mut self, elements: usize) {
        self.len = elements;
    }
    #[must_use]
    pub fn write_at(&self, queue: &wgpu::Queue, offset: u64, bytes: &[u8]) -> bool {
        let Some(buffer) = self.buffer.as_ref() else {
            return false;
        };
        debug_assert_eq!(offset % RANGE_GRANULE as u64, 0, "stream write is aligned");
        let padded = bytes.len().next_multiple_of(RANGE_GRANULE);
        let Some(size) = NonZeroU64::new(padded as u64) else {
            return true;
        };
        if offset.saturating_add(size.get()) > self.capacity {
            return false;
        }
        let mut view = queue
            .write_buffer_with(buffer, offset, size)
            .expect("stream write fits its capacity");
        view.slice(..bytes.len()).copy_from_slice(bytes);
        view.slice(bytes.len()..).fill(0);
        true
    }
}

pub fn aligned_stream_span(start: usize, end: usize, total: usize) -> Option<(usize, usize)> {
    if start >= end || start >= total {
        return None;
    }
    let start = start / RANGE_GRANULE * RANGE_GRANULE;
    let end = end
        .checked_next_multiple_of(RANGE_GRANULE)
        .map_or(total, |aligned| aligned.min(total));
    (start < end).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capacity_is_aligned_and_bounded() {
        assert_eq!(
            stream_capacity(1, 2 * UPLOAD_GRANULE as u64),
            Some(UPLOAD_GRANULE as u64)
        );
        assert_eq!(stream_capacity(4097, 9000), Some(8192));
        assert_eq!(stream_capacity(8193, 9000), None);
        assert_eq!(stream_capacity(u64::MAX, u64::MAX), None);
    }

    #[test]
    fn dirty_ranges_are_clamped() {
        assert_eq!(aligned_stream_span(4097, 4100, 5000), Some((4096, 5000)));
        assert_eq!(aligned_stream_span(5000, 5001, 5000), None);
        assert_eq!(padded_upload_len(65537), 131072);
    }
    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn native_stream_upload_round_trip() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = futures_lite::future::block_on(
            instance.request_adapter(&wgpu::RequestAdapterOptions::default()),
        )
        .expect("native GPU adapter");
        let (device, queue) = futures_lite::future::block_on(
            adapter.request_device(&wgpu::DeviceDescriptor::default()),
        )
        .expect("native device");
        let mut stream = BufferStream::default();
        let usage = wgpu::BufferUsages::COPY_SRC;
        assert!(stream.reserve(&device, "synthetic stream", usage, 512, 4));
        let allocated = stream.allocation();
        assert!(stream.reserve(&device, "synthetic stream", usage, 1024, 4));
        assert_eq!(stream.allocation(), allocated);
        assert!(stream.write_at(&queue, 0, &[1, 2, 3, 4, 5, 6, 7, 8]));
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("synthetic readback"),
            size: RANGE_GRANULE as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_buffer_to_buffer(
            stream.buffer().unwrap(),
            0,
            &staging,
            0,
            RANGE_GRANULE as u64,
        );
        queue.submit([encoder.finish()]);
        let slice = staging.slice(..);
        let (send, receive) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(15)),
            })
            .unwrap();
        receive
            .recv_timeout(std::time::Duration::from_secs(15))
            .unwrap()
            .unwrap();
        let bytes = slice.get_mapped_range().unwrap();
        assert_eq!(&bytes[..8], &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(bytes[8..].iter().all(|&byte| byte == 0));
    }
}
