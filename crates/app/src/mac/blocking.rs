//! Block ads and trackers, powered by uBlock.
//!
//! uBlock Origin's filter lists are downloaded and compiled (volant-core's
//! `ublock`) into WebKit content-rule lists plus a site index of scriptlets
//! and cosmetic filters. WebKit keeps compiled rule lists on disk, so at
//! launch Volant only looks them up by name; nothing is parsed.
//!
//! Every tab has its own content controller. Just before a page loads,
//! [`prepare_navigation`] gives that tab the rule lists (or none, on a trusted
//! site) and the scriptlets and cosmetic filters for that one site.
//!
//! Pages in Volant's own engine are filtered by Volant itself, with the same
//! lists compiled for it (`volant_core::blocker`): [`blocks`] turns away
//! their ads' and trackers' requests on the network threads, [`hiding_sheet`]
//! hides the elements filters name, and the site's scriptlets run before the
//! page's own scripts.

use super::{ns, on_main, pages, with, Browser};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2_foundation::{NSArray, NSError, NSString};
use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore, WKContentWorld, WKUserContentController, WKUserScript, WKUserScriptInjectionTime};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use volant_core::blocker::{self, ty};
use volant_core::json::{self, Obj};
use volant_core::scriptlets::Resources;
use volant_core::ublock::{self, Options, SiteIndex};

const SCRIPTLETS_JS: &str = include_str!("../../../../assets/ublock/scriptlets.js");
const COSMETIC_JS: &str = include_str!("../../../../assets/ublock/cosmetic.js");
const PICKER_JS: &str = include_str!("../../../../assets/ublock/picker.js");

/// Bump when the compiler changes what it emits, so compiled lists are rebuilt.
const COMPILER_VERSION: u32 = 3;
/// Lists are refreshed when the soonest `! Expires:` among them says so, as in
/// uBlock Origin, but not more often than twice a day or less than every 4 days.
const UPDATE_MIN: u64 = 12 * 3600;
const UPDATE_MAX: u64 = 4 * 86_400;

#[derive(Default)]
pub struct State {
    /// The compiled lists every (untrusted) tab gets.
    pub lists: Vec<Retained<WKContentRuleList>>,
    pub sites: Arc<SiteIndex>,
    /// The same filters for Volant's own engine (which blocks requests itself).
    pub native: Arc<ublock::Native>,
    pub trusted: Vec<String>,
    pub my_filters: String,
    pub counts: Counts,
    /// What the blocker is doing right now, for the Settings pages ("" when idle).
    pub status: String,
    pub error: String,
    pub picker_nonce: String,
    /// How long the last download / compile took, for the self-test report.
    pub timings: String,
    /// uBlock Origin's scriptlets, from its latest release (see `ubo`).
    pub resources: Option<Resources>,
    /// uBlock Origin's list catalogue, from its latest release.
    pub catalog: Vec<ublock::Entry>,
    /// How long the current lists stay fresh.
    pub refresh_every: u64,
    generation: u64,
    busy: bool,
}

#[derive(Default, Clone, Copy)]
pub struct Counts {
    pub network: usize,
    pub cosmetic: usize,
    pub scriptlets: usize,
    pub procedural: usize,
}

fn dir(b: &Browser) -> PathBuf {
    let d = b.paths.data.join("ublock");
    let _ = std::fs::create_dir_all(d.join("lists"));
    d
}

fn list_path(b: &Browser, id: &str) -> PathBuf {
    dir(b).join("lists").join(format!("{id}.txt"))
}

fn options(b: &Browser) -> Options {
    Options { cosmetic: b.settings.ublock_cosmetic, block_fonts: b.settings.ublock_fonts, block_pings: b.settings.ublock_pings }
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

/// Changes whenever a selected list's file does (size or modification time).
fn lists_fingerprint(b: &Browser) -> u64 {
    let mut parts = String::new();
    for id in &b.settings.ublock_lists {
        if let Ok(m) = std::fs::metadata(list_path(b, id)) {
            let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
            parts.push_str(&format!("{id}:{}:{mtime};", m.len()));
        }
    }
    fnv(&parts)
}

/// The key of the rules WebKit has compiled now ("" if none).
fn compiled_key(b: &Browser) -> String {
    std::fs::read_to_string(dir(b).join("compiled.txt")).unwrap_or_default().lines().next().unwrap_or("").to_string()
}

/// Names this exact build of the rules: lists, options, My filters and when the lists were fetched.
fn build_key(b: &Browser) -> String {
    let o = options(b);
    let what = format!(
        "{COMPILER_VERSION}|{}|{}|{}|{}|{}|{}",
        b.settings.ublock_lists.join(","),
        o.cosmetic,
        o.block_fonts,
        o.block_pings,
        lists_fingerprint(b),
        fnv(&b.blocking.my_filters)
    );
    format!("{:016x}", fnv(&what))
}

pub fn init(b: &mut Browser) {
    let d = dir(b);
    super::ubo::load(b);
    b.blocking.refresh_every = std::fs::read_to_string(d.join("refresh.txt")).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(UPDATE_MAX);
    b.blocking.trusted = std::fs::read_to_string(d.join("trusted-sites.txt"))
        .map(|t| t.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect())
        .unwrap_or_default();
    b.blocking.my_filters = std::fs::read_to_string(d.join("my-filters.txt")).unwrap_or_default();
    b.blocking.picker_nonce = format!("{:016x}", fnv(&format!("{:?}{}", std::time::SystemTime::now(), std::process::id())));
    if !b.settings.ublock {
        share(b);
        return;
    }
    // Compiled already? Look the lists up by name: no parsing, no compiling.
    let manifest = std::fs::read_to_string(d.join("compiled.txt")).unwrap_or_default();
    let mut lines = manifest.lines();
    let key = build_key(b);
    if lines.next() == Some(key.as_str()) {
        let ids: Vec<String> = lines.next().unwrap_or("").split(',').filter(|s| !s.is_empty()).map(String::from).collect();
        let counts: Vec<usize> = lines.next().unwrap_or("").split(',').filter_map(|s| s.parse().ok()).collect();
        if let [n, c, s, p] = counts[..] {
            b.blocking.counts = Counts { network: n, cosmetic: c, scriptlets: s, procedural: p };
        }
        b.blocking.sites = Arc::new(SiteIndex::parse(&std::fs::read_to_string(d.join("sites.txt")).unwrap_or_default()));
        if !ids.is_empty() {
            share(b);
            compile_native(b);
            look_up(b, ids);
            maybe_update(b);
            return;
        }
    }
    rebuild(b);
}

/// Refreshes the lists (and checks for a new uBlock Origin) once they've expired.
pub fn maybe_update(b: &mut Browser) {
    let every = b.blocking.refresh_every.clamp(UPDATE_MIN, UPDATE_MAX);
    if b.settings.ublock && super::now().saturating_sub(b.settings.lists_updated) > every {
        download(b, true);
    }
}

fn look_up(b: &mut Browser, ids: Vec<String>) {
    let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(b.mtm) }) else {
        b.blocking.busy = false;
        return;
    };
    let generation = b.blocking.generation;
    let total = ids.len();
    // (answers so far, the lists found in order)
    type Found = (usize, Vec<Option<Retained<WKContentRuleList>>>);
    let found: std::rc::Rc<std::cell::RefCell<Found>> = std::rc::Rc::new(std::cell::RefCell::new((0, vec![None; total])));
    for (i, id) in ids.into_iter().enumerate() {
        let found = found.clone();
        let done = RcBlock::new(move |list: *mut WKContentRuleList, _e: *mut NSError| {
            let mut f = found.borrow_mut();
            f.1[i] = unsafe { Retained::retain(list) };
            f.0 += 1;
            if f.0 == total {
                let all = std::mem::take(&mut f.1);
                with(move |b| {
                    if b.blocking.generation != generation {
                        return;
                    }
                    // Any list missing (WebKit cleared its store): rebuild everything.
                    if all.iter().all(Option::is_some) {
                        install(b, all.into_iter().flatten().collect());
                    } else {
                        rebuild(b);
                    }
                });
            }
        });
        unsafe { store.lookUpContentRuleListForIdentifier_completionHandler(Some(&ns(&id)), Some(&done)) };
    }
}

pub fn set_status(b: &mut Browser, text: &str) {
    status(b, text);
}

fn status(b: &mut Browser, text: &str) {
    b.blocking.status = text.to_string();
    push_status(b);
}

/// Tells Volant's own pages how the blocker is doing.
pub fn push_status(b: &Browser) {
    pages::notify(b, &format!("window.volantBlocker && volantBlocker({})", status_json(b)));
}

pub fn status_json(b: &Browser) -> String {
    let c = b.blocking.counts;
    Obj::new()
        .bool("on", b.settings.ublock)
        .num("network", c.network)
        .num("cosmetic", c.cosmetic)
        .num("scriptlets", c.scriptlets)
        .num("procedural", c.procedural)
        .str("status", &b.blocking.status)
        .str("error", &b.blocking.error)
        .num("updated", b.settings.lists_updated)
        .str("ubo", super::ubo::version(b))
        .done()
}

/// Recompiles after a change (lists, options, My filters), downloading lists it doesn't have yet.
pub fn rebuild(b: &mut Browser) {
    b.blocking.generation += 1;
    if !b.settings.ublock {
        b.blocking.lists.clear();
        apply_to_all_tabs(b);
        status(b, "");
        return;
    }
    let missing: Vec<String> = b.settings.ublock_lists.iter().filter(|id| !list_path(b, id).exists()).cloned().collect();
    if !missing.is_empty() {
        download(b, false);
        return;
    }
    compile(b);
}

/// Downloads the selected lists (all of them, or just the missing ones), then
/// recompiles. A full refresh first checks for a new uBlock Origin release.
pub fn download(b: &mut Browser, all: bool) {
    if b.blocking.busy {
        return;
    }
    if all && b.settings.ublock {
        b.blocking.busy = true;
        super::ubo::sync(b);
        return;
    }
    download_lists(b, all);
}

/// Downloads lists from uBlock Origin's catalogue, trying each list's mirrors in turn.
pub fn download_lists(b: &mut Browser, all: bool) {
    b.blocking.busy = false;
    if !b.settings.ublock {
        status(b, "");
        return; // switched off while uBlock Origin was being checked
    }
    let want: Vec<(String, Vec<String>, PathBuf)> = b
        .settings
        .ublock_lists
        .iter()
        .filter_map(|id| b.blocking.catalog.iter().find(|e| &e.id == id))
        .map(|e| (e.id.clone(), e.urls.clone(), list_path(b, &e.id)))
        .filter(|(_, _, p)| all || !p.exists())
        .collect();
    if want.is_empty() {
        compile(b);
        return;
    }
    b.blocking.busy = true;
    status(b, "Downloading filter lists…");
    let started = std::time::Instant::now();
    std::thread::spawn(move || {
        let mut failed = Vec::new();
        let mut changed = 0;
        for (id, urls, path) in &want {
            match fetch_list(urls, path) {
                Ok(true) => changed += 1,
                Ok(false) => {}
                Err(why) => {
                    eprintln!("ublock: {id}: {why}");
                    failed.push(id.clone());
                }
            }
        }
        let took = started.elapsed().as_millis();
        on_main(move || {
            with(move |b| {
                b.blocking.busy = false;
                let unchanged = want.len() - changed - failed.len();
                b.blocking.timings.push_str(&format!("download ({} lists, {unchanged} unchanged): {took} ms; ", want.len()));
                b.blocking.error = if failed.is_empty() { String::new() } else { format!("Couldn't download {} of the lists. Using what's here.", failed.len()) };
                if failed.len() < want.len() {
                    b.settings.lists_updated = super::now();
                    b.settings.save(&b.paths.settings);
                }
                // Nothing new and WebKit already has these exact rules: no need to compile again.
                if changed == 0 && !b.blocking.lists.is_empty() && compiled_key(b) == build_key(b) {
                    status(b, "");
                    return;
                }
                compile(b);
            })
        });
    });
}

/// Downloads one list, trying each mirror. Sends what the last copy's server
/// said about it (ETag, Last-Modified), so an unchanged list costs one short
/// answer. `Ok(true)` if the file changed.
fn fetch_list(urls: &[String], path: &std::path::Path) -> Result<bool, String> {
    let meta_path = path.with_extension("meta");
    let meta = std::fs::read_to_string(&meta_path).unwrap_or_default();
    let field = |k: &str| meta.lines().find_map(|l| l.strip_prefix(k).and_then(|v| v.strip_prefix('\t'))).map(String::from);
    let mut last = String::from("no address");
    for url in urls {
        let mut opts = super::net::options();
        opts.limit = 64 << 20;
        opts.deadline = std::time::Duration::from_secs(180);
        if path.exists() && field("url").as_deref() == Some(url.as_str()) {
            if let Some(e) = field("etag") {
                opts.headers.push(("If-None-Match".into(), e));
            }
            if let Some(m) = field("modified") {
                opts.headers.push(("If-Modified-Since".into(), m));
            }
        }
        match super::net::get(url, &opts) {
            Ok(r) if r.status == 304 => return Ok(false),
            // A real list is more than a few hundred bytes; anything smaller is an error page.
            Ok(r) if r.ok() && r.body.len() > 200 => {
                let tmp = path.with_extension("tmp");
                std::fs::write(&tmp, &r.body).and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| e.to_string())?;
                let mut m = format!("url\t{url}\n");
                if let Some(e) = r.header("etag") {
                    m.push_str(&format!("etag\t{e}\n"));
                }
                if let Some(lm) = r.header("last-modified") {
                    m.push_str(&format!("modified\t{lm}\n"));
                }
                let _ = std::fs::write(&meta_path, m);
                return Ok(true);
            }
            Ok(r) => last = format!("{url} answered {}", r.status),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Compiles the lists on a background thread, then has WebKit compile the rule lists.
fn compile(b: &mut Browser) {
    if b.blocking.busy {
        return;
    }
    b.blocking.busy = true;
    b.blocking.generation += 1;
    let generation = b.blocking.generation;
    status(b, "Compiling filters…");
    let sources: Vec<(String, PathBuf)> = b.settings.ublock_lists.iter().map(|id| (id.clone(), list_path(b, id))).collect();
    let my = b.blocking.my_filters.clone();
    let opts = options(b);
    let key = build_key(b);
    let d = dir(b);
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        // (Nothing downloaded yet, as on an offline first launch: Volant's small built-in list.)
        let texts = list_texts(&sources, my);
        let refresh = texts.iter().filter_map(|(_, t)| ublock::expires(t)).min().unwrap_or(UPDATE_MAX);
        let _ = std::fs::write(d.join("refresh.txt"), refresh.to_string());
        let refs: Vec<(&str, &str)> = texts.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let c = ublock::compile(&refs, opts);
        let _ = std::fs::write(d.join("sites.txt"), c.sites.serialize());
        let mut lists: Vec<String> = c.network;
        if !c.cosmetic.is_empty() {
            lists.push(c.cosmetic);
        }
        lists.push(c.extras);
        let counts = Counts { network: c.stats.network_rules, cosmetic: c.stats.cosmetic_rules, scriptlets: c.stats.scriptlets, procedural: c.stats.procedural };
        let sites_text = c.sites.serialize();
        let native = Arc::new(c.native);
        let took = started.elapsed();
        eprintln!("ublock: compiled {:?} in {took:?}", c.stats);
        let rust_ms = took.as_millis();
        on_main(move || {
            with(move |b| {
                if b.blocking.generation != generation {
                    // Something changed while we compiled: start again with the new settings.
                    b.blocking.busy = false;
                    rebuild(b);
                    return;
                }
                b.blocking.counts = counts;
                b.blocking.refresh_every = refresh;
                b.blocking.sites = Arc::new(SiteIndex::parse(&sites_text));
                b.blocking.native = native;
                share(b);
                b.blocking.timings.push_str(&format!("compile (Rust): {rust_ms} ms; "));
                webkit_compile(b, generation, key, lists, counts);
            })
        });
    });
}

/// The lists' texts to compile: the selected lists (or the built-in one), then My filters.
fn list_texts(sources: &[(String, PathBuf)], my: String) -> Vec<(String, String)> {
    let mut texts: Vec<(String, String)> = sources.iter().filter_map(|(id, p)| std::fs::read_to_string(p).ok().map(|t| (id.clone(), t))).collect();
    if texts.is_empty() {
        texts.push(("fallback".into(), ublock::FALLBACK.to_string()));
    }
    texts.push(("my-filters".into(), my));
    texts
}

/// At launch, when WebKit has its rule lists already: Volant's own engine's
/// filters are built from the lists on a thread of their own (about a second).
fn compile_native(b: &mut Browser) {
    let sources: Vec<(String, PathBuf)> = b.settings.ublock_lists.iter().map(|id| (id.clone(), list_path(b, id))).collect();
    let my = b.blocking.my_filters.clone();
    let opts = options(b);
    let generation = b.blocking.generation;
    let _ = std::thread::Builder::new().name("volant-blocker".into()).spawn(move || {
        let started = std::time::Instant::now();
        let texts = list_texts(&sources, my);
        let refs: Vec<(&str, &str)> = texts.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let native = Arc::new(ublock::compile_native(&refs, opts).native);
        eprintln!("ublock: {} filters for Volant's engine in {:?}", native.network.len(), started.elapsed());
        on_main(move || {
            with(move |b| {
                if b.blocking.generation == generation {
                    b.blocking.native = native;
                    share(b);
                }
            })
        });
    });
}

/// What Volant's engine blocks with, shared with its network threads.
struct Shared {
    rules: Arc<ublock::Native>,
    sites: Arc<SiteIndex>,
    trusted: Vec<String>,
}

static SHARED: RwLock<Option<Arc<Shared>>> = RwLock::new(None);

/// Hands the blocker as it is now to Volant's engine (after anything about it changes).
fn share(b: &Browser) {
    let now = b.settings.ublock.then(|| Arc::new(Shared { rules: b.blocking.native.clone(), sites: b.blocking.sites.clone(), trusted: b.blocking.trusted.clone() }));
    if let Ok(mut s) = SHARED.write() {
        *s = now;
    }
}

/// The blocker, if it's on for the page at `page` (a URL): with the page's host.
fn shared_for(page: &str) -> Option<(Arc<Shared>, String)> {
    let s = SHARED.read().ok()?.clone()?;
    let host = volant_core::http::Url::parse(page)?.host.trim_matches(['[', ']']).to_ascii_lowercase();
    if host.is_empty() || ublock::is_trusted(&host, &s.trusted) || s.sites.page_allowed(&host) {
        return None;
    }
    Some((s, host))
}

/// Whether a request a page in Volant's engine makes should be blocked (any thread).
/// (WebKit's pages are filtered by WebKit, with the rule lists.)
pub fn blocks(url: &str, page: &str, dest: volant_engine::script::Dest) -> bool {
    use volant_engine::script::Dest;
    let Some((s, host)) = shared_for(page) else { return false };
    let t = match dest {
        Dest::Script => ty::SCRIPT,
        Dest::Style => ty::STYLESHEET,
        Dest::Image => ty::IMAGE,
        Dest::Font => ty::FONT,
        Dest::Fetch => ty::XHR,
        Dest::Frame => ty::FRAME,
        Dest::Media => ty::MEDIA,
        Dest::Document => ty::DOCUMENT,
        Dest::Other => blocker::guess_type(url),
    };
    s.rules.network.blocks(&blocker::Req::new(url, &host, t))
}

/// [`blocks`], for a page's WebSocket.
pub fn blocks_socket(url: &str, page: &str) -> bool {
    shared_for(page).is_some_and(|(s, host)| s.rules.network.blocks(&blocker::Req::new(url, &host, ty::WEBSOCKET)))
}

/// A style sheet hiding the ads on a page in Volant's engine: a rule for each
/// filter whose class or id is on the page (`keys`: ".class" and "#id"), and the
/// few with neither. Empty when there's nothing to hide.
pub fn hiding_sheet<'k>(page: &str, keys: impl IntoIterator<Item = &'k str>) -> String {
    let Some((s, host)) = shared_for(page) else { return String::new() };
    let Some((generic, specific)) = s.sites.hiding_on(&host) else { return String::new() };
    let mut out = String::new();
    for sel in s.rules.hiding.selectors(&host, keys, generic, specific) {
        out.push_str(sel);
        out.push_str(" { display: none !important }\n");
    }
    out
}

fn webkit_compile(b: &mut Browser, generation: u64, key: String, lists: Vec<String>, counts: Counts) {
    let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(b.mtm) }) else { return };
    status(b, "Compiling filters…");
    let ids: Vec<String> = (0..lists.len()).map(|i| format!("volant-ub-{key}-{i}")).collect();
    let started = std::time::Instant::now();
    let results: std::rc::Rc<std::cell::RefCell<Vec<Option<Result<Retained<WKContentRuleList>, String>>>>> =
        std::rc::Rc::new(std::cell::RefCell::new(vec![None; lists.len()]));
    for (i, json) in lists.into_iter().enumerate() {
        let results = results.clone();
        let ids2 = ids.clone();
        let key = key.clone();
        let done = RcBlock::new(move |list: *mut WKContentRuleList, err: *mut NSError| {
            let r = match unsafe { Retained::retain(list) } {
                Some(l) => Ok(l),
                None => Err(unsafe { err.as_ref() }.map(|e| e.localizedDescription().to_string()).unwrap_or_else(|| "unknown error".into())),
            };
            let mut all = results.borrow_mut();
            all[i] = Some(r);
            if all.iter().all(Option::is_some) {
                let outcome: Vec<Result<Retained<WKContentRuleList>, String>> = all.drain(..).flatten().collect();
                let ids = ids2.clone();
                let key = key.clone();
                let took = started.elapsed();
                with(move |b| {
                    b.blocking.busy = false;
                    if b.blocking.generation != generation {
                        rebuild(b);
                        return;
                    }
                    let errors: Vec<String> = outcome.iter().filter_map(|r| r.as_ref().err().cloned()).collect();
                    let lists: Vec<Retained<WKContentRuleList>> = outcome.into_iter().filter_map(Result::ok).collect();
                    eprintln!("ublock: WebKit compiled {} lists in {took:?} ({} failed)", lists.len(), errors.len());
                    b.blocking.timings.push_str(&format!("compile (WebKit, {} lists): {} ms; ", lists.len() + errors.len(), took.as_millis()));
                    if !errors.is_empty() {
                        b.blocking.error = format!("WebKit couldn't compile part of the filters: {}", errors[0]);
                    } else {
                        let manifest = format!("{key}\n{}\n{},{},{},{}\n", ids.join(","), counts.network, counts.cosmetic, counts.scriptlets, counts.procedural);
                        let _ = volant_core::store::write_atomic(&dir(b).join("compiled.txt"), &manifest);
                    }
                    install(b, lists);
                    status(b, "");
                    cleanup(b, ids);
                });
            }
        });
        unsafe { store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(Some(&ns(&ids[i])), Some(&ns(&json)), Some(&done)) };
    }
}

/// Removes compiled lists from earlier builds.
fn cleanup(b: &Browser, keep: Vec<String>) {
    let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(b.mtm) }) else { return };
    let store2 = store.clone();
    let done = RcBlock::new(move |ids: *mut NSArray<NSString>| {
        let Some(ids) = (unsafe { ids.as_ref() }) else { return };
        for id in ids.iter() {
            let s = id.to_string();
            if s.starts_with("volant-") && !keep.contains(&s) {
                // WebKit calls this handler without checking it, so it must be a real block.
                let removed = RcBlock::new(|_err: *mut NSError| {});
                unsafe { store2.removeContentRuleListForIdentifier_completionHandler(Some(&id), Some(&removed)) };
            }
        }
    });
    unsafe { store.getAvailableContentRuleListIdentifiers(Some(&done)) };
}

fn install(b: &mut Browser, lists: Vec<Retained<WKContentRuleList>>) {
    b.blocking.lists = lists;
    apply_to_all_tabs(b);
    push_status(b);
}

/// Gives every open tab the current lists (or none, if its site is trusted).
fn apply_to_all_tabs(b: &Browser) {
    share(b);
    for w in b.webs.values() {
        let host = unsafe { w.web.URL() }.and_then(|u| u.host()).map(|h| h.to_string()).unwrap_or_default();
        set_lists(b, &w.ucc, &host);
    }
}

fn set_lists(b: &Browser, ucc: &WKUserContentController, host: &str) {
    unsafe { ucc.removeAllContentRuleLists() };
    if !b.settings.ublock || ublock::is_trusted(host, &b.blocking.trusted) {
        return;
    }
    for l in &b.blocking.lists {
        unsafe { ucc.addContentRuleList(l) };
    }
}

pub fn is_busy(b: &Browser) -> bool {
    b.blocking.busy
}

pub fn site_on(b: &Browser, host: &str) -> bool {
    b.settings.ublock && !host.is_empty() && !ublock::is_trusted(host, &b.blocking.trusted)
}

/// What's injected into a page at `host`: its scriptlets and cosmetic filters
/// for the page's own world, and the scriptlets uBO runs in an isolated world.
#[derive(Default)]
pub struct PageScripts {
    pub main: String,
    pub isolated: String,
}

pub fn page_script(b: &Browser, host: &str) -> Option<PageScripts> {
    if !site_on(b, host) {
        return None;
    }
    let bundle = b.blocking.sites.lookup(host);
    let mut calls: Vec<Vec<String>> = bundle.scriptlets.iter().map(|c| ublock::scriptlet_args(c)).collect();
    if b.settings.ublock_webrtc {
        calls.push(vec!["nowebrtc".into()]);
    }
    let mut js = String::new();
    let mut isolated = String::new();
    if !calls.is_empty() {
        // uBlock Origin's own scriptlets from its latest release; Volant's
        // built-in ones for anything that release doesn't have (or before the
        // first sync).
        let rest = match &b.blocking.resources {
            Some(r) => {
                let a = r.assemble(&calls);
                js.push_str(&a.main);
                isolated = a.isolated;
                a.unknown
            }
            None => calls,
        };
        if !rest.is_empty() {
            let calls_json = json::array(rest.iter().map(|c| json::array(c.iter().map(|a| json::string(a)))));
            js.push_str(SCRIPTLETS_JS.trim_end());
            js.push_str(&format!("({calls_json});\n"));
        }
    }
    if b.settings.ublock_cosmetic && (!bundle.hide.is_empty() || !bundle.procedural.is_empty()) {
        let strs = |v: &[String]| json::array(v.iter().map(|s| json::string(s)));
        js.push_str(COSMETIC_JS.trim_end());
        js.push_str(&format!("({}, {});\n", strs(&bundle.hide), strs(&bundle.procedural)));
    }
    (!js.is_empty() || !isolated.is_empty()).then_some(PageScripts { main: js, isolated })
}

/// Called just before a page loads in a tab: the right lists and scripts for its site.
pub fn prepare_navigation(b: &Browser, ucc: &WKUserContentController, host: &str) {
    set_lists(b, ucc, host);
    unsafe { ucc.removeAllUserScripts() };
    let Some(scripts) = page_script(b, host) else { return };
    if !scripts.main.is_empty() {
        let script = unsafe {
            WKUserScript::initWithSource_injectionTime_forMainFrameOnly(WKUserScript::alloc(b.mtm), &ns(&scripts.main), WKUserScriptInjectionTime::AtDocumentStart, true)
        };
        unsafe { ucc.addUserScript(&script) };
    }
    if !scripts.isolated.is_empty() {
        let script = unsafe {
            WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                WKUserScript::alloc(b.mtm),
                &ns(&scripts.isolated),
                WKUserScriptInjectionTime::AtDocumentStart,
                true,
                &WKContentWorld::defaultClientWorld(b.mtm),
            )
        };
        unsafe { ucc.addUserScript(&script) };
    }
}

// ---------------------------------------------------------------- what the pages change

fn save_trusted(b: &Browser) {
    let _ = volant_core::store::write_atomic(&dir(b).join("trusted-sites.txt"), &(b.blocking.trusted.join("\n") + "\n"));
}

/// The shield button: turn blocking off (or back on) for the site in front, and reload it.
pub fn toggle_site(b: &mut Browser) {
    let Some(tab) = b.tabs.active else { return };
    let Some(url) = b.tabs.get(tab).map(|t| t.url.clone()) else { return };
    let Some(host) = volant_core::http::Url::parse(&url).map(|u| u.host).filter(|h| !h.is_empty()) else { return };
    let bare = host.strip_prefix("www.").unwrap_or(&host).to_ascii_lowercase();
    if ublock::is_trusted(&host, &b.blocking.trusted) {
        b.blocking.trusted.retain(|t| !ublock::is_trusted(&host, std::slice::from_ref(t)));
    } else {
        b.blocking.trusted.push(bare);
    }
    save_trusted(b);
    share(b);
    if let Some(w) = b.webs.get(&tab) {
        let ucc = w.ucc.clone();
        prepare_navigation(b, &ucc, &host);
    }
    super::actions::reload(b, false);
    super::ui::update_chrome(b);
    push_status(b);
}

pub fn set_trusted(b: &mut Browser, text: &str) {
    b.blocking.trusted = text.lines().map(|l| l.trim().trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_ascii_lowercase()).filter(|l| !l.is_empty()).collect();
    save_trusted(b);
    apply_to_all_tabs(b);
}

pub fn set_my_filters(b: &mut Browser, text: &str) {
    b.blocking.my_filters = text.to_string();
    let _ = volant_core::store::write_atomic(&dir(b).join("my-filters.txt"), text);
    rebuild(b);
}

pub fn set_lists_selected(b: &mut Browser, ids: &str) {
    b.settings.set("ublock_lists", ids);
    b.settings.save(&b.paths.settings);
    rebuild(b);
}

/// Starts the element picker in the tab in front.
pub fn pick_element(b: &Browser) {
    let Some(w) = b.tabs.active.and_then(|id| b.webs.get(&id)) else { return };
    let url = unsafe { w.web.URL() }.and_then(|u| u.absoluteString()).map(|s| s.to_string()).unwrap_or_default();
    if !url.starts_with("http") {
        return;
    }
    let js = format!("{}({});", PICKER_JS.trim_end(), json::string(&b.blocking.picker_nonce));
    unsafe { w.web.evaluateJavaScript_completionHandler(&ns(&js), None) };
}

/// The picker chose something: save `host##selector` to My filters.
pub fn picked(b: &mut Browser, message: &str) {
    let field = |k: &str| json::strings_for(message, k).into_iter().next().unwrap_or_default();
    if field("nonce") != b.blocking.picker_nonce {
        return; // not from Volant's picker
    }
    let (host, selector) = (field("host"), field("selector"));
    if host.is_empty() || selector.is_empty() || selector.contains(['\n', '{', '}']) {
        return;
    }
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    let mut text = b.blocking.my_filters.clone();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!("{host}##{selector}\n"));
    set_my_filters(b, &text);
}

/// The data the blocker settings page shows.
pub fn page_data(b: &Browser) -> String {
    let lists = json::array(b.blocking.catalog.iter().map(|l| {
        let on = b.settings.ublock_lists.iter().any(|x| x == &l.id);
        let have = list_path(b, &l.id).exists();
        Obj::new().str("id", &l.id).str("title", &l.title).str("group", &l.group).bool("on", on).bool("downloaded", have).bool("default", l.default_on).done()
    }));
    let s = &b.settings;
    Obj::new()
        .raw("status", &status_json(b))
        .raw("lists", &lists)
        .bool("cosmetic", s.ublock_cosmetic)
        .bool("fonts", s.ublock_fonts)
        .bool("noscript", s.ublock_noscript)
        .bool("pings", s.ublock_pings)
        .bool("webrtc", s.ublock_webrtc)
        .str("myFilters", &b.blocking.my_filters)
        .str("trusted", &b.blocking.trusted.join("\n"))
        .done()
}
