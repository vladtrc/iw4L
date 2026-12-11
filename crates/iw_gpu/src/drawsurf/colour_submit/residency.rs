pub(super) use crate::resources::{BufferStream as GpuStream, aligned_stream_span};

#[derive(Default)]
pub(super) struct GpuMesh {
    pub(super) vertex: GpuStream,
    pub(super) index: GpuStream,

    pub(super) uploaded_vertices: u64,

    pub(super) uploaded_topology: u64,
}

impl GpuMesh {
    pub(super) fn drawable(&self) -> bool {
        self.vertex.buffer().is_some()
            && self.index.buffer().is_some()
            && !self.vertex.is_empty()
            && !self.index.is_empty()
    }
}
