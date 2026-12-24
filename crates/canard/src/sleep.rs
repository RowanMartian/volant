//! Tabs that sleep without your noticing. A tab that's put to sleep gives all its
//! memory back; when you return it shows a picture of itself at once, and
//! behind it the page comes back where it was: the pages before it, how far it
//! was scrolled and what was typed into it, which the engine itself remembers
//! ([`volant_core::tabs::Kept`]), and its session storage, which this does.

use volant_core::json;

/// Run beside the page as it starts: notices writing in rich editors, which no
/// engine can bring back.
pub const WATCH_JS: &str = include_str!("../../../assets/canard/watch.js");

/// Asked beside the page before it's put to sleep; [`Said::read`] understands it.
pub const ASK_JS: &str = include_str!("../../../assets/canard/ask.js");

/// More session storage than this isn't kept.
const MOST_STORAGE: usize = 1 << 20;

/// What a page says about itself.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Said {
    /// It's playing, or holds something that couldn't be brought back.
    pub busy: bool,
    pub scroll: u32,
    pub origin: String,
    /// Its session storage, as a JavaScript list of pairs.
    pub storage: String,
}

impl Said {
    /// `None` if there was no answer (or not one of ours).
    pub fn read(answer: &str) -> Option<Said> {
        let mut parts = answer.splitn(4, '\n');
        let busy = match parts.next()? {
            "busy" => true,
            "free" => false,
            _ => return None,
        };
        let scroll = parts.next()?.parse().ok()?;
        let (origin, storage) = (parts.next()?.to_string(), parts.next()?.to_string());
        let storage = if storage.len() > MOST_STORAGE || storage == "[]" { String::new() } else { storage };
        Some(Said { busy, scroll, origin, storage })
    }
}

/// Run beside a page as it wakes, before its own scripts: puts its session
/// storage back.
pub fn storage_js(origin: &str, storage: &str) -> String {
    format!("if (location.origin === {} && !sessionStorage.length) try {{ for (const [k, v] of {storage}) sessionStorage.setItem(k, v); }} catch {{}}", json::string(origin))
}

/// Whether a waking page looks like its picture again: `true` once it's drawn
/// something and is `scroll` down (or has no more to load).
pub fn ready_js(scroll: u32) -> String {
    format!(
        "String(performance.getEntriesByName('first-contentful-paint').length > 0 && document.readyState !== 'loading' && (document.readyState === 'complete' || Math.abs(scrollY - {scroll}) < 4))"
    )
}

/// How long a picture may stand in for its page.
pub const PICTURE_SECS: f64 = 4.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_pages_say() {
        let s = Said::read("free\n1500\nhttps://a.example\n[[\"k\",\"a\\nb\"]]").unwrap();
        assert_eq!(s, Said { busy: false, scroll: 1500, origin: "https://a.example".into(), storage: "[[\"k\",\"a\\nb\"]]".into() });
        assert!(Said::read("busy\n0\nnull\n[]").unwrap().busy);
        for bad in ["", "free", "free\nx\n\n", "undefined", "maybe\n0\n\n[]"] {
            assert_eq!(Said::read(bad), None, "{bad:?}");
        }
        assert_eq!(Said::read(&format!("free\n0\no\n{}", "x".repeat(MOST_STORAGE + 1))).unwrap().storage, "");
    }

    #[test]
    fn storage_goes_back_only_where_it_came_from() {
        let js = storage_js("https://a.example", "[[\"k\",\"v\"]]");
        assert!(js.contains("location.origin === \"https://a.example\"") && js.contains("of [[\"k\",\"v\"]])"));
    }
}
