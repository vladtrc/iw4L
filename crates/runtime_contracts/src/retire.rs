#[derive(Default)]
pub struct RetireRequests {
    handed: Vec<Box<dyn std::any::Any + Send + Sync>>,
    teardown_requested: bool,
    in_flight: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl RetireRequests {
    pub fn hand_over<T: Send + Sync + 'static>(&mut self, value: T) {
        self.handed.push(Box::new(value));
    }

    pub fn mark_teardown(&mut self) {
        self.teardown_requested = true;
    }

    pub fn busy(&self) -> bool {
        self.teardown_requested
            || !self.handed.is_empty()
            || self.in_flight.load(std::sync::atomic::Ordering::Acquire) != 0
    }
}

#[derive(Default)]
pub struct Retiring {
    handed: Vec<Box<dyn std::any::Any + Send + Sync>>,
    teardown_requested: bool,
    jobs: u64,
    values: u64,
    in_flight: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    teardown_in_flight: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Retiring {
    pub fn accept(&mut self, requests: &mut RetireRequests) {
        self.values = self.values.saturating_add(requests.handed.len() as u64);
        self.handed.append(&mut requests.handed);
        self.teardown_requested |= std::mem::take(&mut requests.teardown_requested);
        requests.in_flight = self.in_flight.clone();
    }

    pub fn hand_over<T: Send + Sync + 'static>(&mut self, value: T) {
        self.handed.push(Box::new(value));
        self.values = self.values.saturating_add(1);
    }

    pub fn mark_teardown(&mut self) {
        self.teardown_requested = true;
    }

    pub fn take_batch(&mut self) -> (Vec<Box<dyn std::any::Any + Send + Sync>>, bool) {
        let batch = std::mem::take(&mut self.handed);
        let teardown = std::mem::take(&mut self.teardown_requested);
        if !batch.is_empty() {
            self.jobs = self.jobs.saturating_add(1);
        }
        (batch, teardown)
    }

    pub fn ship(&self, teardown: bool) -> RetiringInFlight {
        self.in_flight
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        if teardown {
            self.teardown_in_flight
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        }
        RetiringInFlight {
            all: self.in_flight.clone(),
            teardown: teardown.then(|| self.teardown_in_flight.clone()),
        }
    }

    pub fn in_flight(&self) -> usize {
        self.in_flight.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn busy(&self) -> bool {
        self.teardown_requested || !self.handed.is_empty() || self.in_flight() != 0
    }

    pub fn counts(&self) -> (u64, u64, usize) {
        (self.jobs, self.values, self.handed.len())
    }
}

pub struct RetiringInFlight {
    all: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    teardown: Option<std::sync::Arc<std::sync::atomic::AtomicUsize>>,
}

impl RetiringInFlight {
    pub fn settle(mut self) -> Option<usize> {
        self.teardown
            .take()
            .map(|counter| counter.fetch_sub(1, std::sync::atomic::Ordering::AcqRel) - 1)
    }
}

impl Drop for RetiringInFlight {
    fn drop(&mut self) {
        self.all.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
        if let Some(counter) = self.teardown.take() {
            counter.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retirement_ownership_tracks_in_flight_batches() {
        let mut retiring = Retiring::default();
        retiring.hand_over(String::from("owned"));
        retiring.mark_teardown();
        assert!(retiring.busy());
        let (values, teardown) = retiring.take_batch();
        assert!(teardown);
        assert_eq!(values.len(), 1);
        let in_flight = retiring.ship(teardown);
        assert_eq!(retiring.in_flight(), 1);
        drop(values);
        assert_eq!(in_flight.settle(), Some(0));
        assert!(!retiring.busy());
        assert_eq!(retiring.counts(), (1, 1, 0));
    }
}
