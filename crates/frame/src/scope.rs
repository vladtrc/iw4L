//! Value-level lifecycle arbitration. The install payload is owned by the
//! caller's runtime and can be transferred or retired without a scheduler.
use crate::MatchKey;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum MatchScope {
    #[default]
    Absent,
    Loading,
    Live,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum RoundPhase {
    #[default]
    Between,
    Playing,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Timeline {
    #[default]
    Live,
    Killcam,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LifecycleTransition<S: Copy + Send + Sync + 'static> {
    pub exited: Option<S>,
    pub entered: Option<S>,
    pub allow_same_state_transitions: bool,
}

#[derive(Debug)]
pub struct TransitionJournal<S: Copy + Send + Sync + 'static> {
    entries: std::collections::VecDeque<(u64, u64, LifecycleTransition<S>)>,
    sequence: u64,
    frame: u64,
}

impl<S: Copy + Send + Sync + 'static> Default for TransitionJournal<S> {
    fn default() -> Self {
        Self {
            entries: Default::default(),
            sequence: 0,
            frame: 0,
        }
    }
}

impl<S: Copy + Send + Sync + 'static> TransitionJournal<S> {
    pub fn publish(&mut self, transition: LifecycleTransition<S>) {
        self.sequence += 1;
        self.entries
            .push_back((self.sequence, self.frame, transition));
    }

    pub fn advance_frame(&mut self) {
        self.frame += 1;
        while self
            .entries
            .front()
            .is_some_and(|(_, frame, _)| self.frame - *frame > 1)
        {
            self.entries.pop_front();
        }
    }

    pub fn latest(&self) -> Option<LifecycleTransition<S>> {
        self.entries.back().map(|(_, _, change)| *change)
    }

    pub fn read<'a>(
        &'a self,
        cursor: &mut TransitionCursor,
    ) -> impl Iterator<Item = &'a LifecycleTransition<S>> {
        let previous = cursor.sequence;
        cursor.sequence = self.sequence;
        self.entries
            .iter()
            .filter(move |(sequence, _, _)| *sequence > previous)
            .map(|(_, _, change)| change)
    }
}

#[derive(Default)]
pub struct TransitionCursor {
    sequence: u64,
}

#[derive(Default)]
pub struct LifecycleEvents {
    pub scope: TransitionJournal<MatchScope>,
    pub round: TransitionJournal<RoundPhase>,
    pub timeline: TransitionJournal<Timeline>,
}

impl LifecycleEvents {
    pub fn advance_frame(&mut self) {
        self.scope.advance_frame();
        self.round.advance_frame();
        self.timeline.advance_frame();
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScopeBoundaries {
    pub live_scope: bool,
    pub loading_scope: bool,
    pub timeline: bool,
}

impl ScopeBoundaries {
    pub fn from_transitions(
        scope: Option<LifecycleTransition<MatchScope>>,
        timeline: Option<LifecycleTransition<Timeline>>,
    ) -> Self {
        Self {
            live_scope: scope.is_some_and(|change| {
                (change.entered != change.exited || change.allow_same_state_transitions)
                    && (change.entered == Some(MatchScope::Live)
                        || change.exited == Some(MatchScope::Live))
            }),
            loading_scope: scope.is_some_and(|change| {
                (change.entered != change.exited || change.allow_same_state_transitions)
                    && (change.entered == Some(MatchScope::Loading)
                        || change.exited == Some(MatchScope::Loading))
            }),
            timeline: timeline.is_some_and(|change| {
                change.entered != change.exited || change.allow_same_state_transitions
            }),
        }
    }

    pub fn merge(&mut self, other: Self) {
        self.live_scope |= other.live_scope;
        self.loading_scope |= other.loading_scope;
        self.timeline |= other.timeline;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeardownReason {
    Disconnect,
    Replaced,
    MatchEnded,
}

impl TeardownReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::Disconnect => "Disconnect",
            Self::Replaced => "Replaced",
            Self::MatchEnded => "MatchEnded",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Priority {
    Load,
    Install,
    Teardown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScopeDecision {
    pub target: Option<MatchScope>,
    pub round: Option<RoundPhase>,
}

pub struct ScopeRequests<T: Send + Sync + 'static> {
    pending: Option<(Priority, MatchScope)>,
    install: Option<(MatchKey, T)>,
    teardown: Option<TeardownReason>,
    round: Option<RoundPhase>,
    last_reason: Option<TeardownReason>,
}

impl<T: Send + Sync + 'static> Default for ScopeRequests<T> {
    fn default() -> Self {
        Self {
            pending: None,
            install: None,
            teardown: None,
            round: None,
            last_reason: None,
        }
    }
}

impl<T: Send + Sync + 'static> ScopeRequests<T> {
    fn request(&mut self, priority: Priority, target: MatchScope) {
        if let Some((current, previous)) = self.pending {
            if current > priority {
                return;
            }
            assert!(
                current != priority || previous == target,
                "conflicting scope requests"
            );
        }
        self.pending = Some((priority, target));
    }
    pub fn begin_load(&mut self) {
        self.request(Priority::Load, MatchScope::Loading);
    }
    pub fn install(&mut self, key: MatchKey, payload: T) {
        assert!(self.install.is_none(), "two prepared installs in one frame");
        self.install = Some((key, payload));
        self.request(Priority::Install, MatchScope::Live);
    }
    pub fn tear_down(&mut self, reason: TeardownReason) {
        self.teardown = Some(reason);
        self.last_reason = Some(reason);
        self.request(
            Priority::Teardown,
            if reason == TeardownReason::Replaced {
                MatchScope::Loading
            } else {
                MatchScope::Absent
            },
        );
    }
    pub fn return_to_menu(&mut self, reason: Option<TeardownReason>) {
        self.last_reason = reason;
        self.request(Priority::Teardown, MatchScope::Absent);
    }
    pub fn exit_reason(&self) -> Option<TeardownReason> {
        self.last_reason
    }
    pub fn take_teardown(&mut self) -> Option<TeardownReason> {
        self.teardown.take()
    }
    pub fn take_install(&mut self) -> Option<(MatchKey, T)> {
        self.install.take()
    }
    pub fn begin_round(&mut self) {
        self.round = Some(RoundPhase::Playing);
    }
    pub fn end_round(&mut self) {
        self.round = Some(RoundPhase::Between);
    }
    pub fn take_decision(&mut self) -> ScopeDecision {
        ScopeDecision {
            target: self.pending.take().map(|(_, target)| target),
            round: self.round.take(),
        }
    }
}

/// Authoritative phase values and requests. The adapter can mirror the
/// returned changes into a legacy scheduler, but it does not choose them.
#[derive(Clone, Copy, Debug, Default)]
pub struct LifecycleState {
    pub scope: MatchScope,
    pub round: Option<RoundPhase>,
    pub timeline: Option<Timeline>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LifecycleChanges {
    pub scope: Option<MatchScope>,
    pub round: Option<RoundPhase>,
    pub timeline: Option<Timeline>,
}

impl LifecycleChanges {
    pub fn request_scope(&mut self, scope: MatchScope) {
        self.scope = Some(scope);
    }
    pub fn request_round(&mut self, round: RoundPhase) {
        self.round = Some(round);
    }
    pub fn request_timeline(&mut self, timeline: Timeline) {
        self.timeline = Some(timeline);
    }
}

impl LifecycleState {
    pub fn apply_changes(&mut self, changes: LifecycleChanges) {
        if let Some(next) = changes.scope {
            if next != self.scope {
                self.scope = next;
                self.round = (next == MatchScope::Live).then_some(RoundPhase::Between);
                self.timeline = (next == MatchScope::Live).then_some(Timeline::Live);
            }
        }
        if self.scope == MatchScope::Live {
            if let Some(next) = changes.round {
                self.round = Some(next);
            }
            if let Some(next) = changes.timeline {
                self.timeline = Some(next);
            }
        }
    }
}

pub use LifecycleChanges as LifecycleRequests;

#[derive(Clone, Copy, Debug, Default)]
pub struct CommittedLifecycle {
    pub match_change: Option<LifecycleTransition<MatchScope>>,
    pub round_change: Option<LifecycleTransition<RoundPhase>>,
    pub timeline_change: Option<LifecycleTransition<Timeline>>,
    pub boundaries: ScopeBoundaries,
}

#[derive(Default, Debug)]
pub struct LifecycleRuntime {
    initialized: bool,
    state: LifecycleState,
}

fn transition<S: Copy + PartialEq + Eq + Send + Sync + 'static>(
    exited: Option<S>,
    entered: Option<S>,
    requested: bool,
) -> Option<LifecycleTransition<S>> {
    if exited == entered && !requested {
        return None;
    }
    if exited.is_none() && entered.is_none() {
        return None;
    }
    Some(LifecycleTransition {
        exited,
        entered,
        allow_same_state_transitions: requested,
    })
}

impl LifecycleRuntime {
    pub fn from_state(state: LifecycleState) -> Self {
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
        let requests = std::mem::take(lifecycle_requests);
        self.state.apply_changes(requests);
        let after = (self.state.scope, self.state.round, self.state.timeline);
        *lifecycle = self.state;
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
        let boundaries = ScopeBoundaries::from_transitions(match_change, timeline_change);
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
