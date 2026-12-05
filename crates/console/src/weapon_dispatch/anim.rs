use assets::{PreparedWeapons, PreparedXAnims};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use render_anim::SessionViewmodel;

use super::{CompletionSlot, LiveListCompleter, resolve_give_id};
use crate::feature_dispatch::ConsoleEcho;
use crate::{ArgCompleter, CommandSpec, ConsoleRegistry, StaticCompleter};

const USAGE: &str = "anim play <weapon> <animation> — play a donor clip on the held viewmodel";

pub(super) fn register(registry: &mut ConsoleRegistry, completions: &CompletionSlot) {
    if registry.resolve("anim").is_none() {
        registry.register(
            CommandSpec::new("anim")
                .usage(USAGE)
                .arg(StaticCompleter::new(["play"]))
                .arg(LiveListCompleter(completions.clone(), |value| &value.give))
                .arg(ClipCompleter(completions.clone())),
        );
    }
}

struct DonorClip<'a> {
    name: &'a str,
    slot: usize,
    index: usize,
}

fn donor_clips<'a>(
    weapons: &PreparedWeapons,
    animations: &'a PreparedXAnims,
    donor: &str,
) -> Result<Vec<DonorClip<'a>>, String> {
    let registry = weapons.registry();
    let id = resolve_give_id(registry, donor, &[])?;
    let mut clips = Vec::new();
    for slots in [
        registry.sz_xanim_edges_of(id),
        registry.sz_xanim_right_edges_of(id),
        registry.sz_xanim_left_edges_of(id),
    ]
    .into_iter()
    .flatten()
    {
        for (slot, edge) in slots.iter().enumerate() {
            if let Some(index) = edge.bound_index()
                && let Some(name) = animations.0.name_at(index)
            {
                clips.push(DonorClip { name, slot, index });
            }
        }
    }
    clips.sort_by_key(|clip| clip.name);
    clips.dedup_by_key(|clip| clip.name);
    Ok(clips)
}

struct ClipCompleter(CompletionSlot);

impl ArgCompleter for ClipCompleter {
    fn complete(&self, _prefix: &str) -> Vec<String> {
        Vec::new()
    }

    fn complete_with_context(&self, prefix: &str, args: &[&str]) -> Vec<String> {
        let ["play", donor] = args else {
            return Vec::new();
        };
        self.0.read(|value| {
            let Some((weapons, animations)) = value.and_then(|v| v.animation_catalog.as_ref())
            else {
                return Vec::new();
            };
            let Ok(clips) = donor_clips(weapons, animations, donor) else {
                return Vec::new();
            };
            StaticCompleter::new(clips.iter().map(|clip| clip.name)).complete(prefix)
        })
    }
}

pub(crate) fn route(
    mut commands: crate::ConsoleCommandReader,
    mut output: ConsoleEcho,
    weapons: Option<Res<frame::FrameValue<PreparedWeapons>>>,
    animations: Option<Res<frame::FrameValue<assets::PreparedModelContent>>>,
    mut viewmodel: Option<ResMut<SessionViewmodel>>,
) {
    for command in commands.read().filter(|cmd| cmd.name == "anim") {
        let [action, donor, rest @ ..] = command.args.as_slice() else {
            output.write(USAGE);
            continue;
        };
        if action != "play" || rest.len() > 1 {
            output.write(USAGE);
            continue;
        }
        let (Some(weapons), Some(animations)) = (
            weapons.as_deref(),
            animations.as_deref().map(|state| &state.animations),
        ) else {
            output.write("anim: weapon animations are not loaded");
            continue;
        };
        let clips = match donor_clips(weapons, animations, donor) {
            Ok(clips) if clips.is_empty() => {
                output.write(format!("anim: no clips for {donor}"));
                continue;
            }
            Ok(clips) => clips,
            Err(error) => {
                output.write(format!("anim: {error}"));
                continue;
            }
        };
        let Some(name) = rest.first() else {
            let names: Vec<_> = clips.iter().map(|clip| clip.name).collect();
            output.write(format!("{donor}: {}", names.join(" ")));
            continue;
        };
        let Some(found) = clips
            .iter()
            .find(|clip| clip.name.eq_ignore_ascii_case(name))
        else {
            output.write(format!(
                "anim: unknown clip '{name}' for {donor}. Use 'anim play {donor}' to list clips"
            ));
            continue;
        };
        let Some(clip) = animations.0.clip_at(found.index) else {
            output.write(format!("anim: could not load {}", found.name));
            continue;
        };
        match viewmodel
            .as_deref_mut()
            .ok_or("no held viewmodel")
            .and_then(|view| view.play_animation(found.slot, clip))
        {
            Ok(()) => output.write(format!("anim: playing {} from {donor}", found.name)),
            Err(error) => output.write(format!("anim: {error}")),
        }
    }
}
