#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NothingToShow {
    KeepWatching,

    Abort,
}

pub fn end_killcam_if_nothing_to_show(archivetime: f32) -> NothingToShow {
    if archivetime <= 0.0 {
        NothingToShow::Abort
    } else {
        NothingToShow::KeepWatching
    }
}
