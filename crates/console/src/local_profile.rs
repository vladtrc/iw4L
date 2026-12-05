use std::{fs, path::PathBuf};

use bevy_ecs::prelude::*;
use sim::LocalPlayerProfile;
use tracing::warn;

#[derive(Default)]
pub(crate) struct ProfilePersistence {
    path: Option<PathBuf>,
    saved: LocalPlayerProfile,
}

impl ProfilePersistence {
    pub(crate) fn load(&mut self, world: &mut World) {
        if world.get_resource::<frame::RuntimeRole>() != Some(&frame::RuntimeRole::Listen) {
            return;
        }
        let path = std::env::var_os("IW4L_PROFILE_PATH")
            .map(PathBuf::from)
            .or_else(|| {
                world
                    .get_resource::<ui::LaunchIdentity>()
                    .and_then(|identity| crate::user_settings::settings_path(&identity.artifacts))
                    .map(|path| path.with_file_name("profile.cfg"))
            });
        let Some(mut profile) = world.get_resource_mut::<frame::FrameValue<LocalPlayerProfile>>() else {
            return;
        };
        if let Some(path) = path {
            match fs::read_to_string(&path) {
                Ok(source) => match parse(&source) {
                    Ok(loaded) => profile.value = loaded,
                    Err(error) => warn!("could not parse {}: {error}", path.display()),
                },
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => warn!("could not read {}: {error}", path.display()),
            }
            self.path = Some(path);
        } else {
            warn!("no HOME or XDG_CONFIG_HOME; local player profile is session-only");
        }
        self.saved = profile.value;
        if let Some(mut authority) = world.get_resource_mut::<net::AuthorityWorld>() {
            authority.0.set_local_player_profile(self.saved);
        }
    }
}

impl ProfilePersistence {
    pub(crate) fn save(&mut self, world: &mut World) {
        if world.get_resource::<frame::RuntimeRole>() != Some(&frame::RuntimeRole::Listen) {
            return;
        }
        let current = world
            .get_resource::<net::AuthorityWorld>()
            .map(|authority| authority.0.local_player_profile());
        let Some(mut profile) = world.get_resource_mut::<frame::FrameValue<LocalPlayerProfile>>() else {
            return;
        };
        if let Some(current) = current {
            if profile.value != current {
                profile.value = current;
            }
        }
        if profile.value == self.saved {
            return;
        }
        let Some(path) = self.path.as_ref() else {
            return;
        };
        match write_profile(path, &profile.value) {
            Ok(()) => self.saved = profile.value,
            Err(error) => warn!("could not save {}: {error}", path.display()),
        }
    }
}

fn parse(source: &str) -> Result<LocalPlayerProfile, String> {
    let mut profile = LocalPlayerProfile::default();
    for line in source.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, value) = line
            .split_once('=')
            .ok_or_else(|| "expected a profile field=value line".to_owned())?;
        if name.trim().eq_ignore_ascii_case("intel_found") {
            profile.intel_found = value
                .trim()
                .parse::<u64>()
                .map_err(|_| "invalid intel bitset".to_owned())?;
            continue;
        }
        let value = value
            .trim()
            .parse::<i32>()
            .map_err(|_| format!("invalid integer for {}", name.trim()))?;
        if LocalPlayerProfile::FIELDS
            .iter()
            .any(|field| name.trim().eq_ignore_ascii_case(field))
            && u8::try_from(value).is_err()
        {
            return Err(format!("invalid byte for {}", name.trim()));
        }
        if !profile.set_int(name.trim(), value) {
            return Err(format!("unknown profile field {}", name.trim()));
        }
    }
    Ok(profile)
}

fn serialize(profile: &LocalPlayerProfile) -> String {
    let mut source = String::from("# iw4l local player profile v1\n");
    for name in LocalPlayerProfile::ALL_FIELDS {
        source.push_str(&format!("{name}={}\n", profile.get_int(name).unwrap()));
    }
    source.push_str(&format!("intel_found={}\n", profile.intel_found));
    source
}

fn write_profile(path: &std::path::Path, profile: &LocalPlayerProfile) -> std::io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("cfg.tmp");
    fs::write(&temporary, serialize(profile))?;
    fs::rename(temporary, path)
}
