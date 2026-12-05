#[derive(Default)]
pub struct StartupCommands {
    pub lines: Vec<String>,
}

#[derive(Default)]
pub struct PendingConsoleLines(pub Vec<String>);
