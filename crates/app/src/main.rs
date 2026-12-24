//! Volant: a featherweight web browser for macOS and Linux.
//!
//! The window, sidebar, command bar and menus are the system's own: AppKit on
//! macOS (driven through the Objective-C runtime), GTK on Linux. Pages render in
//! the engine that comes with the system, WebKit or WebKitGTK, with Canard
//! riding on top (see the `canard` crate). Nothing is bundled.
//!
//! `os` is the shell for the system this is built for. Both shells have the same
//! state (`Browser`) and the same names for what they do, so what's in `shared`
//! works with either.

#[cfg(target_os = "macos")]
#[path = "mac/mod.rs"]
mod os;
#[cfg(target_os = "linux")]
#[path = "linux/mod.rs"]
mod os;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod shared;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const COMMIT: Option<&str> = option_env!("VOLANT_COMMIT");

/// When the process started, for measuring how long launch takes.
pub static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn main() {
    STARTED.get_or_init(std::time::Instant::now);
    os::run();
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn main() {
    eprintln!("Volant runs on macOS and Linux.");
    std::process::exit(1);
}
