use render_frontend::RenderFrontendState;
use render_scene::RenderSceneState;

use crate::feature_dispatch::ConsoleEcho;
use crate::{ConsoleCommand, ConsoleRegistry};

pub(crate) fn register(registry: &mut ConsoleRegistry) {
    registry.register(
        crate::CommandSpec::new("visionSetNaked")
            .usage("visionSetNaked <preset> [seconds] — apply a loaded vision preset"),
    );
    registry.register(
        crate::CommandSpec::new("visionReset")
            .usage("visionReset [seconds] — restore the map vision"),
    );
}

pub(crate) fn route(
    commands: &[ConsoleCommand],
    scene_state: &RenderSceneState,
    frontend: &mut RenderFrontendState,
    net: &net::NetState,
    echo: &mut ConsoleEcho<'_>,
) {
    let Some(scene) = frontend.world_scene.as_ref() else {
        return;
    };
    let view = &scene_state.prepared_scene_view;
    let clock = &net.frame_clock;
    let glow = &frontend.glow_dvars;
    let film = &mut frontend.film_vision_view;
    for cmd in commands {
        let reset = match cmd.name.as_str() {
            "visionSetNaked" => false,
            "visionReset" => true,
            _ => continue,
        };
        let result = (|| -> Result<String, String> {
            if !view.ready {
                return Err("vision: no ready world view".into());
            }
            let (name, duration) = match (reset, cmd.args.as_slice()) {
                (true, []) => ("", None),
                (true, [duration]) => ("", Some(duration)),
                (false, [name]) => (name.as_str(), None),
                (false, [name, duration]) => (name.as_str(), Some(duration)),
                _ => {
                    return Err(
                        "usage: visionSetNaked <preset> [seconds] | visionReset [seconds]".into(),
                    );
                }
            };
            let seconds = duration
                .map_or(Ok(1.0), |s| s.parse::<f64>())
                .map_err(|_| "vision: invalid transition duration")?;
            if !seconds.is_finite() || seconds < 0.0 || seconds * 1000.0 > i32::MAX as f64 {
                return Err(
                    "vision: duration must be finite, nonnegative and fit milliseconds".into(),
                );
            }
            let preset = if name.is_empty() {
                if scene.film_vision.is_none() {
                    return Err("vision: map preset is unavailable".into());
                }
                None
            } else {
                let normalized = name.replace('\\', "/").to_ascii_lowercase();
                let stem = normalized.strip_prefix("vision/").unwrap_or(&normalized);
                let stem = stem.strip_suffix(".vision").unwrap_or(stem);
                let key = format!("vision/{stem}.vision");
                Some(match scene.film_visions.get(&key) {
                    Some(Ok(vision)) => *vision,
                    Some(Err(error)) => return Err(format!("vision: {key}: {error:?}")),
                    None => return Err(format!("vision: preset {key} is not loaded")),
                })
            };
            film.select(
                scene.film_vision,
                preset,
                clock.time(),
                (seconds * 1000.0).round() as i32,
                glow.allowed,
                glow.allowed_script_forced,
            );
            Ok(format!(
                "vision: {} transition={seconds}s",
                if name.is_empty() { "map" } else { name }
            ))
        })();
        let msg = result.unwrap_or_else(|error| error);
        echo.write(msg);
    }
}
