use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ScheduleLabel;
use std::any::{TypeId, type_name};

pub use runtime_contracts::{
    LifecycleState as LifecycleStateValue, LifecycleTransition as LifecycleTransitionValue, MatchScope, RoundPhase, Timeline,
};

pub type LifecycleState = crate::FrameValue<LifecycleStateValue>;
pub type LifecycleTransition<S> = crate::FrameMessage<LifecycleTransitionValue<S>>;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InMatch;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InRound;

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

#[derive(Component)]
pub struct ScopedEntity<S: ScopeValue>(pub S);

pub fn in_scope<S: ScopeValue>(scope: S) -> impl Fn(Res<LifecycleState>) -> bool {
    move |state| S::current(&state) == Some(scope)
}

#[derive(Resource, Default)]
pub struct LifecycleRuntime {
    initialized: bool,
    state: LifecycleStateValue,
    enter: Vec<(ScopeKey, ScopeEnterPhase, fn(&mut World))>,
    exit: Vec<(ScopeKey, fn(&mut World))>,
}

#[derive(Resource)]
pub struct Staging<R: Resource>(Option<R>);

impl<R: Resource> Default for Staging<R> {
    fn default() -> Self {
        Self(None)
    }
}

impl<R: Resource> Staging<R> {
    pub fn put(&mut self, value: R) {
        assert!(self.0.is_none(), "{} is already staged", type_name::<R>());
        self.0 = Some(value);
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeKind {
    Resource,
    Staged,
    Message,
}

struct Row {
    id: TypeId,
    state: TypeId,
    label: String,
    name: &'static str,
    kind: ScopeKind,
    optional: bool,
    live: bool,
    lifecycle: ScopeLifecycle,
    active: fn(&World, &str) -> bool,
}

struct ScopeLifecycle {
    install: fn(&mut World),
    retire: fn(&mut World),
    present: fn(&World) -> bool,
    staging_empty: fn(&World) -> bool,
    discard: fn(&mut World),
}

#[derive(Resource, Default)]
pub struct ScopeRegistry {
    rows: Vec<Row>,
    pub retirement_serial: u64,
    pub retired_resources: usize,
}

impl ScopeRegistry {
    pub fn lifetimes(&self) -> impl Iterator<Item = (&str, &str, ScopeKind, bool)> {
        self.rows
            .iter()
            .map(|row| (row.name, row.label.as_str(), row.kind, row.live))
    }

    pub fn rows(&self, world: &World) -> impl Iterator<Item = (&str, &str, ScopeKind, bool)> {
        self.rows.iter().map(move |row| {
            (
                row.name,
                row.label.as_str(),
                row.kind,
                (row.lifecycle.present)(world),
            )
        })
    }
}

pub struct ScopePlugin;

impl Plugin for ScopePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ScopeRegistry>()
            .init_resource::<LifecycleState>()
            .init_resource::<LifecycleRuntime>()
            .init_resource::<crate::Retiring>()
            .add_message::<LifecycleTransition<MatchScope>>()
            .add_message::<LifecycleTransition<RoundPhase>>()
            .add_message::<LifecycleTransition<Timeline>>();
        for schedule in [
            First.intern(),
            PreUpdate.intern(),
            crate::clock_bridge::BeforeFixedSteps.intern(),
            crate::clock_bridge::AfterFixedSteps.intern(),
            FixedFirst.intern(),
            FixedPreUpdate.intern(),
            FixedUpdate.intern(),
            FixedPostUpdate.intern(),
            FixedLast.intern(),
            Update.intern(),
            PostUpdate.intern(),
            Last.intern(),
        ] {
            app.configure_sets(
                schedule,
                InMatch.run_if(|state: Res<LifecycleState>| state.scope == MatchScope::Live),
            )
            .configure_sets(
                schedule,
                InRound
                    .run_if(|state: Res<LifecycleState>| state.round == Some(RoundPhase::Playing)),
            );
        }
        app.configure_sets(
            PostUpdate,
            (
                crate::RenderSet::Anim,
                crate::RenderSet::FrontendAssemble,
                crate::RenderSet::FrontendPrepare,
                crate::RenderSet::Fx,
            )
                .run_if(|state: Res<LifecycleState>| state.scope == MatchScope::Live),
        );
        app.add_systems(
            Update,
            capture_census
                .after(crate::ClientSet::Effects)
                .before(crate::ClientEdge(9)),
        );
    }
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
    pub fn take(world: &mut World) -> Self {
        let mut owner = world.remove_resource::<Self>().unwrap_or_default();
        if let Some(state) = world.get_resource::<LifecycleState>() {
            owner.state = state.value;
            owner.state.take_requests();
        }
        owner
    }
    pub fn commit(&mut self, world: &mut World) -> runtime_contracts::scope::ScopeBoundaries {
        if !world.contains_resource::<LifecycleState>() {
            return Default::default();
        }
        let initial = !self.initialized;
        self.initialized = true;
        let before = (self.state.scope, self.state.round, self.state.timeline);
        let requests = world.resource_mut::<LifecycleState>().take_requests();
        self.state.apply_changes(requests);
        let after = (self.state.scope, self.state.round, self.state.timeline);
        world.resource_mut::<LifecycleState>().value = self.state;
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
            world.write_message(LifecycleTransition::wrap(change));
        }
        if let Some(change) = round_change {
            world.write_message(LifecycleTransition::wrap(change));
        }
        if let Some(change) = timeline_change {
            world.write_message(LifecycleTransition::wrap(change));
        }
        // Children release before their parent; all release callbacks see their resources.
        if let Some(state) = timeline_change.and_then(|c| c.exited) {
            exit_scope(world, state, self);
        }
        if let Some(state) = round_change.and_then(|c| c.exited) {
            exit_scope(world, state, self);
        }
        if let Some(state) = match_change.and_then(|c| c.exited) {
            exit_scope(world, state, self);
        }
        if let Some(state) = timeline_change.and_then(|c| c.exited) {
            retire_scope(world, state);
        }
        if let Some(state) = round_change.and_then(|c| c.exited) {
            retire_scope(world, state);
        }
        if let Some(state) = match_change.and_then(|c| c.exited) {
            retire_scope(world, state);
        }
        if let Some(state) = match_change.and_then(|c| c.entered) {
            enter_scope(world, state, self);
        }
        if let Some(state) = round_change.and_then(|c| c.entered) {
            enter_scope(world, state, self);
        }
        if let Some(state) = timeline_change.and_then(|c| c.entered) {
            enter_scope(world, state, self);
        }
        runtime_contracts::scope::ScopeBoundaries::from_transitions(match_change, timeline_change)
    }
}

fn scope_label<S: ScopeValue>(scope: &S) -> String {
    if TypeId::of::<S>() == TypeId::of::<Timeline>() {
        "Timeline".to_owned()
    } else {
        format!("{scope:?}")
    }
}

fn exit_scope<S: ScopeValue>(world: &mut World, state: S, hooks: &LifecycleRuntime) {
    let callbacks = hooks
        .exit
        .iter()
        .filter(|(scope, _)| *scope == state.key())
        .map(|(_, run)| *run);
    for run in callbacks {
        run(world);
    }
    world.despawn_all_where::<&ScopedEntity<S>, bevy_ecs::query::Allow<bevy_ecs::entity_disabling::Disabled>>(|owner| owner.0 == state);
}

fn enter_scope<S: ScopeValue>(world: &mut World, state: S, hooks: &LifecycleRuntime) {
    install_scope(world, &state);
    for phase in [ScopeEnterPhase::Derive, ScopeEnterPhase::Announce] {
        let callbacks = hooks
            .enter
            .iter()
            .filter(|(scope, when, _)| *scope == state.key() && *when == phase)
            .map(|(_, _, run)| *run);
        for run in callbacks {
            run(world);
        }
    }
}

fn install_scope<S: ScopeValue>(world: &mut World, scope: &S) {
    let label = scope_label(scope);
    let actions: Vec<_> = world
        .resource::<ScopeRegistry>()
        .rows
        .iter()
        .filter(|row| row.state == TypeId::of::<S>() && row.label == label)
        .map(|row| row.lifecycle.install)
        .collect();
    for install in actions {
        install(world);
    }
}

fn retire_scope<S: ScopeValue>(world: &mut World, state: S) {
    let label = scope_label(&state);
    let actions: Vec<_> = world
        .resource::<ScopeRegistry>()
        .rows
        .iter()
        .rev()
        .filter(|row| row.state == TypeId::of::<S>() && row.label == label)
        .map(|row| {
            (
                row.lifecycle.retire,
                row.lifecycle.present,
                row.kind,
                row.name,
            )
        })
        .collect();
    for (retire, present, kind, name) in &actions {
        retire(world);
        if matches!(kind, ScopeKind::Resource | ScopeKind::Staged) {
            assert!(!present(world), "{name} survived scope exit");
        }
    }
    if !actions.is_empty() {
        world.resource_mut::<crate::Retiring>().mark_teardown();
        let mut registry = world.resource_mut::<ScopeRegistry>();
        registry.retirement_serial = registry.retirement_serial.wrapping_add(1);
        registry.retired_resources = actions.len();
    }
}

pub fn verify_registry(world: &World) {
    if !cfg!(debug_assertions) || !world.contains_resource::<ScopeRegistry>() {
        return;
    }
    for row in &world.resource::<ScopeRegistry>().rows {
        if matches!(row.kind, ScopeKind::Resource | ScopeKind::Staged) {
            assert!(
                (row.active)(world, &row.label) && (row.optional || (row.lifecycle.present)(world))
                    || !(row.active)(world, &row.label) && !(row.lifecycle.present)(world),
                "{} outside {}",
                row.name,
                row.label
            );
        }
        let install_pending =
            world.resource::<LifecycleState>().pending_scope() == Some(MatchScope::Live);
        if !install_pending {
            assert!(
                (row.lifecycle.staging_empty)(world),
                "{} staging not consumed",
                row.name
            );
        }
    }
}

pub fn discard_staging(world: &mut World) {
    let discard: Vec<_> = world
        .resource::<ScopeRegistry>()
        .rows
        .iter()
        .map(|row| row.lifecycle.discard)
        .collect();
    for retire in discard {
        retire(world);
    }
}

pub trait ScopeApp {
    fn init_app<R: Resource + FromWorld>(&mut self) -> &mut Self;
    fn on_scope_enter(
        &mut self,
        scope: impl ScopeValue,
        phase: ScopeEnterPhase,
        callback: fn(&mut World),
    ) -> &mut Self;
    fn on_scope_exit(&mut self, scope: impl ScopeValue, callback: fn(&mut World)) -> &mut Self;
    fn scoped<R: Resource + FromWorld>(&mut self, scope: impl ScopeValue) -> &mut Self;
    fn staged<R: Resource>(&mut self, scope: impl ScopeValue) -> &mut Self;
    fn scoped_message<M: Message>(&mut self, scope: impl ScopeValue) -> &mut Self;
}

fn present<R: Resource>(world: &World) -> bool {
    world.contains_resource::<R>()
}
fn active<S: ScopeValue>(world: &World, label: &str) -> bool {
    world
        .get_resource::<LifecycleState>()
        .and_then(S::current)
        .is_some_and(|state| scope_label(&state) == label)
}
fn install<R: Resource + FromWorld>(world: &mut World) {
    assert!(
        !world.contains_resource::<R>(),
        "{} already installed",
        type_name::<R>()
    );
    let value = world
        .get_resource_mut::<Staging<R>>()
        .and_then(|mut staging| staging.0.take())
        .unwrap_or_else(|| R::from_world(world));
    world.insert_resource(value);
}
fn install_staged<R: Resource>(world: &mut World) {
    let value = world
        .resource_mut::<Staging<R>>()
        .0
        .take()
        .unwrap_or_else(|| panic!("{} was not staged", type_name::<R>()));
    world.insert_resource(value);
}
fn retire<R: Resource>(world: &mut World) {
    if let Some(value) = world.remove_resource::<R>() {
        world.resource_mut::<crate::Retiring>().hand_over(value);
    }
    if let Some(mut staged) = world.get_resource_mut::<Staging<R>>()
        && let Some(value) = staged.0.take()
    {
        world.resource_mut::<crate::Retiring>().hand_over(value);
    }
}
fn retire_staging<R: Resource>(world: &mut World) {
    if let Some(mut staging) = world.get_resource_mut::<Staging<R>>()
        && let Some(value) = staging.0.take()
    {
        world.resource_mut::<crate::Retiring>().hand_over(value);
    }
}
fn staging_empty<R: Resource>(world: &World) -> bool {
    world
        .get_resource::<Staging<R>>()
        .is_none_or(Staging::is_empty)
}
fn messages_present<M: Message>(world: &World) -> bool {
    world
        .get_resource::<Messages<M>>()
        .is_some_and(|messages| !messages.is_empty())
}
fn clear_messages<M: Message>(world: &mut World) {
    world.resource_mut::<Messages<M>>().clear();
}
fn noop(_: &mut World) {}
fn empty(_: &World) -> bool {
    true
}

fn register<R: 'static, S: ScopeValue>(
    app: &mut App,
    scope: S,
    kind: ScopeKind,
    lifecycle: ScopeLifecycle,
) {
    let label = format!("{scope:?}");
    assert!(
        (TypeId::of::<S>() == TypeId::of::<MatchScope>()
            && matches!(label.as_str(), "Loading" | "Live"))
            || (TypeId::of::<S>() == TypeId::of::<RoundPhase>() && label == "Playing")
            || (TypeId::of::<S>() == TypeId::of::<Timeline>()
                && matches!(label.as_str(), "Live" | "Killcam")),
        "unsupported resource scope {label}"
    );
    if !app.is_plugin_added::<ScopePlugin>() {
        app.add_plugins(ScopePlugin);
    }
    let label = scope_label(&scope);
    let mut registry = app.world_mut().resource_mut::<ScopeRegistry>();
    if let Some(row) = registry.rows.iter().find(|row| row.id == TypeId::of::<R>()) {
        assert!(
            row.state == TypeId::of::<S>() && row.label == label && row.kind == kind,
            "{} has conflicting scope owners",
            type_name::<R>()
        );
        return;
    }
    let row = Row {
        id: TypeId::of::<R>(),
        state: TypeId::of::<S>(),
        label,
        name: type_name::<R>(),
        kind,
        optional: false,
        live: false,
        lifecycle,
        active: active::<S>,
    };
    registry.rows.push(row);
}

impl ScopeApp for App {
    fn on_scope_enter(
        &mut self,
        scope: impl ScopeValue,
        phase: ScopeEnterPhase,
        callback: fn(&mut World),
    ) -> &mut Self {
        if !self.is_plugin_added::<ScopePlugin>() {
            self.add_plugins(ScopePlugin);
        }
        self.world_mut()
            .resource_mut::<LifecycleRuntime>()
            .enter
            .push((scope.key(), phase, callback));
        self
    }
    fn on_scope_exit(&mut self, scope: impl ScopeValue, callback: fn(&mut World)) -> &mut Self {
        if !self.is_plugin_added::<ScopePlugin>() {
            self.add_plugins(ScopePlugin);
        }
        self.world_mut()
            .resource_mut::<LifecycleRuntime>()
            .exit
            .push((scope.key(), callback));
        self
    }
    fn init_app<R: Resource + FromWorld>(&mut self) -> &mut Self {
        self.init_resource::<R>()
    }
    fn scoped<R: Resource + FromWorld>(&mut self, scope: impl ScopeValue) -> &mut Self {
        register::<R, _>(
            self,
            scope,
            ScopeKind::Resource,
            ScopeLifecycle {
                install: install::<R>,
                retire: retire::<R>,
                present: present::<R>,
                staging_empty: staging_empty::<R>,
                discard: retire_staging::<R>,
            },
        );
        self
    }
    fn staged<R: Resource>(&mut self, scope: impl ScopeValue) -> &mut Self {
        register::<R, _>(
            self,
            scope,
            ScopeKind::Staged,
            ScopeLifecycle {
                install: install_staged::<R>,
                retire: retire::<R>,
                present: present::<R>,
                staging_empty: staging_empty::<R>,
                discard: retire_staging::<R>,
            },
        );
        self.init_resource::<Staging<R>>()
    }
    fn scoped_message<M: Message>(&mut self, scope: impl ScopeValue) -> &mut Self {
        register::<Messages<M>, _>(
            self,
            scope,
            ScopeKind::Message,
            ScopeLifecycle {
                install: noop,
                retire: clear_messages::<M>,
                present: messages_present::<M>,
                staging_empty: empty,
                discard: noop,
            },
        );
        self.add_message::<M>()
    }
}

pub fn stage<R: Resource>(world: &mut World, value: R) {
    let registered = world
        .resource::<ScopeRegistry>()
        .rows
        .iter()
        .find(|row| row.id == TypeId::of::<R>())
        .map(|row| {
            assert!(
                row.state == TypeId::of::<MatchScope>() && row.label == "Live",
                "{} staged for a conflicting scope",
                type_name::<R>()
            );
        })
        .is_some();
    if !registered {
        world.resource_mut::<ScopeRegistry>().rows.push(Row {
            id: TypeId::of::<R>(),
            state: TypeId::of::<MatchScope>(),
            label: format!("{:?}", MatchScope::Live),
            name: type_name::<R>(),
            kind: ScopeKind::Staged,
            optional: true,
            live: false,
            lifecycle: ScopeLifecycle {
                install: install_optional_staged::<R>,
                retire: retire::<R>,
                present: present::<R>,
                staging_empty: staging_empty::<R>,
                discard: retire_staging::<R>,
            },
            active: active::<MatchScope>,
        });
    }
    world.init_resource::<Staging<R>>();
    world.resource_mut::<Staging<R>>().put(value);
}

fn install_optional_staged<R: Resource>(world: &mut World) {
    if let Some(value) = world.resource_mut::<Staging<R>>().0.take() {
        world.insert_resource(value);
    }
}

pub fn insert<R: Resource>(world: &mut World, value: R, scope: MatchScope) {
    assert_eq!(
        world.resource::<LifecycleState>().scope,
        scope,
        "{} inserted outside its scope",
        type_name::<R>()
    );
    let registered = world
        .resource::<ScopeRegistry>()
        .rows
        .iter()
        .find(|row| row.id == TypeId::of::<R>())
        .map(|row| {
            assert!(
                row.state == TypeId::of::<MatchScope>() && row.label == format!("{scope:?}"),
                "{} inserted for a conflicting scope",
                type_name::<R>()
            );
        })
        .is_some();
    if !registered {
        world.resource_mut::<ScopeRegistry>().rows.push(Row {
            id: TypeId::of::<R>(),
            state: TypeId::of::<MatchScope>(),
            label: format!("{scope:?}"),
            name: type_name::<R>(),
            kind: ScopeKind::Resource,
            optional: true,
            live: false,
            lifecycle: ScopeLifecycle {
                install: noop,
                retire: retire::<R>,
                present: present::<R>,
                staging_empty: staging_empty::<R>,
                discard: retire_staging::<R>,
            },
            active: active::<MatchScope>,
        });
    }
    if let Some(previous) = world.remove_resource::<R>() {
        world.resource_mut::<crate::Retiring>().hand_over(previous);
    }
    world.insert_resource(value);
}

fn capture_census(world: &mut World) {
    let live: Vec<_> = world
        .resource::<ScopeRegistry>()
        .rows
        .iter()
        .map(|row| (row.lifecycle.present)(world))
        .collect();
    for (row, live) in world
        .resource_mut::<ScopeRegistry>()
        .rows
        .iter_mut()
        .zip(live)
    {
        row.live = live;
    }
}

#[cfg(test)]
mod native_lifecycle_bridge_tests {
    use super::*;
    #[derive(Resource, Default)]
    struct LiveValue;

    #[test]
    fn native_lifecycle_drives_scope_install_and_retirement() {
        let mut app = App::new();
        app.scoped::<LiveValue>(MatchScope::Live);
        let mut owner = LifecycleRuntime::take(app.world_mut());
        app.world_mut()
            .resource_mut::<LifecycleState>()
            .request_scope(MatchScope::Live);
        owner.commit(app.world_mut());
        assert!(app.world().contains_resource::<LiveValue>());
        assert_eq!(
            app.world().resource::<LifecycleState>().scope,
            MatchScope::Live
        );
        app.world_mut()
            .resource_mut::<LifecycleState>()
            .request_round(RoundPhase::Playing);
        owner.commit(app.world_mut());
        assert_eq!(
            app.world().resource::<LifecycleState>().round,
            Some(RoundPhase::Playing)
        );
        app.world_mut()
            .resource_mut::<LifecycleState>()
            .request_scope(MatchScope::Absent);
        owner.commit(app.world_mut());
        assert!(!app.world().contains_resource::<LiveValue>());
        assert_eq!(app.world().resource::<LifecycleState>().round, None);
    }

    #[derive(Resource, Default)]
    struct TimelineValue;
    #[derive(Resource, Default)]
    struct Trace(Vec<&'static str>);

    #[test]
    fn restart_and_parent_exit_have_explicit_ownership_order() {
        let mut app = App::new();
        app.init_resource::<Trace>()
            .scoped::<LiveValue>(MatchScope::Live)
            .scoped::<TimelineValue>(Timeline::Live)
            .on_scope_enter(MatchScope::Live, ScopeEnterPhase::Derive, |world| {
                assert!(world.contains_resource::<LiveValue>());
                world.resource_mut::<Trace>().0.push("match enter");
            })
            .on_scope_enter(Timeline::Live, ScopeEnterPhase::Derive, |world| {
                assert!(world.contains_resource::<TimelineValue>());
                world.resource_mut::<Trace>().0.push("timeline enter");
            })
            .on_scope_exit(Timeline::Live, |world| {
                assert!(world.contains_resource::<TimelineValue>());
                world.resource_mut::<Trace>().0.push("timeline exit");
            })
            .on_scope_exit(MatchScope::Live, |world| {
                assert!(world.contains_resource::<LiveValue>());
                world.resource_mut::<Trace>().0.push("match exit");
            });
        let world = app.world_mut();
        let mut owner = LifecycleRuntime::take(world);
        world
            .resource_mut::<LifecycleState>()
            .request_scope(MatchScope::Live);
        owner.commit(world);
        let match_entity = world.spawn(ScopedEntity(MatchScope::Live)).id();
        let timeline_entity = world.spawn(ScopedEntity(Timeline::Live)).id();
        world
            .resource_mut::<LifecycleState>()
            .request_timeline(Timeline::Live);
        owner.commit(world);
        assert!(world.contains_resource::<TimelineValue>());
        assert!(world.get_entity(match_entity).is_ok());
        assert!(world.get_entity(timeline_entity).is_err());
        let mut cursor =
            bevy_ecs::message::MessageCursor::<LifecycleTransition<Timeline>>::default();
        assert!(
            cursor
                .read(world.resource::<Messages<LifecycleTransition<Timeline>>>())
                .any(|change| change.exited == Some(Timeline::Live)
                    && change.entered == Some(Timeline::Live)
                    && change.allow_same_state_transitions)
        );
        world
            .resource_mut::<LifecycleState>()
            .request_scope(MatchScope::Absent);
        owner.commit(world);
        assert!(!world.contains_resource::<LiveValue>());
        assert!(!world.contains_resource::<TimelineValue>());
        assert!(world.get_entity(match_entity).is_err());
        assert_eq!(
            world.resource::<Trace>().0,
            [
                "match enter",
                "timeline enter",
                "timeline exit",
                "timeline enter",
                "timeline exit",
                "match exit",
            ]
        );
    }
}
