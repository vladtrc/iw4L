//! Plain-Rust theater domain state owned by the composition root.
use crate::browser::Browser;
use crate::editor::{EditorState, EditorView, PreviewCaptureRuntime};
use crate::navigation::Navigation;

#[derive(Default)]
pub struct TheaterState {
    pub(crate) editor: EditorState,
    pub(crate) view: EditorView,
    pub(crate) browser: Browser,
    pub(crate) navigation: Navigation,
    pub(crate) command_cursor: frame::JournalCursor,
    pub preview_capture: PreviewCaptureRuntime,
}

impl TheaterState {
    pub fn enter_absent_scope(
        &mut self,
        frame: &mut frame::FrameState,
        scene: &mut render_frontend::scene::RenderSceneState,
        replay: &mut replay::ReplayState,
    ) {
        crate::editor::release_editor(self, frame, scene, replay);
    }
}
