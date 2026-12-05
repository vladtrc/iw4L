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
    pub fn keeps_session(self) -> bool {
        matches!(self, Self::Replaced | Self::MatchEnded)
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn install_owns_payload_and_supersedes_load() {
        let mut scope = ScopeRequests::default();
        let key = MatchKey::new([1; 16], 7);
        scope.begin_load();
        scope.install(key, String::from("prepared"));
        scope.begin_load();
        scope.begin_round();
        assert_eq!(
            scope.take_decision(),
            ScopeDecision {
                target: Some(MatchScope::Live),
                round: Some(RoundPhase::Playing)
            }
        );
        assert_eq!(scope.take_install(), Some((key, "prepared".into())));
        assert_eq!(scope.take_decision(), ScopeDecision::default());
    }

    #[test]
    fn teardown_preempts_install_without_losing_retirement_payload() {
        let mut scope = ScopeRequests::default();
        scope.install(MatchKey::NONE, vec![1, 2, 3]);
        scope.tear_down(TeardownReason::Replaced);
        assert_eq!(scope.take_decision().target, Some(MatchScope::Loading));
        assert_eq!(scope.take_teardown(), Some(TeardownReason::Replaced));
        assert_eq!(scope.take_install(), Some((MatchKey::NONE, vec![1, 2, 3])));
        assert_eq!(scope.exit_reason(), Some(TeardownReason::Replaced));
    }
}

/// Authoritative phase values and requests. The adapter can mirror the
/// returned changes into a legacy scheduler, but it does not choose them.
#[derive(Clone, Copy, Debug, Default)]
pub struct LifecycleState {
    pub scope: MatchScope,
    pub round: Option<RoundPhase>,
    pub timeline: Option<Timeline>,
    pending_scope: Option<MatchScope>,
    pending_round: Option<RoundPhase>,
    pending_timeline: Option<Timeline>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LifecycleChanges {
    pub scope: Option<MatchScope>,
    pub round: Option<RoundPhase>,
    pub timeline: Option<Timeline>,
}

impl LifecycleState {
    pub fn request_scope(&mut self, scope: MatchScope) {
        self.pending_scope = Some(scope);
    }
    pub fn request_round(&mut self, round: RoundPhase) {
        self.pending_round = Some(round);
    }
    pub fn request_timeline(&mut self, timeline: Timeline) {
        self.pending_timeline = Some(timeline);
    }
    pub fn pending_scope(&self) -> Option<MatchScope> {
        self.pending_scope
    }
    pub fn take_requests(&mut self) -> LifecycleChanges {
        LifecycleChanges {
            scope: self.pending_scope.take(),
            round: self.pending_round.take(),
            timeline: self.pending_timeline.take(),
        }
    }
    pub fn commit(&mut self) -> LifecycleChanges {
        let changes = self.take_requests();
        self.apply_changes(changes);
        changes
    }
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

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    #[test]
    fn live_children_are_owned_by_match_lifetime() {
        let mut state = LifecycleState::default();
        state.request_scope(MatchScope::Live);
        assert_eq!(state.commit().scope, Some(MatchScope::Live));
        assert_eq!(state.round, Some(RoundPhase::Between));
        assert_eq!(state.timeline, Some(Timeline::Live));
        state.request_round(RoundPhase::Playing);
        state.request_timeline(Timeline::Killcam);
        state.commit();
        assert_eq!(state.round, Some(RoundPhase::Playing));
        assert_eq!(state.timeline, Some(Timeline::Killcam));
        state.request_timeline(Timeline::Killcam);
        assert_eq!(state.commit().timeline, Some(Timeline::Killcam)); // an explicit restart
        state.request_scope(MatchScope::Loading);
        state.commit();
        assert_eq!(state.round, None);
        assert_eq!(state.timeline, None);
    }
}
