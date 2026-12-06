use std::sync::atomic::{AtomicBool, Ordering};

static EXIT_REQUESTED: AtomicBool = AtomicBool::new(false);

pub(crate) fn install() {
    #[cfg(any(all(unix, not(target_os = "horizon")), windows))]
    {
        static INSTALL: std::sync::Once = std::sync::Once::new();
        INSTALL.call_once(|| {
            if let Err(error) = ctrlc::try_set_handler(|| {
                if EXIT_REQUESTED.swap(true, Ordering::SeqCst) {
                    diag::error!(Launch, "second interrupt; skipping graceful shutdown");
                    std::process::exit(130);
                }
            }) {
                diag::warn!(
                    Launch,
                    "failed to install terminal interrupt handler: {error}"
                );
            }
        });
    }
}

pub(crate) fn requested() -> bool {
    EXIT_REQUESTED.load(Ordering::Relaxed)
}
