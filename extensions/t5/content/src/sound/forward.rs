#[macro_export]
macro_rules! forward_t5_sound {
    () => {
        asset_audio::forward_zone_sound_common!(ext_t5_fastfile, (native, $crate::sound::T5SoundCapture));
        asset_audio::forward_zone_sound_methods!(ext_t5_fastfile, (native, $crate::sound::T5SoundCapture);
            capture_snd_curves(s: &ext_t5_fastfile::ZoneStream<'_>, rows: ext_t5_fastfile::Ptr, count: usize),
            capture_snd_groups(s: &ext_t5_fastfile::ZoneStream<'_>, rows: ext_t5_fastfile::Ptr, count: usize),
        );
    };
}

pub use crate::forward_t5_sound;
