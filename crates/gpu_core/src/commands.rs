//! Native frame command ownership. The producer supplies the explicit order
//! in which encoders and pre-finished buffers must reach the queue.
use wgpu::{CommandBuffer, CommandEncoder, Queue, SubmissionIndex};

enum Pending {
    Encoder(CommandEncoder),
    Buffer(CommandBuffer),
}

#[derive(Default)]
pub struct CommandBatch {
    pending: Vec<Pending>,
}

impl CommandBatch {
    pub fn push_encoder(&mut self, encoder: CommandEncoder) {
        self.pending.push(Pending::Encoder(encoder));
    }

    pub fn push_buffer(&mut self, buffer: CommandBuffer) {
        self.pending.push(Pending::Buffer(buffer));
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Finish in append order, retaining the vector's capacity for later
    /// frames. A pre-finished buffer is interleaved without re-encoding.
    pub fn drain(&mut self) -> impl Iterator<Item = CommandBuffer> + '_ {
        self.pending.drain(..).map(|pending| match pending {
            Pending::Encoder(encoder) => encoder.finish(),
            Pending::Buffer(buffer) => buffer,
        })
    }

    pub fn submit(&mut self, queue: &Queue) -> Option<SubmissionIndex> {
        if self.is_empty() {
            return None;
        }
        Some(queue.submit(self.drain()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::*;

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn mixed_native_commands_execute_in_append_order() {
        let instance = Instance::new(InstanceDescriptor::new_without_display_handle());
        let adapter =
            futures_lite::future::block_on(instance.request_adapter(&Default::default())).unwrap();
        let (device, queue) =
            futures_lite::future::block_on(adapter.request_device(&Default::default())).unwrap();
        let source = device.create_buffer(&BufferDescriptor {
            label: Some("batch source"),
            size: 4,
            usage: BufferUsages::COPY_SRC | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let staging = device.create_buffer(&BufferDescriptor {
            label: Some("batch staging"),
            size: 4,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        queue.write_buffer(&source, 0, &[1, 2, 3, 4]);
        let mut first = device.create_command_encoder(&Default::default());
        first.clear_buffer(&source, 0, None);
        let mut second = device.create_command_encoder(&Default::default());
        second.copy_buffer_to_buffer(&source, 0, &staging, 0, 4);
        let mut batch = CommandBatch::default();
        batch.push_encoder(first);
        batch.push_buffer(second.finish());
        assert!(batch.submit(&queue).is_some());
        assert!(batch.is_empty());
        assert!(batch.submit(&queue).is_none());
        let slice = staging.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(MapMode::Read, move |result| sender.send(result).unwrap());
        device
            .poll(PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(15)),
            })
            .unwrap();
        receiver
            .recv_timeout(std::time::Duration::from_secs(15))
            .unwrap()
            .unwrap();
        assert_eq!(&*slice.get_mapped_range().unwrap(), &[0, 0, 0, 0]);
    }
}
