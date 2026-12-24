//! Small movements of the window's own parts, done by Core Animation: Volant
//! says where things go, and the system moves them there. With them turned off,
//! here or in the system's settings, everything is just where it belongs.

use super::Browser;
use objc2_app_kit::NSWorkspace;
use std::cell::Cell;

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static CALM: Cell<bool> = const { Cell::new(false) };
}

/// Reads the settings, Volant's and the system's.
pub fn refresh(b: &Browser) {
    let calm = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
    CALM.with(|c| c.set(calm));
    ON.with(|o| o.set(b.settings.motion && !calm));
}

/// Whether the system asks for things not to move.
pub fn calm() -> bool {
    CALM.with(|c| c.get())
}

pub fn on() -> bool {
    ON.with(|o| o.get())
}
