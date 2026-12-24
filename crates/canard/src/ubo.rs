//! Keeps the blocker matched to uBlock Origin's latest release.
//!
//! Each time the filter lists are refreshed, Volant asks jsDelivr which release
//! of uBlock Origin is the latest ([`latest`]). When that changes, the app
//! loads [`page`] in a hidden web view (nothing kept, no cookies). It imports
//! uBO's scriptlet modules and `assets/assets.json` straight from that release
//! and hands back text for [`Shield::answered`]:
//!
//! * every scriptlet with its aliases, helpers, world and trust requirement,
//!   saved as `scriptlets.txt` and run on pages from then on, and
//! * uBO's filter-list catalogue (titles, groups, defaults and mirrors), saved
//!   as `catalog.txt` for the settings page and the list downloads.
//!
//! If any step fails, Volant keeps what it had and the lists still update.

use crate::shield::{Get, Shield};
use volant_core::scriptlets::Resources;
use volant_core::store::write_atomic;
use volant_core::{http, json, ublock};

/// The newest uBlock Origin release (jsDelivr skips betas and release candidates).
const LATEST: &str = "https://data.jsdelivr.com/v1/packages/gh/gorhill/uBlock/resolved?specifier=latest";
/// How long the hidden page may take before Volant gives up for this round.
pub const TIMEOUT_SECS: f64 = 90.0;
/// The message handler the hidden page answers through.
pub const HANDLER: &str = "volantUbo";

/// Asks for the latest release's version (blocking).
pub(crate) fn latest(get: Get) -> Option<String> {
    let r = get(LATEST, &http::Options { limit: 1 << 20, ..Default::default() }).ok().filter(|r| r.ok())?;
    let v = json::parse(&r.text())?.str_at("version")?.to_string();
    (!v.is_empty() && v.len() < 24 && v.bytes().all(|c| c.is_ascii_digit() || c == b'.')).then_some(v)
}

/// The hidden page for a release: (its HTML, the address it's loaded as).
pub fn page(version: &str) -> (String, String) {
    let html = format!(
        r#"<!doctype html><meta charset="utf-8"><script type="module">
const RS = '\u001e', FS = '\u001f', GS = '\u001d', VERSION = {version:?};
const post = (s) => window.webkit.messageHandlers.{HANDLER}.postMessage(s);
(async () => {{
  try {{
    const [m, assets] = await Promise.all([
      import('./src/js/resources/scriptlets.js'),
      fetch('./assets/assets.json').then((r) => r.json()),
    ]);
    const res = [['{magic}', VERSION].join(FS)];
    for (const s of m.builtinScriptlets) {{
      if (!s || typeof s.fn !== 'function' || !s.name || !s.fn.name) continue;
      const deps = (s.dependencies || []).map((d) => typeof d === 'function' ? d.details && d.details.name : d).filter((d) => typeof d === 'string');
      res.push([s.name, s.fn.name, s.world || 'MAIN', s.requiresTrust ? '1' : '0', (s.aliases || []).join(' '), deps.join(' '), s.fn.toString()].join(FS));
    }}
    const clean = (s) => String(s || '').replace(/[\t\n\r]/g, ' ');
    const cat = [];
    for (const [id, a] of Object.entries(assets)) {{
      if (!a || a.content !== 'filters') continue;
      const urls = [].concat(a.cdnURLs || [], a.contentURL || []).filter((u) => typeof u === 'string' && u.startsWith('https://'));
      cat.push([id, a.group, a.group2, a.off ? '1' : '0', a.ua, a.title, urls.join(' ')].map(clean).join('\t'));
    }}
    post(['ok', VERSION, cat.join('\n'), res.join(RS)].join(GS));
  }} catch (e) {{
    post(['error', String(e && e.message || e)].join(GS));
  }}
}})();
</script>"#,
        magic = volant_core::scriptlets::MAGIC,
    );
    (html, format!("https://cdn.jsdelivr.net/gh/gorhill/uBlock@{version}/"))
}

impl Shield {
    /// Whether release `version` is one we don't have yet.
    pub(crate) fn wants_release(&self, version: &str) -> bool {
        version != self.ubo_version() || !self.path("catalog.txt").exists()
    }

    /// Takes in what the hidden page for `version` answered.
    pub(crate) fn take_release(&mut self, version: &str, answer: &str) {
        let parts: Vec<&str> = answer.split('\u{1d}').collect();
        let note = match parts[..] {
            ["ok", v, catalog, scriptlets] if v == version => match (Resources::parse(scriptlets), ublock::parse_catalog(catalog)) {
                (Some(res), cat) if !cat.is_empty() => {
                    let _ = write_atomic(&self.path("scriptlets.txt"), scriptlets);
                    let _ = write_atomic(&self.path("catalog.txt"), catalog);
                    let note = format!("uBO {version}: {} scriptlets, {} lists; ", res.len(), cat.len());
                    self.resources = Some(res);
                    self.catalog = cat;
                    note
                }
                _ => "uBO sync: unreadable; ".into(),
            },
            ["error", why] => format!("uBO sync failed: {why}; "),
            _ => "uBO sync: no answer; ".into(),
        };
        eprintln!("shield: {}", note.trim_end_matches("; "));
        self.timings.push_str(&note);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_answers() {
        let dir = std::env::temp_dir().join(format!("canard-ubo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut sh = Shield::open(dir.clone());
        assert!(sh.wants_release("1.2.3"));
        sh.take_release("1.2.3", "error\u{1d}offline");
        assert_eq!(sh.ubo_version(), "");
        let res = format!("{}\u{1f}1.2.3\u{1e}set.js\u{1f}setConstant\u{1f}MAIN\u{1f}0\u{1f}set\u{1f}\u{1f}function setConstant() {{}}", volant_core::scriptlets::MAGIC);
        let answer = format!("ok\u{1d}1.2.3\u{1d}easylist\tads\t\t0\t\tEasyList\thttps://a.example/e.txt\u{1d}{res}");
        sh.take_release("9.9.9", &answer);
        assert_eq!(sh.ubo_version(), "", "another release's answer");
        sh.take_release("1.2.3", &answer);
        assert_eq!(sh.ubo_version(), "1.2.3");
        assert!(!sh.wants_release("1.2.3") && Shield::open(dir.clone()).ubo_version() == "1.2.3");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn versions_are_checked() {
        let answer = |body: &'static str| move |_: &str, _: &http::Options| Ok(http::Response { status: 200, headers: vec![], body: body.into(), url: String::new() });
        assert_eq!(latest(&answer(r#"{"version":"1.70.0"}"#)).as_deref(), Some("1.70.0"));
        assert_eq!(latest(&answer(r#"{"version":"1.7/../x"}"#)), None);
        assert_eq!(latest(&|_: &str, _: &http::Options| Err("offline".into())), None);
    }
}
