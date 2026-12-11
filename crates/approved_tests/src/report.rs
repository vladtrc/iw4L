use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::runner::{End, Event, Outcome};
use crate::scenario::Phase;
use crate::scenarios::heavy_gameplay_lifecycle::SCENARIO;

pub fn write(run_dir: &Path, manifest: &Value) -> Result<(), String> {
    let path = run_dir.join("run.json");
    let tmp = run_dir.join(".run.json.tmp");
    let text = serde_json::to_string_pretty(manifest).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
}

fn stdout_of(program: &str, args: &[&str], cwd: &Path) -> Option<String> {
    let out = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

pub fn build_facts(root: &Path, bin: &Path) -> Value {
    let dirty = stdout_of(
        "git",
        &["status", "--porcelain", "--untracked-files=no"],
        root,
    )
    .map(|s| s.lines().count());
    let profile = bin
        .parent()
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned());
    let meta = std::fs::metadata(bin).ok();
    json!({
        "commit": stdout_of("git", &["rev-parse", "HEAD"], root),
        "dirty_tracked_files": dirty,
        "profile": profile,
        "binary": bin.display().to_string(),
        "binary_bytes": meta.as_ref().map(std::fs::Metadata::len),
        "binary_modified_unix": meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs()),
    })
}

pub fn platform_facts() -> Value {
    json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "kernel": stdout_of("uname", &["-sr"], Path::new(".")),
        "session": std::env::var("XDG_SESSION_TYPE").ok(),
        "cpus": std::thread::available_parallelism().map(|n| n.get()).ok(),
    })
}

#[derive(Default)]
struct PhaseLog {
    forced_spawn: Option<String>,
    give: Vec<String>,
    warnings: Noise,
}

#[derive(Default, Clone)]
struct Noise {
    warn: u64,
    error: u64,
    notable: Vec<String>,
    heads: BTreeMap<String, u64>,
}

const NOTABLE_KEPT: usize = 20;
const HEADS_KEPT: usize = 10;
const HEAD_CHARS: usize = 72;

impl Noise {
    fn push(&mut self, level: &str, message: &str) {
        let failure = [
            "timed out",
            "script aborted",
            "panicked",
            "refused —",
            " refused tried=",
            "spawn: refused",
            "spawn: aborted",
        ]
        .iter()
        .any(|s| message.contains(s));
        match level {
            "error" => self.error += 1,
            "warn" => self.warn += 1,
            _ if failure => {}
            _ => return,
        }
        if (level == "error" || failure) && self.notable.len() < NOTABLE_KEPT {
            self.notable.push(message.to_owned());
        } else if level == "warn" {
            let head: String = message.chars().take(HEAD_CHARS).collect();
            *self.heads.entry(head).or_insert(0) += 1;
        }
    }

    fn to_json(&self) -> Value {
        let mut heads: Vec<(&String, &u64)> = self.heads.iter().collect();
        heads.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        json!({
            "warn": self.warn,
            "error": self.error,
            "notable": self.notable,
            "top_warn_heads": heads
                .iter()
                .take(HEADS_KEPT)
                .map(|(head, n)| json!({ "head": head, "count": n }))
                .collect::<Vec<_>>(),
            "distinct_warn_heads": self.heads.len(),
        })
    }
}

fn read_log(path: &Path) -> (BTreeMap<String, PhaseLog>, Noise) {
    let mut phases: BTreeMap<String, PhaseLog> = BTreeMap::new();
    let mut unphased = Noise::default();
    let Ok(text) = std::fs::read_to_string(path) else {
        return (phases, unphased);
    };
    let mut current: Option<String> = None;
    for line in text.lines() {
        if let Some(at) = line.find("benchmark-mark:") {
            if let Some(event) = crate::runner::parse(&line[at..], "benchmark-mark:", 0)
                && let Some(label) = event.get("label")
                && let Some(phase) = label.strip_suffix(".begin")
            {
                current = Some(phase.to_owned());
            }
            continue;
        }
        let bucket = current
            .as_ref()
            .map(|p| phases.entry(p.clone()).or_default());
        let level = line.split("  ").nth(1).unwrap_or("").trim();
        let message = line.split("  ").skip(2).collect::<Vec<_>>().join("  ");
        let message = if message.is_empty() {
            line.to_owned()
        } else {
            message
        };
        if message.starts_with("spawn: forced") {
            if let Some(b) = bucket {
                b.forced_spawn = Some(message);
            }
        } else if message.starts_with("give:") {
            if let Some(b) = bucket {
                b.give.push(message);
            }
        } else {
            match bucket {
                Some(b) => b.warnings.push(level, &message),
                None => unphased.push(level, &message),
            }
        }
    }
    (phases, unphased)
}

fn parse_forced(line: &str) -> Value {
    if line.contains(" refused ") {
        return json!({ "refused": true, "line": line });
    }
    let origin = line
        .split("origin=[")
        .nth(1)
        .and_then(|s| s.split(']').next())
        .map(|s| {
            s.split(',')
                .filter_map(|v| v.trim().parse::<f64>().ok())
                .collect::<Vec<_>>()
        });
    let after = line.split("origin=[").nth(1).unwrap_or("");
    let field = |key: &str| {
        after
            .split_whitespace()
            .find_map(|t| t.strip_prefix(key))
            .map(str::to_owned)
    };
    json!({
        "refused": false,
        "origin": origin,
        "yaw": field("yaw=").and_then(|v| v.parse::<f64>().ok()),
        "source": field("source="),
        "tried": field("tried=").and_then(|v| v.parse::<u64>().ok()),
        "fallback": field("fallback="),
    })
}

fn mark<'a>(marks: &'a [Event], label: &str) -> Option<&'a Event> {
    marks.iter().find(|m| m.get("label") == Some(label))
}

fn origin(event: &Event) -> Option<[f64; 3]> {
    let raw = event.get("origin")?;
    let v: Vec<f64> = raw.split(',').filter_map(|s| s.parse().ok()).collect();
    (v.len() == 3).then(|| [v[0], v[1], v[2]])
}

fn facts(event: &Event) -> Value {
    json!({
        "ns": event.ns(),
        "controller_ms": event.at_ms,
        "tick": event.num("tick"),
        "clients": event.num("clients"),
        "alive": event.num("alive"),
        "match_kills": event.num("kills"),
        "match_deaths": event.num("deaths"),
        "local": event.get("local"),
        "local_life": event.num("local_life"),
        "local_deaths": event.num("local_deaths"),
        "origin": origin(event),
        "yaw": event.num("yaw"),
        "rss_mib": event.num("rss_mib"),
        "heap_mib": event.num("heap_mib"),
    })
}

fn event_json(event: &Event) -> Value {
    let mut v = json!({ "ns": event.ns(), "controller_ms": event.at_ms });
    for (k, val) in &event.fields {
        if k != "ns" && k != "pid" {
            v[k] = val.clone().into();
        }
    }
    v
}

struct ScriptMap {
    map: String,
    installed: Option<Event>,
    refused: Option<Event>,
}

impl ScriptMap {
    fn gather(events: &[Event], map: &str) -> Self {
        let named = |name: &str| {
            events
                .iter()
                .find(|e| e.name == name && e.get("map") == Some(map))
                .cloned()
        };
        Self {
            map: map.to_owned(),
            installed: named("installed"),
            refused: named("refused"),
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "map": self.map,
            "installed": self.installed.as_ref().map(event_json),
            "refused": self.refused.as_ref().map(event_json),
        })
    }
}

struct ScriptEvidence {
    a: ScriptMap,
    b: ScriptMap,
    execution_fault: Option<String>,
}

impl ScriptEvidence {
    fn gather(run_dir: &Path, events: &[Event], map_a: &str, map_b: &str) -> Self {
        let execution_fault = std::fs::read_to_string(run_dir.join("child_stderr.txt"))
            .ok()
            .and_then(|text| {
                text.lines().find_map(|line| {
                    line.find("GSC execution failed:")
                        .map(|at| line[at..].to_owned())
                })
            })
            .or_else(|| {
                events
                    .iter()
                    .find(|e| e.name == "fault")
                    .map(|e| format!("GSC execution failed: {}", e.get("fault").unwrap_or("")))
            });
        Self {
            a: ScriptMap::gather(events, map_a),
            b: ScriptMap::gather(events, map_b),
            execution_fault,
        }
    }

    fn failure(&self, events: &[Event]) -> Option<String> {
        refused_since(events, 0).or_else(|| self.execution_fault.clone())
    }

    fn to_json(&self, events: &[Event]) -> Value {
        json!({
            "a": self.a.to_json(),
            "b": self.b.to_json(),
            "execution_fault": self.execution_fault,
            "events": events.iter().map(|e| {
                let mut v = event_json(e);
                v["event"] = e.name.clone().into();
                v
            }).collect::<Vec<_>>(),
        })
    }
}

fn refused_since(events: &[Event], from: u128) -> Option<String> {
    events
        .iter()
        .find(|e| e.name == "refused" && e.ns().unwrap_or(0) >= from)
        .map(refusal_text)
}

fn refusal_text(event: &Event) -> String {
    format!(
        "GSC {} refused on {}: {}",
        event.get("stage").unwrap_or("?"),
        event.get("map").unwrap_or("?"),
        event.get("fault").unwrap_or("")
    )
}

struct Assertions(Vec<Value>);

impl Assertions {
    fn check(&mut self, id: &str, passed: bool, evidence: impl Into<Value>) {
        self.0
            .push(json!({ "id": id, "passed": passed, "evidence": evidence.into() }));
    }
    fn all_passed(&self) -> bool {
        self.0.iter().all(|a| a["passed"] == true)
    }
}

// A pack cooker can replace latest.log after the game has opened its own log.
fn game_log(run_dir: &Path) -> Option<PathBuf> {
    let output = std::fs::File::open(run_dir.join("child_stdout.txt")).ok()?;
    for line in BufReader::new(output).lines() {
        let line = line.ok()?;
        let Some((_, message)) = line.trim_start().split_once(' ') else {
            continue;
        };
        let Some(path) = message.strip_prefix("log: ") else {
            continue;
        };
        let path = path
            .strip_suffix(')')
            .and_then(|s| s.rsplit_once(" ("))
            .map_or(path, |(path, _)| path);
        return Some(run_dir.join(path));
    }
    None
}

pub fn finish(run_dir: &Path, manifest: &mut Value, phases: &[Phase], outcome: &Outcome) -> bool {
    let child = run_dir.join("iw4l-artifacts");
    let log_path = game_log(run_dir).unwrap_or_else(|| child.join("logs/latest.log"));
    let (log, unphased) = read_log(&log_path);
    let marks = &outcome.marks;
    let lifecycle = &outcome.lifecycle;
    let map_b = manifest["maps"]["b"].as_str().unwrap_or("").to_owned();
    let script = ScriptEvidence::gather(run_dir, &outcome.script, SCENARIO.map_a, &map_b);

    let (end_json, exit_ms, exited_clean) = match &outcome.end {
        End::Exited { code, at_ms } => (
            json!({ "kind": "exited", "code": code, "controller_ms": at_ms }),
            Some(*at_ms),
            *code == Some(0),
        ),
        End::Timeout { waiting_for, at_ms } => (
            json!({ "kind": "killed_after_timeout", "waiting_for": waiting_for, "controller_ms": at_ms }),
            None,
            false,
        ),
        End::SpawnFailed(reason) => (
            json!({ "kind": "spawn_failed", "reason": reason }),
            None,
            false,
        ),
    };
    manifest["process"] = end_json;
    let failure_reason = |begin: Option<&Event>| {
        let from = begin.and_then(Event::ns).unwrap_or(0);
        if let Some(refused) = refused_since(&outcome.script, from) {
            return refused;
        }
        match &outcome.end {
            End::Exited { code, .. } => match &script.execution_fault {
                Some(fault) => format!("process exited (code {code:?}): {fault}"),
                None => format!("process exited (code {code:?}) before this phase ended"),
            },
            End::Timeout { waiting_for, .. } => format!("timeout waiting for {waiting_for}"),
            End::SpawnFailed(reason) => reason.clone(),
        }
    };

    manifest["render"] = match &outcome.runtime {
        Some(r) => json!({
            "backend": r.get("backend"),
            "adapter": r.get("adapter"),
            "window": r.get("window"),
            "render_target": r.get("target"),
            "present_mode": r.get("present"),
        }),
        None => json!({ "backend": "unknown", "note": "the game printed no runtime line" }),
    };

    let mut phase_rows = Vec::new();
    for phase in phases {
        let begin = mark(marks, &format!("{}.begin", phase.name));
        let end = if phase.name == "quit" {
            None
        } else {
            mark(marks, &format!("{}.end", phase.name))
        };
        let (status, reason, completed_ms) = match (begin, end, phase.name.as_str()) {
            (Some(_), _, "quit") => match exit_ms {
                Some(ms) if exited_clean => ("completed", None, Some(ms)),
                Some(ms) => ("failed", Some(failure_reason(begin)), Some(ms)),
                None => ("failed", Some(failure_reason(begin)), None),
            },
            (Some(_), Some(e), _) => ("completed", None, Some(e.at_ms)),
            (Some(_), None, _) => ("failed", Some(failure_reason(begin)), None),
            (None, _, _) => ("not_reached", None, None),
        };
        let warnings = log
            .get(&phase.name)
            .map(|l| l.warnings.to_json())
            .unwrap_or_else(|| Noise::default().to_json());
        phase_rows.push(json!({
            "name": phase.name,
            "status": status,
            "failure_reason": reason,
            "started_controller_ms": begin.map(|b| b.at_ms),
            "completed_controller_ms": completed_ms,
            "duration_ms": begin.zip(completed_ms).map(|(b, e)| e.saturating_sub(b.at_ms)),
            "game_ns": begin.and_then(Event::ns).zip(end.and_then(Event::ns))
                .map(|(b, e)| json!({ "begin": b, "end": e, "duration": e.saturating_sub(b) })),
            "facts_at_end": end.map(facts),
            "log": warnings,
        }));
    }
    if let Some(first) = phase_rows.first_mut() {
        first["started_controller_ms"] = 0.into();
        if let Some(end) = first["completed_controller_ms"].as_u64() {
            first["duration_ms"] = end.into();
        }
    }
    manifest["phases"] = phase_rows.into();

    let disconnect = lifecycle.iter().find(|e| e.name == "disconnect_requested");
    let after = |name: &str| {
        let from = disconnect.and_then(Event::ns).unwrap_or(0);
        lifecycle
            .iter()
            .find(|e| e.name == name && e.ns().unwrap_or(0) >= from)
    };
    let boundary = |e: Option<&Event>| e.map(event_json);
    let revoked = after("local_session_revoked");
    let menu = after("menu_interactive");
    let teardown = after("old_runtime_teardown_complete");
    let settled = after("retirement_settled");
    let quit = lifecycle.iter().find(|e| e.name == "quit_requested");
    manifest["lifecycle"] = json!({
        "disconnect_requested": boundary(disconnect),
        "local_session_revoked": boundary(revoked),
        "menu_interactive": boundary(menu),
        "old_runtime_teardown_complete": boundary(teardown),
        "retirement_settled": boundary(settled),
        "retirement_outstanding": teardown.and_then(|t| t.get("in_flight")).map(str::to_owned),
        "quit_requested": boundary(quit),
        "process_exited": exit_ms.map(|ms| json!({ "controller_ms": ms })),
        "quit_to_exit_ms": quit.zip(exit_ms).map(|(q, e)| e.saturating_sub(q.at_ms)),
    });

    let mut asserts = Assertions(Vec::new());
    let scenes = manifest["scenes"]
        .as_array()
        .cloned()
        .unwrap_or_else(Vec::new);
    let mut observed_scenes = Vec::new();
    for mut scene in scenes {
        let phase = scene["phase"].as_str().unwrap_or("").to_owned();
        let index = phase
            .rsplit('_')
            .next()
            .and_then(|n| n.parse::<usize>().ok())
            .map_or(0, |n| n.saturating_sub(1));
        let declared = SCENARIO.scenes.get(index);
        let ticks = declared.map_or(0, |s| s.ticks);
        let commands_move = declared.is_some_and(|s| {
            s.hold
                .iter()
                .any(|h| matches!(*h, "+forward" | "+back" | "+moveleft" | "+moveright"))
        });
        let phase_log = log.get(&phase);
        let spawn = phase_log
            .and_then(|l| l.forced_spawn.as_deref())
            .map(parse_forced);
        let spawned = mark(marks, &format!("{phase}.spawned"));
        let done = mark(marks, &format!("{phase}.inputs_done"));
        let give = phase_log.map(|l| l.give.clone()).unwrap_or_else(Vec::new);
        let weapon_used = scene["weapon"]["give"].as_str().map(|asked| {
            if give.iter().any(|g| g.starts_with("give: queued")) {
                json!({ "used": asked, "fallback_taken": false, "log": give })
            } else {
                json!({ "used": scene["weapon"]["fallback"], "fallback_taken": true, "log": give })
            }
        });
        let tick_delta = spawned
            .and_then(|s| s.num("tick"))
            .zip(done.and_then(|d| d.num("tick")))
            .map(|(a, b)| b - a);
        let travel = spawned
            .and_then(origin)
            .zip(done.and_then(origin))
            .map(|(a, b)| {
                ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt()
            });
        let died = done.is_some_and(|d| d.get("local") != Some("Alive"))
            || spawned
                .and_then(|s| s.num("local_deaths"))
                .zip(done.and_then(|d| d.num("local_deaths")))
                .is_some_and(|(a, b)| b > a);
        let receipt = |key: &str| {
            spawned
                .and_then(|s| s.num(key))
                .zip(done.and_then(|d| d.num(key)))
                .map(|(a, b)| b - a)
        };
        let applied_cmds = receipt("local_cmds");
        let moving_cmds = receipt("local_moving_cmds");
        let path = receipt("local_path");
        let input_applied = applied_cmds.is_some_and(|n| n >= 1.0)
            && (!commands_move || moving_cmds.is_some_and(|n| n >= 1.0));
        let moved = path.is_some_and(|p| p >= 32.0);
        let outcome = match (input_applied, moved, died) {
            (false, _, true) => "died_before_input",
            (false, _, false) => "input_not_applied",
            (true, true, _) => "moved",
            (true, false, true) => "died",
            (true, false, false) => "held_in_place",
        };
        let lives = spawned
            .and_then(|s| s.num("local_life"))
            .zip(done.and_then(|d| d.num("local_life")))
            .map(|(a, b)| b - a + 1.0);
        let kills_deaths = spawned.zip(done).map(|(s, d)| {
            json!({
                "kills": d.num("kills").unwrap_or(0.0) - s.num("kills").unwrap_or(0.0),
                "deaths": d.num("deaths").unwrap_or(0.0) - s.num("deaths").unwrap_or(0.0),
            })
        });

        let landed = spawn.as_ref().is_some_and(|s| s["refused"] == false);
        asserts.check(
            &format!("{phase}.force_spawn_landed"),
            landed,
            spawn.clone().unwrap_or(Value::Null),
        );
        asserts.check(
            &format!("{phase}.simulation_advanced"),
            tick_delta.is_some_and(|d| d >= f64::from(ticks) * 0.9),
            json!({ "ticks": tick_delta, "declared": ticks }),
        );
        asserts.check(
            &format!("{phase}.others_alive"),
            done.and_then(|d| d.num("alive")).is_some_and(|a| a >= 2.0),
            json!({ "alive_at_end": done.and_then(|d| d.num("alive")) }),
        );
        asserts.check(
            &format!("{phase}.input_applied"),
            input_applied,
            json!({
                "applied_cmds": applied_cmds,
                "moving_cmds": moving_cmds,
                "scene_commands_move": commands_move,
                "died": died,
            }),
        );
        asserts.check(
            &format!("{phase}.movement_observed"),
            moved || died,
            json!({
                "outcome": outcome,
                "path_units": path,
                "net_displacement_units": travel,
                "died": died,
            }),
        );

        scene["observed"] = json!({
            "spawn": spawn,
            "weapon": weapon_used,
            "at_spawned": spawned.map(facts),
            "at_inputs_done": done.map(facts),
            "ticks": tick_delta,
            "travel_units": travel,
            "path_units": path,
            "applied_cmds": applied_cmds,
            "moving_cmds": moving_cmds,
            "outcome": outcome,
            "died": died,
            "lives": lives,
            "kills_deaths_in_match": kills_deaths,
        });
        observed_scenes.push(scene);
    }
    manifest["scenes"] = observed_scenes.into();

    let players = f64::from(SCENARIO.players);
    let clients_at = |label: &str| mark(marks, label).and_then(|m| m.num("clients"));
    let a_clients = clients_at("a.populate.end");
    let b_clients = clients_at("b.populate.end");
    manifest["bots"]["actual_players_a"] = a_clients.into();
    manifest["bots"]["actual_players_b"] = b_clients.into();

    asserts.check(
        "a.map_loaded",
        mark(marks, "a.cold_load.end").is_some(),
        "a.cold_load.end mark",
    );
    asserts.check(
        "a.gsc_installed",
        script.a.installed.is_some(),
        script.a.to_json(),
    );
    asserts.check(
        "a.players",
        a_clients.is_some_and(|c| c >= players),
        json!({ "clients": a_clients, "target": players }),
    );
    asserts.check(
        "disconnect.requested",
        disconnect.is_some(),
        "lifecycle disconnect_requested",
    );
    asserts.check(
        "disconnect.session_revoked_after_request",
        revoked.is_some(),
        boundary(revoked).unwrap_or(Value::Null),
    );
    asserts.check(
        "disconnect.menu_interactive_after_revoke",
        menu.zip(revoked).is_some_and(|(m, r)| m.ns() >= r.ns()),
        boundary(menu).unwrap_or(Value::Null),
    );
    asserts.check(
        "disconnect.old_runtime_teardown_complete",
        teardown.is_some(),
        boundary(teardown).unwrap_or(Value::Null),
    );
    asserts.check(
        "b.map_loaded",
        mark(marks, "b.load.end").is_some(),
        "b.load.end mark",
    );
    asserts.check(
        "b.gsc_installed",
        script.b.installed.is_some(),
        script.b.to_json(),
    );
    asserts.check(
        "b.players",
        b_clients.is_some_and(|c| c >= players),
        json!({ "clients": b_clients, "target": players }),
    );
    asserts.check(
        "gsc.no_execution_fault",
        script.execution_fault.is_none(),
        json!(script.execution_fault),
    );
    asserts.check("quit.requested", quit.is_some(), "lifecycle quit_requested");
    asserts.check(
        "quit.process_exited_by_itself",
        exited_clean && quit.is_some(),
        manifest["process"].clone(),
    );

    let pressure_ticks = mark(marks, "a.audio_pressure.begin")
        .and_then(|m| m.num("tick"))
        .zip(mark(marks, "a.audio_pressure.end").and_then(|m| m.num("tick")))
        .map(|(before, after)| after - before);
    asserts.check(
        "audio.pressure.schedule_advanced",
        pressure_ticks.is_some_and(|ticks| ticks >= 4.0),
        json!({ "ticks": pressure_ticks }),
    );
    let mut captures = serde_json::Map::new();
    for capture in phases.iter().filter_map(|p| p.capture) {
        let png = child
            .join("screenshots/approved")
            .join(format!("{capture}.png"));
        let png_to = run_dir.join(format!("{capture}.png"));
        let dump = find_dump(&child.join("dumps"), capture);
        let dump_to = run_dir.join(format!("{capture}.dump.txt"));
        let png_ok = png.is_file() && std::fs::rename(&png, &png_to).is_ok();
        let dump_ok = dump.is_some_and(|d| std::fs::rename(d, &dump_to).is_ok());
        asserts.check(
            &format!("capture.{capture}"),
            png_ok,
            png_to.display().to_string(),
        );
        let lifetime_text = std::fs::read_to_string(&dump_to).unwrap_or(String::new());
        let lifetimes: BTreeMap<_, _> = lifetime_text
            .lines()
            .filter_map(|line| line.split_once(" = "))
            .filter(|(key, _)| {
                matches!(
                    *key,
                    "occupied_slots"
                        | "event_holds"
                        | "projectile_payloads"
                        | "item_payloads"
                        | "mover_payloads"
                        | "script_objects"
                        | "script_defined_entities"
                        | "entity_consistency"
                        | "retirement_serial"
                        | "retired_resources"
                        | "scope_resources_live"
                        | "remote_tree_bindings"
                        | "remote_tree_storage_bytes"
                )
            })
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        asserts.check(
            &format!("lifetime.{capture}.consistent"),
            lifetimes
                .get("entity_consistency")
                .is_some_and(|value| value == "Ok(())"),
            json!(lifetimes),
        );
        if capture == "02_after_disconnect" {
            for key in [
                "occupied_slots",
                "event_holds",
                "projectile_payloads",
                "item_payloads",
                "mover_payloads",
                "script_objects",
                "remote_tree_bindings",
                "scope_resources_live",
            ] {
                asserts.check(
                    &format!("lifetime.teardown.{key}"),
                    lifetimes.get(key).is_some_and(|value| value == "0"),
                    json!(lifetimes.get(key)),
                );
            }
        }
        let index_upload = lifetime_text
            .lines()
            .find_map(|line| line.strip_prefix("smodel_index_upload "))
            .and_then(|line| serde_json::from_str::<Value>(line).ok());
        let pressure_refusals = lifetime_text
            .lines()
            .find_map(|line| line.strip_prefix("pressure_refusals = "))
            .and_then(|value| value.parse::<u64>().ok());
        if matches!(capture, "01_overgrown_gameplay" | "03_second_map_gameplay") {
            asserts.check(
                &format!("gpu.{capture}.index_owner"),
                index_upload.as_ref().is_some_and(|upload| {
                    upload["scene_owner"]
                        .as_u64()
                        .is_some_and(|owner| owner != 0)
                        && upload["scene_owner"] == upload["uploaded_owner"]
                        && upload["revision"]
                            .as_u64()
                            .is_some_and(|revision| revision > 0)
                        && upload["words"].as_u64().is_some_and(|words| words > 0)
                }),
                json!(index_upload),
            );
        }
        captures.insert(
            capture.to_owned(),
            json!({
                "screenshot": png_ok.then(|| png_to.display().to_string()),
                "dump": dump_ok.then(|| dump_to.display().to_string()),
                "lifetimes": lifetimes,
                "index_upload": index_upload,
                "pressure_refusals": pressure_refusals,
                "scope_rows": lifetime_text.lines().filter(|line| line.starts_with("resource = ")).collect::<Vec<_>>(),
            }),
        );
    }

    let first_owner = captures["01_overgrown_gameplay"]["index_upload"]["scene_owner"].as_u64();
    let second_owner = captures["03_second_map_gameplay"]["index_upload"]["scene_owner"].as_u64();
    asserts.check(
        "gpu.map_change.replaces_index_owner",
        first_owner.zip(second_owner).is_some_and(|(a, b)| a != b),
        json!({ "a": first_owner, "b": second_owner }),
    );
    let before_pressure = captures["01c_after_round_restart"]["pressure_refusals"].as_u64();
    let after_pressure = captures["01d_audio_pressure"]["pressure_refusals"].as_u64();
    asserts.check(
        "audio.pressure.explicit_refusal",
        before_pressure
            .zip(after_pressure)
            .is_some_and(|(a, b)| b > a),
        json!({ "before": before_pressure, "after": after_pressure }),
    );

    manifest["artifacts"] = json!({
        "captures": captures,
        "log": log_path.display().to_string(),
        "perf_run": perf_run(&child.join("runs")).map(|p| p.display().to_string()),
        "child_stdout": run_dir.join("child_stdout.txt").display().to_string(),
        "child_stderr": run_dir.join("child_stderr.txt").display().to_string(),
    });
    manifest["log_outside_phases"] = unphased.to_json();
    manifest["gsc"] = script.to_json(&outcome.script);

    let passed = asserts.all_passed() && exited_clean;
    if !passed && let Some(failure) = script.failure(&outcome.script) {
        manifest["failure"] = failure.into();
    }
    manifest["assertions"] = asserts.0.into();
    manifest["result"] = match (&outcome.end, passed) {
        (_, true) => "passed",
        (End::Timeout { .. }, _) => "failed/timeout",
        _ => "failed",
    }
    .into();
    passed
}

fn find_dump(dir: &Path, capture: &str) -> Option<PathBuf> {
    let suffix = format!("-{capture}.txt");
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().ends_with(&suffix))
        })
}

fn perf_run(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.is_dir())
}
