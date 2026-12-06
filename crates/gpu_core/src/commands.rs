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
