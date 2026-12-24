//! Canard: Volant's engine, built on the one the operating system ships.
//!
//! Drawing pages and running their scripts is left to WebKit on macOS and
//! WebKitGTK on Linux: fast, complete, kept secure by the system, and able to
//! use its video decoders. Canard is what makes that engine better:
//!
//! * **Less to load.** [`shield`] turns uBlock Origin's filters into the
//!   engine's own content rules, written so that matching them costs each
//!   request as little as possible, and picks what each site needs besides.
//!   Players, maps and posts from other sites wait until you press them ([`embeds`]).
//! * **Links that only link.** Addresses lose the parts that track who followed
//!   them ([`links`]).
//! * **Sooner to start.** [`ahead`] looks up the address you're about to open
//!   while you're still typing, and pages connect to the link you're pointing
//!   at before you click it. When it's all but certain where you're going, the
//!   page itself loads out of sight, and Return just shows it ([`instant`]).
//! * **Lighter with many tabs.** Pages stay within a memory limit ([`budget`]):
//!   the tabs you'd miss least go to sleep, and wake as you left them ([`sleep`]).
//! * **Passwords the system keeps.** Sign-in forms are noticed and filled in
//!   from the Keychain or the desktop's keyring, when you ask ([`logins`]).
//! * **Smoother pages.** Standard scheduling calls the engine has but keeps
//!   switched off are switched on ([`SWITCHES`]), and ones it lacks are added.
//!
//! Nothing here knows about a platform. Before a page loads, the app asks
//! [`page`] what that page gets, and applies the answer with the calls its
//! engine has. That is all a new platform needs: a web view that takes content
//! rules, scripts in two worlds, and optionally feature switches.
//!
//! What Canard doesn't do: change what a page is told about the browser, or
//! get in the way of a site's own checks.

pub mod ahead;
pub mod budget;
pub mod embeds;
pub mod instant;
pub mod links;
pub mod logins;
pub mod shield;
pub mod sleep;
pub mod ubo;

use volant_core::store::Settings;

/// Where a script runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum World {
    /// With the page's own scripts.
    Page,
    /// Beside them: same document, but its variables are out of the page's reach.
    Own,
}

/// A script to run as the document starts.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Script {
    pub source: String,
    pub world: World,
    /// In the page's frames too, not just the page.
    pub frames: bool,
}

/// Everything a page gets.
#[derive(Default, PartialEq, Eq, Debug)]
pub struct Page {
    pub scripts: Vec<Script>,
    /// Whether the content rules apply (not on trusted sites, or with blocking off).
    pub rules: bool,
    /// Whether embeds wait to be pressed: [`embeds::rules`] and [`embeds::script`].
    pub embeds: bool,
    /// Whether the page's scripts may run.
    pub javascript: bool,
}

/// The engine's own switches Canard sets: (name, on). They're WebKit's names; an
/// engine that doesn't know one is left as it is. `HiddenPage…` makes the
/// timers of a page you can't see run less and less often.
pub const SWITCHES: &[(&str, bool)] = &[("RequestIdleCallback", true), ("HiddenPageDOMTimerThrottlingAutoIncreases", true)];

/// The setting for the engine's switch called `name`, if Canard has one.
/// (WebKit calls the same switch `X` on Linux and `XEnabled` on macOS.)
pub fn switch(name: &str) -> Option<bool> {
    SWITCHES.iter().find(|(n, _)| *n == name.strip_suffix("Enabled").unwrap_or(name)).map(|(_, on)| *on)
}

const CONNECT_JS: &str = include_str!("../../../assets/canard/connect.js");
const UPGRADE_JS: &str = include_str!("../../../assets/canard/upgrade.js");

/// What the page at `host` gets (`""`: not a web page, like Volant's own).
pub fn page(s: &Settings, shield: &shield::Shield, host: &str) -> Page {
    let mut p = Page { javascript: true, ..Page::default() };
    if host.is_empty() {
        return p;
    }
    p.embeds = s.embeds;
    if s.clean_links {
        p.scripts.push(Script { source: links::script(), world: World::Own, frames: false });
    }
    p.scripts.push(Script { source: sleep::WATCH_JS.into(), world: World::Own, frames: false });
    if s.passwords {
        p.scripts.push(Script { source: logins::FORMS_JS.into(), world: World::Own, frames: false });
    }
    if s.canard {
        p.scripts.push(Script { source: UPGRADE_JS.into(), world: World::Page, frames: false });
        p.scripts.push(Script { source: CONNECT_JS.into(), world: World::Own, frames: false });
    }
    if shield.active(s, host) {
        p.rules = true;
        p.javascript = !s.ublock_noscript;
        p.scripts.extend(shield.scripts(s, host));
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_by_either_name() {
        assert_eq!(switch("RequestIdleCallback"), Some(true));
        assert_eq!(switch("RequestIdleCallbackEnabled"), Some(true));
        assert_eq!(switch("WebGPUEnabled"), None);
    }

    #[test]
    fn own_pages_are_left_alone() {
        let p = page(&Settings::default(), &shield::Shield::default(), "");
        assert_eq!(p, Page { javascript: true, ..Page::default() });
    }

    #[test]
    fn speedups_and_blocking_switch_separately() {
        let sh = shield::Shield::default();
        let mut s = Settings { ublock: true, canard: true, ..Settings::default() };
        let p = page(&s, &sh, "example.com");
        assert!(p.rules && p.embeds && p.javascript && p.scripts.len() == 5);
        s.canard = false;
        assert_eq!(page(&s, &sh, "example.com").scripts.len(), 3);
        s.passwords = false;
        s.clean_links = false;
        assert_eq!(page(&s, &sh, "example.com").scripts.len(), 1);
        s.ublock_noscript = true;
        assert!(!page(&s, &sh, "example.com").javascript);
        s.ublock = false;
        let p = page(&s, &sh, "example.com");
        assert!(!p.rules && p.javascript && p.scripts.len() == 1);
    }
}
