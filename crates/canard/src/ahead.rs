//! Looks addresses up ahead of time. While you type, the page at the top of the
//! suggestions is probably where you're going; finding its server is the first
//! thing the engine will need, and the system remembers the answer for it.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long an answer is assumed to stay in the system's memory.
const FRESH: Duration = Duration::from_secs(60);

static ASKED: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);

/// The host to look up for `url`, unless it was just asked for.
fn wanted(asked: &mut HashMap<String, Instant>, url: &str, now: Instant) -> Option<String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return None;
    }
    let host = volant_core::http::Url::parse(url)?.host.to_ascii_lowercase();
    // A name, not an address or this computer.
    if !host.contains('.') || host.starts_with('[') || host.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
        return None;
    }
    asked.retain(|_, t| now.duration_since(*t) < FRESH);
    if asked.contains_key(&host) {
        return None;
    }
    asked.insert(host.clone(), now);
    Some(host)
}

/// Finds the server of the page at `url`, on a thread of its own. Only for
/// pages the person has been to (what they type alone shouldn't leave the
/// computer before they press Return).
pub fn look_up(url: &str) {
    // Behind a proxy, the proxy does the looking up.
    if ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"].iter().any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty())) {
        return;
    }
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    let Some(host) = wanted(asked.get_or_insert_with(HashMap::new), url, Instant::now()) else { return };
    drop(asked);
    let _ = std::thread::Builder::new().name("canard-ahead".into()).stack_size(256 << 10).spawn(move || {
        let _ = std::net::ToSocketAddrs::to_socket_addrs(&(host.as_str(), 443));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_once_for_names_only() {
        let mut a = HashMap::new();
        let t = Instant::now();
        assert_eq!(wanted(&mut a, "https://News.Example/x", t).as_deref(), Some("news.example"));
        assert_eq!(wanted(&mut a, "https://news.example/y", t), None);
        assert_eq!(wanted(&mut a, "https://news.example/y", t + FRESH).as_deref(), Some("news.example"));
        for no in ["volant://newtab", "http://localhost:8000/", "http://127.0.0.1/", "file:///etc/hosts", "https://"] {
            assert_eq!(wanted(&mut a, no, t), None, "{no}");
        }
    }
}
