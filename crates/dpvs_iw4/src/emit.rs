
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SurfRange {
    pub start: u16,
    pub count: u16,
}

impl SurfRange {
    pub fn end(self) -> u32 {
        u32::from(self.start) + u32::from(self.count)
    }
}
