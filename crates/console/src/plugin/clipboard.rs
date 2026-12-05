use bevy_ecs::prelude::Resource;

#[derive(Default, Resource)]
pub struct NativeClipboard(Option<arboard::Clipboard>);

impl NativeClipboard {
    fn open(&mut self) -> Result<&mut arboard::Clipboard, arboard::Error> {
        if self.0.is_none() {
            self.0 = Some(arboard::Clipboard::new()?);
        }
        Ok(self.0.as_mut().expect("clipboard owner"))
    }

    pub fn get_text(&mut self) -> Result<String, arboard::Error> {
        self.open()?.get_text()
    }

    pub fn set_text(&mut self, text: &str) -> Result<(), arboard::Error> {
        self.open()?.set_text(text)
    }
}
