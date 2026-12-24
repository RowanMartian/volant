//! What the command bar offers as you type, and the words tabs and addresses
//! are shown with.

use crate::os::Browser;
use volant_core::tabs::TabId;
use volant_core::{fuzzy, omnibox};

pub const MAX_ROWS: usize = 7;

#[derive(Clone, Debug)]
pub enum Sugg {
    Go(String),
    Search(String),
    Page { url: String, title: String },
    Tab { id: TabId, url: String, title: String },
}

/// What to offer for `typed`; `full` is what the field shows, with the address
/// it completed itself.
pub fn suggestions(b: &Browser, typed: &str, full: &str) -> Vec<Sugg> {
    let (typed, full) = (typed.trim().to_string(), full.trim().to_string());
    let now = volant_core::now();
    let mut out: Vec<Sugg> = Vec::new();
    if typed.is_empty() {
        // Nothing typed: your most-visited places.
        for (_, url, title) in b.history.top_sites(5, now) {
            out.push(Sugg::Page { url, title });
        }
        return out;
    }
    let primary_url = omnibox::as_url(&full);
    match &primary_url {
        Some(u) => out.push(Sugg::Go(u.clone())),
        None => out.push(Sugg::Search(typed.clone())),
    }
    let q = fuzzy::fold(&typed);
    let words: Vec<&str> = q.split_whitespace().collect();
    let mut tab_hits: Vec<(u32, &volant_core::tabs::Tab)> = b
        .tabs
        .list
        .iter()
        .filter(|t| Some(t.id) != b.tabs.active)
        .filter_map(|t| fuzzy::score(&words, &fuzzy::fold(&omnibox::display(&t.url)), &fuzzy::fold(&t.title)).map(|s| (s, t)))
        .collect();
    tab_hits.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, t) in tab_hits.into_iter().take(2) {
        out.push(Sugg::Tab { id: t.id, url: t.url.clone(), title: t.title.clone() });
    }
    let skip = |u: &str, out: &[Sugg]| {
        out.iter().any(|s| match s {
            Sugg::Go(x) | Sugg::Page { url: x, .. } | Sugg::Tab { url: x, .. } => x.trim_end_matches('/') == u.trim_end_matches('/'),
            _ => false,
        })
    };
    // Bookmarks are few, and chosen: the best two come before the history.
    for m in b.bookmarks.query(&typed, 2) {
        if !skip(&m.url, &out) {
            out.push(Sugg::Page { url: m.url.clone(), title: m.title.clone() });
        }
    }
    for p in b.history.query(&typed, 10, now) {
        if out.len() >= MAX_ROWS - 1 {
            break;
        }
        if !skip(&p.url, &out) {
            out.push(Sugg::Page { url: p.url.clone(), title: p.title.clone() });
        }
    }
    if primary_url.is_some() && out.len() < MAX_ROWS {
        out.push(Sugg::Search(typed));
    }
    out
}

/// Looks up the server of the suggestion at the top: it's probably where this
/// is going. Only for places in the history (`completed`: the field filled in an
/// address from it): one that's just being typed stays on this computer.
pub fn look_ahead(b: &Browser, top: Option<&Sugg>, completed: bool) {
    match top {
        _ if !b.settings.canard => {}
        Some(Sugg::Page { url, .. }) => canard::ahead::look_up(url),
        Some(Sugg::Go(url)) if completed || b.history.get(url).is_some() => canard::ahead::look_up(url),
        _ => {}
    }
}

/// The rest of the address `text` is the start of, as the history has it
/// (without `https://` or `www.`).
pub fn completion(b: &Browser, text: &str) -> Option<String> {
    let full = b.history.complete(text, volant_core::now())?;
    let low = text.to_ascii_lowercase();
    let low = low.strip_prefix("https://").or_else(|| low.strip_prefix("http://")).unwrap_or(&low);
    let low = low.strip_prefix("www.").unwrap_or(low);
    (full.len() > low.len()).then(|| full.get(low.len()..).map(String::from)).flatten()
}

pub fn tab_title(tab: &volant_core::tabs::Tab) -> String {
    if !tab.title.trim().is_empty() {
        return tab.title.trim().to_string();
    }
    match tab.url.as_str() {
        "volant://newtab" | "" => "New Tab".into(),
        u => omnibox::display(u),
    }
}

/// The mark beside the address.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Search,
    Secure,
    NotSecure,
    Page,
}

/// What the address pill says about the tab in front.
pub struct Address {
    pub text: String,
    pub mark: Mark,
    /// Nothing's there yet: the text is a hint.
    pub dim: bool,
    /// It's a web page.
    pub web: bool,
}

pub fn address(b: &Browser) -> Address {
    let tab = b.tabs.active_tab();
    let url = tab.map_or("", |t| t.url.as_str());
    if let Some(says) = b.says {
        return Address { text: says.into(), mark: Mark::Page, dim: false, web: url.starts_with("http") };
    }
    let host = || omnibox::host(url).to_string();
    let (text, mark, dim) = if url.is_empty() || url == "volant://newtab" {
        ("Search or enter an address".to_string(), Mark::Search, true)
    } else if omnibox::is_internal(url) {
        (tab.map(tab_title).unwrap_or_default(), Mark::Search, false)
    } else if let Some(q) = volant_core::search::query_of(url) {
        (q, Mark::Search, false)
    } else if url.starts_with("https://") {
        (host(), Mark::Secure, false)
    } else if url.starts_with("http://") {
        (format!("Not Secure — {}", host()), Mark::NotSecure, false)
    } else {
        (omnibox::display(url), Mark::Page, false)
    };
    Address { text, mark, dim, web: url.starts_with("http") }
}
