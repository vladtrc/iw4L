#[macro_export]
macro_rules! forward_iw5_sound {
    () => {
        asset_audio::forward_zone_sound_common!(ext_iw5_fastfile, (native, $crate::sound::Iw5SoundCapture));
        asset_audio::forward_zone_sound_methods!(ext_iw5_fastfile, (native, $crate::sound::Iw5SoundCapture);
            capture_snd_curve(s: &ext_iw5_fastfile::ZoneStream<'_>, header: ext_iw5_fastfile::Ptr),
        );
    };
}

pub use crate::forward_iw5_sound;
