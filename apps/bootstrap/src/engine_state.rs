//! Plain-Rust composition root owning all domain state structs.
use frame::render_runtime::ScopeBoundaries;
use frame::scope::{LifecycleRuntime, MatchScope, Timeline};
use render_frame::layers::NativeFrameLayers;

/// The entire runtime state of an IW4L process, composed explicitly from each
/// domain's plain-Rust state struct.
pub struct EngineState {
    pub frame: frame::FrameState,
    pub scene: render_frontend::scene::RenderSceneState,
    pub net: net::NetState,
    pub bots: bots::BotsState,
    pub audio: audio::AudioState,
    pub hud: hud::HudState,
    pub anim: render_frontend::presentation_anim::RenderAnimState,
    pub fx: render_frontend::presentation_fx::RenderFxState,
    pub frontend: render_frontend::RenderFrontendState,
    pub session: session::SessionState,
    pub render: render::RenderState,
    pub ui: ui::UiState,
    pub replay: replay::ReplayState,
    pub console: console::ConsoleDomain,
    pub theater: theater::TheaterState,

    // Bootstrap-owned startup/config state (taken by NativeFrameLoop on start)
    pub(crate) config: crate::engine_state::RuntimeConfig,
    pub(crate) gpu: Option<crate::engine_state::NativeGpuOwner>,
    pub(crate) audio_worker: Option<audio::AudioWorker>,
    pub(crate) render_transfer: Option<render::RenderTransfer>,
    pub(crate) render_layers: NativeFrameLayers,
    pub(crate) custom_update: Option<Box<dyn FnMut(&mut EngineState) + Send + Sync>>,
    pub(crate) manifest_registration: crate::run_manifest::ManifestRegistration,
    pub(crate) shell_ui_images: Option<crate::launch::ShellUiImages>,
    pub(crate) shell_common_task: Option<crate::launch::ShellCommonTask>,
}

impl EngineState {
    pub fn new() -> Self {
        render_frontend::register_early_program_compiler();
        let mut scene = render_frontend::scene::RenderSceneState::default();
        let (render, render_transfer) = render::RenderState::new(&mut scene);
        let ui = ui::UiState::default();
        let render_layers = NativeFrameLayers {
            ui: Some(Box::new(ui::native_ui::NativeUiLayer::new(
                ui.font.0.clone(),
            ))),
            scaled_background: Some(Box::new(render_transfer.scaled_target_layer())),
        };
        Self {
            frame: frame::FrameState::default(),
            scene,
            net: net::NetState::default(),
            bots: bots::BotsState::default(),
            audio: audio::AudioState::new(),
            hud: hud::HudState::default(),
            anim: render_frontend::presentation_anim::RenderAnimState::new(),
            fx: render_frontend::presentation_fx::RenderFxState::default(),
            frontend: render_frontend::RenderFrontendState::default(),
            session: session::SessionState::default(),
            render,
            ui,
            replay: replay::ReplayState::default(),
            console: console::ConsoleDomain::new(),
            theater: theater::TheaterState::default(),
            config: crate::engine_state::RuntimeConfig::default(),
            gpu: None,
            audio_worker: None,
            render_transfer: Some(render_transfer),
            render_layers,
            custom_update: None,
            manifest_registration: crate::run_manifest::ManifestRegistration::default(),
            shell_ui_images: None,
            shell_common_task: None,
        }
    }

    pub(crate) fn advance_all_journals(&mut self) {
        self.frame.advance_journals();
        self.net.advance_journals();
        self.console.advance_journals();
    }

    pub(crate) fn flush_net_entity_events(&mut self) {
        if self.net.dispatched_events.is_empty() {
            return;
        }
        let events = std::mem::take(&mut self.net.dispatched_events);
        let weapons = self.session.prepared_weapons.as_ref().map(|w| w.get());
        let frontend_assets = render_frontend::RenderFrontendAssets {
            weapons: self.session.prepared_weapons.as_ref(),
            models: self.session.prepared_model_content.as_ref(),
            load: Some(&self.session.load_runtime),
        };
        for event in events.retired {
            audio::on_centity_retired(&mut self.audio, event);
            render_frontend::presentation_anim::occupancy::remote_body::on_centity_retired(
                &mut self.anim,
                &event,
            );
            render_frontend::adapters::fx::system::on_centity_retired(&event, &mut self.fx);
        }
        for event in events.event_sounds {
            audio::on_entity_event_sound(&self.net, &mut self.audio, weapons, event);
            render_frontend::adapters::anim::dyn_ent_wake::on_entity_event_sound(
                &event,
                &mut self.scene,
                &mut self.anim,
                &mut self.fx,
                &mut self.frontend,
                frontend_assets,
            );
        }
        for event in events.weapon_fires {
            render_frontend::adapters::fx::system::on_weapon_fire(
                &event,
                &self.frame,
                &self.net,
                &mut self.audio,
                &mut self.anim,
                &mut self.frontend,
                frontend_assets,
            );
        }
        for event in events.eject_brass {
            render_frontend::adapters::fx::system::on_eject_brass(
                &event,
                &self.frame,
                &self.net,
                &mut self.anim,
                &mut self.fx,
                &self.frontend,
                frontend_assets,
            );
        }
        for event in events.bullet_hits {
            render_frontend::adapters::fx::system::on_bullet_hit(&event, &mut self.frontend);
        }
        for event in events.grenade_contacts {
            audio::on_entity_grenade_contact(&mut self.audio, weapons, event);
        }
        for event in events.explosions {
            render_frontend::adapters::anim::dyn_ent_wake::on_entity_explosion(
                &event,
                &mut self.scene,
                &mut self.anim,
                &mut self.fx,
                &mut self.frontend,
                frontend_assets,
            );
            render_frontend::adapters::fx::system::on_explosion(
                &event,
                &mut self.audio,
                &mut self.fx,
                &self.frontend,
                frontend_assets,
            );
        }
        for event in events.rumbles {
            audio::on_entity_rumble(&self.net, &mut self.audio, event);
        }
        for event in events.physics_spheres {
            render_frontend::adapters::anim::dyn_ent_wake::on_physics_sphere(
                &event,
                &self.scene,
                &mut self.anim,
            );
        }
        for event in events.play_fx {
            render_frontend::adapters::fx::system::on_play_fx(
                &event,
                &self.net,
                &mut self.anim,
                &mut self.fx,
                &mut self.frontend,
            );
        }
        for event in events.obituaries {
            hud::on_entity_obituary(&self.net, &mut self.hud, weapons, &event);
        }
        for event in events.movement_sounds {
            audio::on_entity_movement_sound(&self.net, &mut self.audio, event);
        }
        for event in events.melee_bloods {
            render_frontend::adapters::fx::system::on_melee_blood(
                &event,
                &self.frame,
                &self.net,
                &self.anim,
                &mut self.fx,
                &self.frontend,
            );
        }
    }

    pub(crate) fn commit_lifecycle(&mut self, lifecycle: &mut LifecycleRuntime) -> ScopeBoundaries {
        let committed = lifecycle.commit(
            &mut self.frame.lifecycle,
            &mut self.frame.lifecycle_requests,
            &mut self.frame.lifecycle_events,
        );
        let role = self.frame.role;

        // Exits (innermost first: Timeline -> Match)
        if committed.timeline_change.and_then(|t| t.exited) == Some(Timeline::Live) {
            self.net.exit_timeline_scope(role);
            self.hud.exit_timeline_scope();
            self.anim.exit_timeline_scope();
            self.fx.exit_timeline_scope();
            self.frontend.exit_timeline_scope();
            self.session.exit_timeline_scope();
            self.audio
                .exit_timeline_scope(&self.frame.gamepads, &mut self.frame.rumble_queue);
        }

        if committed.match_change.and_then(|t| t.exited) == Some(MatchScope::Loading) {
            self.frame.exit_loading_scope();
            self.session.exit_loading_scope(&mut self.frame.retiring);
            self.audio.exit_loading_scope();
        }

        if committed.match_change.and_then(|t| t.exited) == Some(MatchScope::Live) {
            self.console.exit_match_scope(&mut self.frame, &mut self.ui);
            self.replay.exit_match_scope(&mut self.frame.retiring);
            self.ui.exit_match_scope(&mut self.frame);
            self.session
                .exit_match_scope(&mut self.frame, &mut self.net);
            self.frontend.exit_match_scope(&mut self.frame.retiring);
            self.fx.exit_match_scope(&mut self.frame.retiring);
            self.anim.exit_match_scope(&mut self.frame.retiring);
            self.hud.exit_match_scope();
            self.audio.exit_match_scope(&mut self.frame.retiring);
            self.bots.exit_match_scope();
            self.net.exit_match_scope(role);
            self.scene.exit_match_scope(&mut self.frame.retiring);
            self.render.exit_match_scope(&mut self.frame.retiring);
            self.frame.exit_match_scope();
            self.frame.scope_census.retirement_serial =
                self.frame.scope_census.retirement_serial.wrapping_add(1);
            diag::trim_allocator_memory();
        }

        // Enters (outermost first: Match -> Timeline)
        if committed.match_change.and_then(|t| t.entered) == Some(MatchScope::Absent) {
            self.theater
                .enter_absent_scope(&mut self.frame, &mut self.scene, &mut self.replay);
            self.replay.enter_absent_scope(&self.frame);
        }

        if committed.match_change.and_then(|t| t.entered) == Some(MatchScope::Live) {
            self.frame.enter_match_scope();
            self.net.enter_match_scope(role);
            self.audio.enter_match_scope();
            self.hud.enter_match_scope();
            self.fx.enter_match_scope();
            self.frontend.enter_match_scope(&mut self.scene);
            if let Some(handoff) =
                self.session
                    .enter_match_scope(&mut self.frame, &mut self.net, &mut self.audio)
            {
                self.scene.sim_camera = handoff.sim_cam;
                self.anim
                    .stage_dyn_ent_phys(handoff.dyn_ent_phys_clip, handoff.dyn_ent_phys_world);
                self.anim.stage_atlas_clips(handoff.atlas_clips);
            }
            self.anim.enter_match_scope();
            self.console.enter_match_scope();
        }

        if committed.timeline_change.and_then(|t| t.entered) == Some(Timeline::Live) {
            self.net.enter_timeline_scope(role);
            self.frontend.enter_timeline_scope(&mut self.fx);
        }

        committed.boundaries
    }
}

impl Default for EngineState {
    fn default() -> Self {
        Self::new()
    }
}

use frame::RuntimeRole;
use frame::window::{WindowPlugin, WindowRuntime};

#[derive(Default, Clone, Copy)]
pub(crate) struct RuntimeConfig {
    pub pipelined_rendering: bool,
    pub has_runtime: bool,
    pub has_shell_common: bool,
}

pub fn add_runtime_plugins(state: &mut EngineState) {
    add_runtime_plugins_with_role(state, RuntimeRole::Listen);
}

pub fn add_runtime_plugins_with_role(state: &mut EngineState, role: RuntimeRole) {
    let master_intent = state.net.master_launch_intent.clone();
    state.net = net::NetState::init_role(role, &mut state.frame, master_intent);
    let silent =
        state.frame.headless || role == RuntimeRole::Dedicated || audio::AudioSilent::active();
    state.audio.silent = silent;
    state.audio.worker = None;
    let (audio_runtime, audio_worker) = audio::AudioRuntime::start(!silent);
    state.audio.runtime = Some(audio_runtime);
    state.audio_worker = Some(audio_worker);
    state.config.has_runtime = true;
}

pub fn init_default_runtime(state: &mut EngineState, mut window: WindowPlugin) {
    if let Some(primary) = window.primary_window.as_mut() {
        primary.desired_maximum_frame_latency = core::num::NonZeroU32::new(frame_latency());
    }
    let mut options = gpu_core::device::GpuOptions::from_env();
    use gpu_core::wgpu::Features;
    options.required = Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
        | Features::TEXTURE_FORMAT_16BIT_NORM
        | Features::TEXTURE_COMPRESSION_BC
        | Features::POLYGON_MODE_LINE
        | Features::TEXTURE_BINDING_ARRAY
        | Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING
        | Features::PARTIALLY_BOUND_BINDING_ARRAY
        | Features::INDIRECT_FIRST_INSTANCE
        | Features::MULTI_DRAW_INDIRECT_COUNT;
    let gpu = std::sync::Arc::new(
        futures_lite::future::block_on(gpu_core::device::GpuRuntime::open(&options))
            .unwrap_or_else(|error| panic!("native renderer initialization: {error}")),
    );
    diag::info!(
        Launch,
        "native GPU: {} ({:?})",
        gpu.info.name,
        gpu.info.backend
    );
    init_logging();
    if let Some(primary) = window.primary_window {
        state.frame.window = Some(WindowRuntime::primary(primary));
    }
    let gpu_owner = NativeGpuOwner(gpu);
    state.scene.set_gpu(&gpu_owner.0);
    if let Some(transfer) = state.render_transfer.as_mut() {
        transfer.initialize(render_frontend::scene::NativeGpuHandles::from(
            gpu_owner.0.as_ref(),
        ));
    }
    state.gpu = Some(gpu_owner);
    state.config.pipelined_rendering = pipelined_rendering();
}

/// One application-owned generation keeps native GPU resources alive across
/// extraction and submission.
#[derive(Clone)]
pub(crate) struct NativeGpuOwner(pub std::sync::Arc<gpu_core::device::GpuRuntime>);

const PIPELINED_RENDERING_ENV: &str = "IW4L_PIPELINED_RENDERING";

/// Overlap rendering with the next main frame. Extraction remains the ownership
/// boundary; the bounded render channel permits one outstanding frame.
/// Set IW4L_PIPELINED_RENDERING=0 for synchronous presentation.
fn pipelined_rendering() -> bool {
    match std::env::var_os(PIPELINED_RENDERING_ENV) {
        None => true,
        Some(_) => perf::switch(PIPELINED_RENDERING_ENV),
    }
}

const FRAME_LATENCY_ENV: &str = "IW4L_FRAME_LATENCY";

pub(crate) fn frame_latency() -> u32 {
    const DEFAULT: u32 = if cfg!(target_os = "macos") { 2 } else { 1 };
    static FRAMES: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *FRAMES.get_or_init(|| {
        let Some(asked) = std::env::var_os(FRAME_LATENCY_ENV) else {
            return DEFAULT;
        };
        match asked.to_str().map(str::trim).and_then(|v| v.parse().ok()) {
            Some(frames) if frames > 0 => frames,
            _ => {
                diag::warn!(
                    Launch,
                    "{FRAME_LATENCY_ENV}={} is not a frame count; using {DEFAULT}",
                    asked.to_string_lossy(),
                );
                DEFAULT
            }
        }
    })
}

fn init_logging() {
    use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};

    let defaults = EnvFilter::new("warn,iw4l=info");
    let filter = std::env::var("RUST_LOG")
        .ok()
        .and_then(|value| {
            value
                .split(',')
                .filter(|s| !s.is_empty())
                .try_fold(defaults.clone(), |filter, directive| {
                    directive.parse().ok().map(|d| filter.add_directive(d))
                })
        })
        .unwrap_or(defaults);
    let subscriber = tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr));
    let _ = subscriber.try_init();
}
