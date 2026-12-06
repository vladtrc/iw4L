use crate::{ConsoleLine, ConsoleSettings, ConsoleState};

pub(crate) struct ConsoleEcho<'a> {
    pub(crate) console: &'a mut ConsoleState,
    pub(crate) settings: &'a ConsoleSettings,
    pub(crate) line: &'a mut ConsoleLine,
}

impl<'a> ConsoleEcho<'a> {
    pub(crate) fn new(
        console: &'a mut ConsoleState,
        settings: &'a ConsoleSettings,
        line: &'a mut ConsoleLine,
    ) -> Self {
        Self {
            console,
            settings,
            line,
        }
    }

    pub(crate) fn write(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        diag::info!(Console, "{msg}");
        self.line.0 = msg.clone();
        self.console.echo(msg, self.settings.log_capacity);
    }
}
