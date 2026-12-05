// Winit requires the actual process main thread; a libtest worker thread is not
// a valid window lifecycle test on all host platforms.
fn main() {
    if std::env::var_os("IW4L_NATIVE_WINDOW_SMOKE").is_none() {
        println!("native window smoke: skipped (set IW4L_NATIVE_WINDOW_SMOKE=1 with a display)");
        return;
    }
    bootstrap::smoke_native_window();
    println!("native window smoke: presented four frames and shut down");
}
