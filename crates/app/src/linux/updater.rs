//! On Linux, updates come the way the rest of the system's do: from wherever
//! Volant was installed. There's nothing to check or install here.

use super::Browser;

/// The settings page hides its update row.
pub fn state_word(_: &Browser) -> &'static str {
    "system"
}
pub fn check(_: &mut Browser, _asked: bool) {}
pub fn install(_: &mut Browser) {}
