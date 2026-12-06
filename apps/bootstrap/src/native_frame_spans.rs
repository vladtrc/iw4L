#[derive(Default)]
pub(crate) struct NativeFrameSpans {
    enabled: bool,
    allocations: Option<u64>,
}

impl NativeFrameSpans {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            allocations: None,
        }
    }

    pub fn begin_frame(&mut self) {
        if !self.enabled {
            return;
        }
        perf::frames::advance();
        if perf::recording() && diag::counting_enabled() {
            let total = diag::process_allocations().process_allocations;
            if let Some(previous) = self.allocations {
                perf::counter!(
                    "process_allocations",
                    "iw4l.frame",
                    total.saturating_sub(previous) as f64
                );
            }
            self.allocations = Some(total);
        }
        perf::span!("PreUpdate", "iw4l.frame", begin);
    }

    pub fn end_preupdate(&self) {
        if self.enabled {
            perf::span!("PreUpdate", "iw4l.frame", end);
        }
    }

    pub fn begin_postupdate(&self) {
        if self.enabled {
            perf::span!("PostUpdate", "iw4l.frame", begin);
        }
    }

    pub fn end_postupdate(&self) {
        if self.enabled {
            perf::span!("PostUpdate", "iw4l.frame", end);
        }
    }
}
