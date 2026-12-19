use std::path::{Component, Path, PathBuf};

use frame::FrameState;
use render_frontend::composition::RenderState;
use render_frontend::composition::diag::capture::{CaptureQueue, CaptureRequest};

use crate::{ConsoleCommand, ConsoleDomain};

pub(crate) fn route_capture_commands(
    commands: &[ConsoleCommand],
    frame: &FrameState,
    render: &mut RenderState,
    console: &mut ConsoleDomain,
) {
    let identity = frame.launch_identity.as_ref().map(|v| v.get());
    let capture = &mut render.capture_queue;
    let exit = &frame.exit;

    for cmd in commands {
        match cmd.name.as_str() {
            "screenshot" => {
                let any_screen = cmd.args.get(1).is_some_and(|arg| arg == "now");
                if cmd.args.len() > 2 || (cmd.args.len() == 2 && !any_screen) {
                    console.echo_line("usage: screenshot [name [now]]");
                    continue;
                }
                let Some(identity) = identity else {
                    console
                        .echo_line("screenshot: launch identity missing (artifacts path unknown)");
                    continue;
                };
                let path = match screenshot_path(
                    &identity.artifacts,
                    &identity.zone,
                    cmd.args.first().map(String::as_str),
                ) {
                    Ok(path) => path,
                    Err(error) => {
                        console.echo_line(format!("screenshot: {error}"));
                        continue;
                    }
                };
                if let Some(parent) = path.parent()
                    && let Err(error) = std::fs::create_dir_all(parent)
                {
                    console.echo_line(format!("screenshot: create {}: {error}", parent.display()));
                    continue;
                }

                capture.push(CaptureRequest {
                    path: path.clone(),
                    exit_after_capture: false,
                    any_screen,
                });
                console.echo_line(format!(
                    "screenshot: queued {} ({} waiting)",
                    path.display(),
                    capture.pending()
                ));
            }

            "exit" | "quit" => {
                let (queued, writing) = CaptureQueue::owed_at_exit(capture);
                render_frontend::composition::diag::capture::exit_is_user_quit();
                diag::lifecycle_boundary("quit_requested", "");
                if queued + writing > 0 {
                    console.echo_line(format!(
                        "quit: leaving {queued} queued and {writing} unfinished screenshot(s) behind"
                    ));
                }
                exit.request(0);
            }

            "finish_run" => {
                diag::lifecycle_boundary("quit_requested", " via=finish_run");
                let owed_shots = capture.exit_after_drained();
                if owed_shots {
                    console.echo_line("finish_run: waiting for queued screenshots");
                } else {
                    exit.request(0);
                }
            }
            _ => {}
        }
    }
}

fn screenshot_path(artifacts: &Path, zone: &str, name: Option<&str>) -> Result<PathBuf, String> {
    let name = name.unwrap_or(zone);
    let relative = Path::new(name);
    if relative.as_os_str().is_empty()
        || relative.is_absolute()
        || relative.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err("name must be relative to iw4l-artifacts/screenshots".into());
    }
    if let Some(extension) = relative.extension()
        && !extension.to_string_lossy().eq_ignore_ascii_case("png")
    {
        return Err("name must use a .png extension".into());
    }
    let mut path = artifacts.join("screenshots").join(relative);
    if path.extension().is_none() {
        path.set_extension("png");
    }
    Ok(path)
}
