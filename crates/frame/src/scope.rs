pub use runtime_contracts::{
    LifecycleState as LifecycleStateValue, LifecycleTransition as LifecycleTransitionValue,
    MatchScope, RoundPhase, Timeline,
};

pub type LifecycleState = crate::FrameValue<LifecycleStateValue>;
pub type LifecycleRequests = crate::FrameValue<runtime_contracts::LifecycleChanges>;
pub type LifecycleTransition<S> = LifecycleTransitionValue<S>;
pub type LifecycleEvents = crate::FrameValue<runtime_contracts::scope::LifecycleEvents>;
pub use runtime_contracts::scope::TransitionCursor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeEnterPhase {
    Derive,
    Announce,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeKey {
    Match(MatchScope),
    Round(RoundPhase),
    Timeline(Timeline),
}

pub trait ScopeValue: Copy + Send + Sync + std::fmt::Debug + PartialEq + Eq + 'static {
    fn current(state: &LifecycleState) -> Option<Self>;
    fn key(self) -> ScopeKey;
}
impl ScopeValue for MatchScope {
    fn current(state: &LifecycleState) -> Option<Self> {
        Some(state.scope)
    }
    fn key(self) -> ScopeKey {
        ScopeKey::Match(self)
    }
}
impl ScopeValue for RoundPhase {
    fn current(state: &LifecycleState) -> Option<Self> {
        state.round
    }
    fn key(self) -> ScopeKey {
        ScopeKey::Round(self)
    }
}
impl ScopeValue for Timeline {
    fn current(state: &LifecycleState) -> Option<Self> {
        state.timeline
    }
    fn key(self) -> ScopeKey {
        ScopeKey::Timeline(self)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CommittedLifecycle {
    pub match_change: Option<LifecycleTransition<MatchScope>>,
    pub round_change: Option<LifecycleTransition<RoundPhase>>,
    pub timeline_change: Option<LifecycleTransition<Timeline>>,
    pub boundaries: runtime_contracts::scope::ScopeBoundaries,
}

#[derive(Default, Debug)]
pub struct LifecycleRuntime {
    initialized: bool,
    state: LifecycleStateValue,
}

fn transition<S: ScopeValue>(
    exited: Option<S>,
    entered: Option<S>,
    requested: bool,
) -> Option<LifecycleTransitionValue<S>> {
    if exited == entered && !requested {
        return None;
    }
    if exited.is_none() && entered.is_none() {
        return None;
    }
    Some(LifecycleTransitionValue {
        exited,
        entered,
        allow_same_state_transitions: requested,
    })
}

impl LifecycleRuntime {
    pub fn from_state(state: LifecycleStateValue) -> Self {
        Self {
            initialized: false,
            state,
        }
    }

    pub fn commit(
        &mut self,
        lifecycle: &mut LifecycleState,
        lifecycle_requests: &mut LifecycleRequests,
        lifecycle_events: &mut LifecycleEvents,
    ) -> CommittedLifecycle {
        let initial = !self.initialized;
        self.initialized = true;
        let before = (self.state.scope, self.state.round, self.state.timeline);
        let requests = std::mem::take(&mut lifecycle_requests.value);
        self.state.apply_changes(requests);
        let after = (self.state.scope, self.state.round, self.state.timeline);
        lifecycle.value = self.state;
        let match_change = transition(
            (!initial).then_some(before.0),
            Some(after.0),
            requests.scope.is_some(),
        );
        let round_change = transition(
            before.1,
            after.1,
            requests.round.is_some() && after.1.is_some(),
        );
        let timeline_change = transition(
            before.2,
            after.2,
            requests.timeline.is_some() && after.2.is_some(),
        );
        if let Some(change) = match_change {
            lifecycle_events.scope.publish(change);
        }
        if let Some(change) = round_change {
            lifecycle_events.round.publish(change);
        }
        if let Some(change) = timeline_change {
            lifecycle_events.timeline.publish(change);
        }
        let boundaries =
            runtime_contracts::scope::ScopeBoundaries::from_transitions(match_change, timeline_change);
        CommittedLifecycle {
            match_change,
            round_change,
            timeline_change,
            boundaries,
        }
    }
}

#[derive(Default, Debug, Clone)]
pub struct ScopeCensus {
    pub retirement_serial: u64,
    pub retired_resources: usize,
}

#[cfg(test)]
mod native_lifecycle_tests {
    use super::*;

    #[test]
    fn native_lifecycle_drives_transitions() {
        let mut state = LifecycleState::default();
        let mut requests = LifecycleRequests::default();
        let mut events = LifecycleEvents::default();
        let mut runtime = LifecycleRuntime::default();

        requests.request_scope(MatchScope::Live);
        let c = runtime.commit(&mut state, &mut requests, &mut events);
        assert_eq!(state.scope, MatchScope::Live);
        assert_eq!(c.match_change.and_then(|t| t.entered), Some(MatchScope::Live));

        requests.request_round(RoundPhase::Playing);
        let c = runtime.commit(&mut state, &mut requests, &mut events);
        assert_eq!(state.round, Some(RoundPhase::Playing));
        assert_eq!(c.round_change.and_then(|t| t.entered), Some(RoundPhase::Playing));

        requests.request_timeline(Timeline::Live);
        let _ = runtime.commit(&mut state, &mut requests, &mut events);
        let mut cursor = TransitionCursor::default();
        assert!(
            events
                .timeline
                .read(&mut cursor)
                .any(|change| change.exited == Some(Timeline::Live)
                    && change.entered == Some(Timeline::Live)
                    && change.allow_same_state_transitions)
        );

        requests.request_scope(MatchScope::Absent);
        let c = runtime.commit(&mut state, &mut requests, &mut events);
        assert_eq!(state.scope, MatchScope::Absent);
        assert_eq!(state.round, None);
        assert_eq!(c.match_change.and_then(|t| t.exited), Some(MatchScope::Live));
    }
}
