//! `--ublock-selftest`: gets uBlock Origin's latest release and default lists,
//! compiles them all the way into the engine, then checks on a real page that
//! everything Canard does there works, and that trusting the site turns the
//! blocking off. Writes ublock.txt to $VOLANT_SMOKE_DIR and quits; CI fails
//! unless its last line is PASS.

use crate::os::{actions, after, blocking, quit, web, with, Browser};
use std::time::Instant;

/// One filter of each kind, all aimed at example.com. `set` runs in the page's
/// world and `set-attr` beside it, both from uBlock Origin.
const FILTERS: &str = "example.com##+js(set, volantSelfTest, true)
example.com##+js(set-attr, body, data-volant-isolated, true)
example.com##div:has-text(volant-procedural-check)
example.com##p
";

const PAGE_JS: &str = r#"(async () => {
  const r = {};
  r.scriptlet = window.volantSelfTest === true;
  r.isolated = document.body.getAttribute('data-volant-isolated') === 'true';
  const p = document.querySelector('p'); r.site_cosmetic = !!p && getComputedStyle(p).display === 'none';
  const ad = document.createElement('ins'); ad.className = 'adsbygoogle'; ad.setAttribute('data-ad-client', 'ca-pub-0'); ad.textContent = 'ad'; document.body.appendChild(ad);
  // Added after load, so this also checks that procedural filters follow page changes.
  const pd = document.createElement('div'); pd.textContent = 'volant-procedural-check'; document.body.appendChild(pd);
  await new Promise((ok) => setTimeout(ok, 600));
  r.procedural = getComputedStyle(pd).display === 'none';
  r.generic_cosmetic = getComputedStyle(ad).display === 'none';
  r.boost = typeof requestIdleCallback === 'function' && typeof scheduler === 'object' && await scheduler.postTask(() => 7) === 7;
  r.network = await fetch('https://www.google-analytics.com/analytics.js', { mode: 'no-cors', cache: 'no-store' }).then(() => 'loaded', () => 'blocked');
  // What the page looks like to Volant's scripts, to explain a failure.
  r.diag = { probe: pd.outerHTML.slice(0, 160), ready: document.readyState,
    sheets: document.adoptedStyleSheets.length };
  window.__volantSelfTest = JSON.stringify(r);
})(); 'started'"#;

/// What each part answers with blocking on, and on a trusted site.
const ON: [&str; 7] =
    ["\"scriptlet\":true", "\"isolated\":true", "\"procedural\":true", "\"site_cosmetic\":true", "\"generic_cosmetic\":true", "\"network\":\"blocked\"", "\"boost\":true"];
const TRUSTED: [&str; 6] =
    ["\"scriptlet\":false", "\"isolated\":false", "\"procedural\":false", "\"site_cosmetic\":false", "\"network\":\"loaded\"", "\"boost\":true"];

pub fn start(b: &mut Browser) {
    b.settings.onboarded = true;
    b.settings.ublock = true;
    b.settings.canard = true;
    b.settings.ublock_lists = volant_core::ublock::default_lists();
    // For this run only: not saved over the person's own.
    b.blocking.shield.my_filters = FILTERS.into();
    refresh(Instant::now(), 0);
}

/// A full refresh, as the timer does it. If launch already started a build, it finishes first.
fn refresh(started: Instant, polls: u32) {
    after(1.0, move || {
        with(move |b| {
            if b.blocking.shield.busy() && polls < 600 {
                return refresh(started, polls + 1);
            }
            blocking::ask(b, |sh, s| sh.refresh(s));
            wait(started, 0);
        })
    });
}

fn wait(started: Instant, polls: u32) {
    after(2.0, move || {
        with(move |b| {
            let sh = &b.blocking.shield;
            let ready = !sh.busy() && !b.blocking.lists.is_empty();
            if !ready && polls < 300 {
                return wait(started, polls + 1);
            }
            let (c, ubo) = (sh.counts(), sh.ubo_version());
            let mut report = format!(
                "uBlock Origin: {}\nlists ready after {:.1} s ({})\n{} network rules, {} cosmetic filters, {} scriptlets, {} procedural; {} compiled lists\nerror: {}\n",
                if ubo.is_empty() { "FAIL: no scriptlets from uBlock Origin's latest release" } else { ubo },
                started.elapsed().as_secs_f64(),
                sh.timings,
                c.network,
                c.cosmetic,
                c.scriptlets,
                c.procedural,
                b.blocking.lists.len(),
                if sh.error.is_empty() { "none" } else { &sh.error },
            );
            if !ready {
                report.push_str("FAIL: lists never finished compiling\n");
                return finish(&report);
            }
            actions::open_tab(b, "https://example.com/", true);
            check(report, false);
        })
    });
}

fn check(report: String, trusted: bool) {
    let page = |b: &Browser, js: &str, done: Box<dyn FnOnce(Option<String>)>| {
        if let Some(w) = b.tabs.active.and_then(|id| b.webs.get(&id)) {
            web::ask(w, js, done);
        }
    };
    after(7.0, move || {
        with(move |b| {
            page(b, PAGE_JS, Box::new(|_| {}));
            after(3.0, move || {
                with(move |b| {
                    let done = move |text: Option<String>| {
                        let text = text.unwrap_or_else(|| "no result".into());
                        let (label, name, want): (_, _, &[&str]) = if trusted { ("trusted site", "trusted", &TRUSTED) } else { ("blocking on", "blocking", &ON) };
                        let verdict = if want.iter().all(|k| text.contains(k)) { "PASS" } else { "FAIL" };
                        let report = format!("{report}{label}: {text}\n{name}: {verdict}\n");
                        if trusted {
                            return finish(&report);
                        }
                        with(move |b| {
                            blocking::set_trusted(b, "example.com");
                            if let Some(w) = b.tabs.active.and_then(|id| b.webs.get(&id)) {
                                web::reload(w);
                            }
                            check(report, true);
                        });
                    };
                    page(b, "window.__volantSelfTest || 'not finished'", Box::new(done));
                })
            });
        })
    });
}

fn finish(report: &str) {
    let verdict = if report.contains("FAIL") || !report.contains("trusted: PASS") { "FAIL" } else { "PASS" };
    let text = format!("{report}{verdict}\n");
    eprint!("{text}");
    let dir = std::env::var("VOLANT_SMOKE_DIR").unwrap_or_else(|_| "/tmp/volant-smoke".into());
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(format!("{dir}/ublock.txt"), text);
    quit();
}
