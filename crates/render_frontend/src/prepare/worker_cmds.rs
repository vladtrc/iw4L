pub const WORKER_CMD_COUNT: usize = 21;
pub const WORKER_CMD_CELL_DYN_BRUSH: u8 = 0;
pub const WORKER_CMD_CELL_DYN_MODEL: u8 = 1;
pub const WORKER_CMD_CELL_SCENE_ENT: u8 = 2;
pub const WORKER_CMD_DPVS_ENT: u8 = 3;
pub const WORKER_CMD_SMODELCACHE: u8 = 0x11;

pub const CELL_VISIT_FIRST: u32 = 0;
pub const CELL_VISIT_FRUSTUM: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkerCmdBusyInput {
    pub is_render_thread: bool,
    pub end_fence_pending: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkinCachedStaticModelCmd {
    pub cache_index: u16,
    pub first_patch_vert: u16,
}

impl SkinCachedStaticModelCmd {
    #[must_use]
    pub fn to_bytes(self) -> [u8; 4] {
        let mut out = [0u8; 4];
        out[..2].copy_from_slice(&self.cache_index.to_le_bytes());
        out[2..].copy_from_slice(&self.first_patch_vert.to_le_bytes());
        out
    }

    #[must_use]
    pub fn from_bytes(data: &[u8]) -> Option<Self> {
        let bytes: [u8; 4] = data.try_into().ok()?;
        Some(Self {
            cache_index: u16::from_le_bytes([bytes[0], bytes[1]]),
            first_patch_vert: u16::from_le_bytes([bytes[2], bytes[3]]),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellFrustumWorkerCmd {
    pub visit: u32,
    pub cell: u32,
    pub plane_count: u8,
    pub plane_begin: u8,
    pub view: u16,
}

impl CellFrustumWorkerCmd {
    #[must_use]
    pub fn to_bytes(self) -> [u8; 12] {
        let mut out = [0u8; 12];
        out[0..4].copy_from_slice(&self.visit.to_le_bytes());
        out[4..8].copy_from_slice(&self.cell.to_le_bytes());
        out[8] = self.plane_count;
        out[9] = self.plane_begin;
        out[10..12].copy_from_slice(&self.view.to_le_bytes());
        out
    }

    #[must_use]
    pub fn from_bytes(data: &[u8]) -> Option<Self> {
        let bytes: [u8; 12] = data.try_into().ok()?;
        Some(Self {
            visit: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            cell: u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            plane_count: bytes[8],
            plane_begin: bytes[9],
            view: u16::from_le_bytes([bytes[10], bytes[11]]),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DpvsEntWorkerCmd {
    pub scene_dobj: u32,
    pub plane_count: u16,
    pub cell: u16,
}

impl DpvsEntWorkerCmd {
    #[must_use]
    pub fn to_bytes(self) -> [u8; 16] {
        let mut out = [0u8; 16];
        out[0..4].copy_from_slice(&self.scene_dobj.to_le_bytes());
        out[8..10].copy_from_slice(&self.plane_count.to_le_bytes());
        out[10..12].copy_from_slice(&self.cell.to_le_bytes());
        out
    }

    #[must_use]
    pub fn from_bytes(data: &[u8]) -> Option<Self> {
        let bytes: [u8; 16] = data.try_into().ok()?;
        Some(Self {
            scene_dobj: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            plane_count: u16::from_le_bytes([bytes[8], bytes[9]]),
            cell: u16::from_le_bytes([bytes[10], bytes[11]]),
        })
    }
}

pub fn enqueue_cell_frustum_cmds(
    queues: &mut WorkerCmdQueues,
    cmd: CellFrustumWorkerCmd,
) -> Result<[AddWorkerCmd; 3], WorkerCmdError> {
    let data = cmd.to_bytes();
    Ok([
        queues.add(WORKER_CMD_CELL_DYN_BRUSH, &data)?,
        queues.add(WORKER_CMD_CELL_DYN_MODEL, &data)?,
        queues.add(WORKER_CMD_CELL_SCENE_ENT, &data)?,
    ])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddWorkerCmd {
    Queued,
    OverflowInline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerCmdError {
    Type,
    DataSize,
}

pub struct WorkerCmdQueues {
    cmds: [Vec<Vec<u8>>; WORKER_CMD_COUNT],
}

impl Default for WorkerCmdQueues {
    fn default() -> Self {
        Self {
            cmds: std::array::from_fn(|_| Vec::new()),
        }
    }
}

impl WorkerCmdQueues {
    pub fn reset_type(&mut self, typ: u8) -> Result<(), WorkerCmdError> {
        self.cmds
            .get_mut(usize::from(typ))
            .ok_or(WorkerCmdError::Type)?
            .clear();
        Ok(())
    }

    pub fn add(&mut self, typ: u8, data: &[u8]) -> Result<AddWorkerCmd, WorkerCmdError> {
        self.cmds
            .get_mut(usize::from(typ))
            .ok_or(WorkerCmdError::Type)?
            .push(data.to_vec());
        Ok(AddWorkerCmd::Queued)
    }

    pub fn wait_of_type<F>(
        &mut self,
        typ: u8,
        _input: WorkerCmdBusyInput,
        mut run: F,
    ) -> Result<(), WorkerCmdError>
    where
        F: FnMut(&[u8]),
    {
        let queue = self
            .cmds
            .get_mut(usize::from(typ))
            .ok_or(WorkerCmdError::Type)?;
        for item in queue.drain(..) {
            run(&item);
        }
        Ok(())
    }
}
