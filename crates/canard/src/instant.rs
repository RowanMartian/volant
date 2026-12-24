//! Pages that are there when you press Return. While you type an address, if
//! it's all but certain where you're going ([`volant_core::history::History::sure`]),
//! the page loads out of sight; Return only has to show it. It makes no sound,
//! asks for nothing and isn't in your history until then.
//!
//! This is the rule for which pages, so it never does more than save time:
//! one at a time, only places you go often, never an address that could do
//! something by being opened, and not again for one that keeps being a wrong guess.

use std::collections::HashMap;

/// After this long unused, a page made ahead is let go.
pub const KEEP_SECS: f64 = 30.0;

/// Wrong guesses in a row before a page isn't guessed again (until it's opened).
const MOST_WASTED: u32 = 3;

/// Words in an address that opening it might act on.
const ACTS: &[&str] = &[
    "logout", "logoff", "signout", "signoff", "log-out", "sign-out", "log_out", "sign_out", "delete", "remove", "unsubscribe", "cancel", "confirm", "checkout",
    "purchase", "download", "install", "verify", "activate", "disconnect",
];

/// Whether opening `url` twice would be the same as opening it once: a plain
/// address, with nothing in it that sounds like it does something.
pub fn harmless(url: &str) -> bool {
    let low = url.to_ascii_lowercase();
    (low.starts_with("https://") || low.starts_with("http://")) && !low.contains(['?', '@']) && !ACTS.iter().any(|w| low.contains(w))
}

/// Remembers how guesses went.
#[derive(Default)]
pub struct Judge {
    wasted: HashMap<String, u32>,
}

impl Judge {
    pub fn may(&self, url: &str) -> bool {
        harmless(url) && self.wasted.get(url).copied().unwrap_or(0) < MOST_WASTED
    }

    pub fn went(&mut self, url: &str, right: bool) {
        if right {
            self.wasted.remove(url);
        } else {
            *self.wasted.entry(url.to_string()).or_default() += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_harmless_addresses() {
        for yes in ["https://github.com/", "https://news.example/world", "http://localhost:3000/"] {
            assert!(harmless(yes), "{yes}");
        }
        for no in ["https://a.example/?q=1", "https://a.example/account/Logout", "https://a.example/sign-out", "volant://settings", "file:///etc", "https://u:p@a.example/", "https://a.example/unsubscribe/7"] {
            assert!(!harmless(no), "{no}");
        }
    }

    #[test]
    fn learns_from_wrong_guesses() {
        let (mut j, u) = (Judge::default(), "https://a.example/");
        for _ in 0..MOST_WASTED {
            assert!(j.may(u));
            j.went(u, false);
        }
        assert!(!j.may(u) && j.may("https://b.example/"));
        j.went(u, true);
        assert!(j.may(u), "opened after all");
    }
}
