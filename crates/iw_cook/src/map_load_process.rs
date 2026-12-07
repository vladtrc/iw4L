//! The load itself, as something that outlives the screen drawn over it.
//!
//! One request, one process. The overlay reads it; the overlay coming down or
//! never existing does not change what the load does, what it waits for or what
//! it reports. A new request takes a new process with its own [`LoadProgress`],
//! so a task still finishing the map before it writes into state nobody reads
//! rather than into the rows of the map that replaced it.

use std::time::Instant;

use asset_transport::progress::{LoadProgress, StageHandle, StageId};

pub struct MapLoadProcess {
    pub match_key: frame::MatchKey,
    pub zone: String,
    pub progress: LoadProgress,
    requested_at: Instant,
    /// Opened once local preparation is done and the session has still not let
    /// this client continue, so the table can name what is holding the load.
    admission: Option<StageHandle>,
    complete: bool,
}

impl MapLoadProcess {
    pub fn new(
        match_key: frame::MatchKey,
        zone: impl Into<String>,
        progress: LoadProgress,
    ) -> Self {
        let requested_at = progress.requested_at();
        Self {
            match_key,
            zone: zone.into(),
            progress,
            requested_at,
            admission: None,
            complete: false,
        }
    }

    pub fn requested_at(&self) -> Instant {
        self.requested_at
    }

    pub fn is_complete(&self) -> bool {
        self.complete
    }

    /// Local preparation is done and the session has not admitted this client
    /// yet. The wait is its own stage, not a gap between two other rows.
    pub fn await_admission(&mut self) {
        if self.complete || self.admission.is_some() {
            return;
        }
        self.admission = Some(self.progress.begin(StageId::Admission, None));
    }

    /// The client is in and the world is installed. The heap maintenance that
    /// follows belongs to the load, not to whichever surface was watching.
    pub fn finish(&mut self) {
        if self.complete {
            return;
        }
        self.complete = true;
        if let Some(stage) = self.admission.take() {
            stage.done();
        } else {
            self.progress.record_skipped(StageId::Admission);
        }
        let installed_ms = self.requested_at.elapsed().as_secs_f32() * 1000.0;
        let trim_started = Instant::now();
        diag::release_freed_heap();
        asset_transport::iwpack::release_load_products();
        let trim_ms = trim_started.elapsed().as_secs_f32() * 1000.0;
        let with_trim_ms = self.requested_at.elapsed().as_secs_f32() * 1000.0;
        let rss = asset_transport::process_resident_bytes()
            .map(|bytes| format!(" rss_mib={}", bytes >> 20))
            .unwrap_or(String::new());
        diag::info!(
            World,
            "load complete: {installed_ms:.0}ms overlay-to-world-installed (+trim {with_trim_ms:.0}ms) for `{}`{rss} trim={trim_ms:.1}ms",
            self.zone
        );
    }

    /// Retargeting terminates the previous unfinished process, including an
    /// admission wait after the background worker has already finished.
    pub fn cancel(&mut self) {
        if self.complete {
            return;
        }
        self.complete = true;
        self.progress.cancel();
        if let Some(stage) = self.admission.take() {
            stage.cancel();
        }
    }

    /// The session refused this client. The wait ends as a failure; whatever the
    /// load already recorded stays readable.
    pub fn fail(&mut self) {
        if self.complete {
            return;
        }
        self.complete = true;
        if let Some(stage) = self.admission.take() {
            stage.fail();
        }
    }
}
