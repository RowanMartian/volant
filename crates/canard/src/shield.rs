//! Blocks ads and trackers, powered by uBlock Origin's filters.
//!
//! This is the blocker's memory and its decisions, the same on every system:
//! which lists are chosen, what was downloaded and compiled, which sites are
//! trusted, and what one page needs.
//!
//! It never waits for anything. Whatever the app asks ([`Shield::start`],
//! [`Shield::rebuild`], [`Shield::refresh`], [`Shield::tick`]) is answered with
//! a [`Step`] to carry out, whose result goes back in for the next one:
//!
//! * a new uBlock Origin release is looked for, then the lists are downloaded;
//! * they're compiled into content rules and a site index (on a thread);
//! * the engine compiles the rules, and keeps them on disk under their names,
//!   so at the next launch it's only asked for them by name.

use crate::{Script, World};
use std::path::{Path, PathBuf};
use std::time::Instant;
use volant_core::http;
use volant_core::json::{self, Obj};
use volant_core::scriptlets::Resources;
use volant_core::store::{write_atomic, Settings};
use volant_core::ublock::{self, Entry, Options, SiteIndex};

const SCRIPTLETS_JS: &str = include_str!("../../../assets/canard/scriptlets.js");
const HIDE_JS: &str = include_str!("../../../assets/canard/hide.js");
const PROCEDURAL_JS: &str = include_str!("../../../assets/canard/procedural.js");
const PICKER_JS: &str = include_str!("../../../assets/canard/picker.js");

/// Bump when the compiler changes what it makes, so compiled lists are rebuilt.
const COMPILER_VERSION: u32 = 4;
/// Lists are refreshed when the soonest `! Expires:` among them says so, as in
/// uBlock Origin, but not more often than twice a day or less than every 4 days.
const UPDATE_MIN: u64 = 12 * 3600;
const UPDATE_MAX: u64 = 4 * 86_400;

/// Fetches a URL: how the platform does it is the app's business.
pub type Get<'a> = &'a dyn Fn(&str, &http::Options) -> Result<http::Response, String>;

#[derive(Default)]
pub struct Shield {
    dir: PathBuf,
    sites: SiteIndex,
    trusted: Vec<String>,
    /// The person's own filters, as last saved.
    pub my_filters: String,
    counts: Counts,
    /// uBlock Origin's scriptlets and list catalogue, from its latest release (see [`crate::ubo`]).
    pub(crate) resources: Option<Resources>,
    pub(crate) catalog: Vec<Entry>,
    /// How long the current lists stay fresh.
    refresh_every: u64,
    nonce: String,
    /// A step is being carried out, and whether something changed meanwhile.
    busy: bool,
    changed: bool,
    /// The engine has the rules for what's on disk.
    live: bool,
    /// The uBlock Origin release being taken in.
    release: String,
    /// The build the engine is compiling.
    building: Option<(String, Vec<String>)>,
    /// What the blocker is doing right now, for the settings pages ("" when idle).
    pub status: String,
    pub error: String,
    /// How long the last download and compile took, for the self-test's report.
    pub timings: String,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counts {
    pub network: usize,
    pub cosmetic: usize,
    pub scriptlets: usize,
    pub procedural: usize,
}

/// What the app does next. After each, the settings pages show the new
/// [`Shield::status`], and [`Settings`] may have changed (save them).
pub enum Step {
    /// Nothing.
    Rest,
    /// Run [`Task::run`] on a thread; the result goes to [`Shield::finished`].
    Run(Task),
    /// Load the page for this uBlock Origin release ([`crate::ubo::page`]) out
    /// of sight; its answer (or `""` after [`crate::ubo::TIMEOUT_SECS`]) goes to
    /// [`Shield::answered`].
    Release(String),
    /// Ask the engine for the compiled lists kept under these names. If all are
    /// there, use them; [`Shield::found`] is told either way.
    LookUp(Vec<String>),
    /// Have the engine compile these (name, rules), use them, drop older ones
    /// kept under [`NAME_PREFIX`], and tell [`Shield::compiled`].
    Compile(Vec<(String, String)>),
    /// Stop using any lists: blocking is off.
    Clear,
}

/// Slow work, for a thread.
pub enum Task {
    Latest,
    Download(Vec<Download>),
    Build(Job),
}

/// What a [`Task`] came to.
pub enum Done {
    Latest(Option<String>),
    Download(Downloaded),
    Build(Built),
}

impl Task {
    pub fn run(self, get: Get) -> Done {
        match self {
            Task::Latest => Done::Latest(crate::ubo::latest(get)),
            Task::Download(lists) => Done::Download(download(&lists, get)),
            Task::Build(job) => Done::Build(job.run()),
        }
    }
}

/// A list to fetch, and where to try.
pub struct Download {
    id: String,
    urls: Vec<String>,
    path: PathBuf,
}

/// How a round of downloads went.
pub struct Downloaded {
    total: usize,
    changed: usize,
    failed: usize,
    ms: u128,
}

/// A compile, ready to run on any thread.
pub struct Job {
    sources: Vec<(String, PathBuf)>,
    my_filters: String,
    options: Options,
    key: String,
    dir: PathBuf,
}

/// What a compile made.
pub struct Built {
    /// Content rules for the engine to compile: (name to keep them under, JSON).
    lists: Vec<(String, String)>,
    key: String,
    sites: SiteIndex,
    counts: Counts,
    refresh: u64,
    ms: u128,
}

/// Compiled lists in the engine's store start with this.
pub const NAME_PREFIX: &str = "volant-";

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

fn options(s: &Settings) -> Options {
    Options { cosmetic: s.ublock_cosmetic, block_fonts: s.ublock_fonts, block_pings: s.ublock_pings }
}

fn read(p: PathBuf) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

impl Shield {
    /// Opens the blocker kept in `dir` (in Volant's data folder).
    pub fn open(dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(dir.join("lists"));
        let catalog = ublock::parse_catalog(&read(dir.join("catalog.txt")));
        Self {
            trusted: read(dir.join("trusted-sites.txt")).lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect(),
            my_filters: read(dir.join("my-filters.txt")),
            refresh_every: read(dir.join("refresh.txt")).trim().parse().unwrap_or(UPDATE_MAX),
            resources: Resources::parse(&read(dir.join("scriptlets.txt"))),
            catalog: if catalog.is_empty() { ublock::builtin_catalog() } else { catalog },
            nonce: format!("{:016x}", fnv(&format!("{:?}{}", std::time::SystemTime::now(), std::process::id()))),
            dir,
            ..Self::default()
        }
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn list_path(&self, id: &str) -> PathBuf {
        self.dir.join("lists").join(format!("{id}.txt"))
    }

    pub fn counts(&self) -> Counts {
        self.counts
    }

    // ------------------------------------------------ one step after another

    /// At launch: the rules the engine kept from last time, or new ones.
    pub fn start(&mut self, s: &Settings) -> Step {
        if !s.ublock {
            return Step::Rest;
        }
        match self.saved(s) {
            Some(names) => Step::LookUp(names),
            // The very first time: uBlock Origin's release first, as it says where today's lists are.
            None if self.ubo_version().is_empty() && self.downloads(s, false).len() == self.downloads(s, true).len() => self.refresh(s),
            None => self.rebuild(s),
        }
    }

    /// Whether the engine had every list [`Step::LookUp`] named.
    pub fn found(&mut self, s: &Settings, all: bool) -> Step {
        self.live = all;
        if all { self.tick(s) } else { self.rebuild(s) }
    }

    /// Now and then: refreshes the lists once they've expired.
    pub fn tick(&mut self, s: &Settings) -> Step {
        if self.stale(s) { self.refresh(s) } else { Step::Rest }
    }

    /// Something that shapes the rules changed (settings, lists, My filters).
    pub fn rebuild(&mut self, s: &Settings) -> Step {
        self.changed = self.busy;
        if !s.ublock {
            self.live = false;
            self.status.clear();
            return Step::Clear;
        }
        if self.busy {
            return Step::Rest; // Taken in when what's going on is done.
        }
        self.fetch_lists(s, false)
    }

    /// Gets everything new: uBlock Origin's latest release, then every list.
    pub fn refresh(&mut self, s: &Settings) -> Step {
        if self.busy || !s.ublock {
            return Step::Rest;
        }
        self.busy = true;
        self.status = "Checking for a new uBlock Origin…".into();
        Step::Run(Task::Latest)
    }

    fn fetch_lists(&mut self, s: &Settings, all: bool) -> Step {
        let want = self.downloads(s, all);
        if want.is_empty() {
            return self.build(s);
        }
        self.busy = true;
        self.status = "Downloading filter lists…".into();
        Step::Run(Task::Download(want))
    }

    fn build(&mut self, s: &Settings) -> Step {
        self.busy = true;
        self.status = "Compiling filters…".into();
        Step::Run(Task::Build(self.job(s)))
    }

    /// Done with it all, unless something changed on the way.
    fn rest(&mut self, s: &Settings) -> Step {
        self.busy = false;
        self.status.clear();
        if self.changed { self.rebuild(s) } else { Step::Rest }
    }

    /// Takes in what a [`Task`] came to.
    pub fn finished(&mut self, s: &mut Settings, d: Done) -> Step {
        if !s.ublock {
            return self.rest(s);
        }
        match d {
            Done::Latest(Some(v)) if self.wants_release(&v) => {
                self.status = format!("Updating to uBlock Origin {v}…");
                self.release = v.clone();
                Step::Release(v)
            }
            Done::Latest(_) => self.fetch_lists(s, true),
            Done::Download(d) => {
                let new = self.downloaded(s, &d);
                if self.changed || (self.live && !new) { self.rest(s) } else { self.build(s) }
            }
            // Made for settings that have changed since.
            Done::Build(_) if self.changed => self.rest(s),
            Done::Build(b) => {
                self.counts = b.counts;
                self.refresh_every = b.refresh;
                self.sites = b.sites;
                self.timings.push_str(&format!("compile (Rust): {} ms; ", b.ms));
                self.building = Some((b.key, b.lists.iter().map(|(n, _)| n.clone()).collect()));
                Step::Compile(b.lists)
            }
        }
    }

    /// Takes in what [`Step::Release`]'s page answered. Late answers change nothing.
    pub fn answered(&mut self, s: &Settings, answer: &str) -> Step {
        if self.release.is_empty() {
            return Step::Rest;
        }
        let version = std::mem::take(&mut self.release);
        self.take_release(&version, answer);
        self.fetch_lists(s, true)
    }

    /// The engine compiled [`Step::Compile`]'s lists, in `ms`, or said why it couldn't.
    pub fn compiled(&mut self, s: &Settings, result: Result<(), String>, ms: u128) -> Step {
        self.timings.push_str(&format!("compile (engine): {ms} ms; "));
        match (result, self.building.take()) {
            (Ok(()), Some((key, names))) => {
                let c = self.counts;
                let manifest = format!("{key}\n{}\n{},{},{},{}\n", names.join(","), c.network, c.cosmetic, c.scriptlets, c.procedural);
                let _ = write_atomic(&self.path("compiled.txt"), &manifest);
                self.live = true;
            }
            (Err(why), _) => self.error = format!("The engine couldn't compile part of the filters: {why}"),
            _ => {}
        }
        self.rest(s)
    }

    pub fn busy(&self) -> bool {
        self.busy
    }

    // ------------------------------------------------ lists: download, compile, keep

    /// Names this exact build of the rules: lists (size and time), options and My filters.
    fn build_key(&self, s: &Settings) -> String {
        let mut what = format!("{COMPILER_VERSION}|{:?}|{}|", options(s), fnv(&self.my_filters));
        for id in &s.ublock_lists {
            what.push_str(id);
            if let Ok(m) = std::fs::metadata(self.list_path(id)) {
                let time = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
                what.push_str(&format!(":{}:{time}", m.len()));
            }
            what.push(';');
        }
        format!("{:016x}", fnv(&what))
    }

    /// The names of the engine's compiled lists, if they're for these exact
    /// settings and lists: nothing to compile, just ask the engine for them.
    fn saved(&mut self, s: &Settings) -> Option<Vec<String>> {
        let manifest = read(self.path("compiled.txt"));
        let mut lines = manifest.lines();
        if lines.next() != Some(self.build_key(s).as_str()) {
            return None;
        }
        let names: Vec<String> = lines.next()?.split(',').filter(|n| !n.is_empty()).map(String::from).collect();
        let n: Vec<usize> = lines.next()?.split(',').filter_map(|n| n.parse().ok()).collect();
        let [network, cosmetic, scriptlets, procedural] = n[..] else { return None };
        self.counts = Counts { network, cosmetic, scriptlets, procedural };
        self.sites = SiteIndex::parse(read(self.path("sites.txt")));
        (!names.is_empty()).then_some(names)
    }

    /// Whether the lists have expired.
    fn stale(&self, s: &Settings) -> bool {
        s.ublock && volant_core::now().saturating_sub(s.lists_updated) > self.refresh_every.clamp(UPDATE_MIN, UPDATE_MAX)
    }

    /// The chosen lists to fetch: all of them, or those that aren't here yet.
    fn downloads(&self, s: &Settings, all: bool) -> Vec<Download> {
        s.ublock_lists
            .iter()
            .filter_map(|id| self.catalog.iter().find(|e| &e.id == id))
            .map(|e| Download { id: e.id.clone(), urls: e.urls.clone(), path: self.list_path(&e.id) })
            .filter(|d| all || !d.path.exists())
            .collect()
    }

    /// Takes in how the downloads went. True if the rules need compiling again.
    fn downloaded(&mut self, s: &mut Settings, d: &Downloaded) -> bool {
        let unchanged = d.total - d.changed - d.failed;
        self.timings.push_str(&format!("download ({} lists, {unchanged} unchanged): {} ms; ", d.total, d.ms));
        self.error = if d.failed == 0 { String::new() } else { format!("Couldn't download {} of the lists. Using what's here.", d.failed) };
        if d.failed < d.total {
            s.lists_updated = volant_core::now();
        }
        d.changed > 0 || read(self.path("compiled.txt")).lines().next() != Some(self.build_key(s).as_str())
    }

    fn job(&self, s: &Settings) -> Job {
        Job {
            sources: s.ublock_lists.iter().map(|id| (id.clone(), self.list_path(id))).collect(),
            my_filters: self.my_filters.clone(),
            options: options(s),
            key: self.build_key(s),
            dir: self.dir.clone(),
        }
    }

    // ------------------------------------------------ what a page gets

    /// Whether blocking is on for the site at `host`.
    pub fn active(&self, s: &Settings, host: &str) -> bool {
        s.ublock && !host.is_empty() && !ublock::is_trusted(host, &self.trusted)
    }

    /// The scripts the site at `host` needs besides the content rules: its
    /// scriptlets (each in the world uBlock Origin runs it in) and its hiding.
    pub(crate) fn scripts(&self, s: &Settings, host: &str) -> Vec<Script> {
        let site = self.sites.lookup(host);
        let mut calls: Vec<Vec<String>> = site.scriptlets.iter().map(|c| ublock::scriptlet_args(c)).collect();
        if s.ublock_webrtc {
            calls.push(vec!["nowebrtc".into()]);
        }
        let strings = |v: &[String]| json::array(v.iter().map(|s| json::string(s)));
        let mut out = Vec::new();
        let mut add = |source: String, world, frames| {
            if !source.is_empty() {
                out.push(Script { source, world, frames });
            }
        };
        if !calls.is_empty() {
            // uBlock Origin's own scriptlets, from its latest release; Volant's built-in
            // ones for anything that release doesn't have (or before the first sync).
            let (mut main, isolated, rest) = match &self.resources {
                Some(r) => {
                    let a = r.assemble(&calls);
                    (a.main, a.isolated, a.unknown)
                }
                None => (String::new(), String::new(), calls),
            };
            if !rest.is_empty() {
                main.push_str(&format!("{}({});\n", SCRIPTLETS_JS.trim_end(), json::array(rest.iter().map(|c| strings(c)))));
            }
            add(main, World::Page, false);
            add(isolated, World::Own, false);
        }
        if s.ublock_cosmetic && !site.hide.is_empty() {
            add(format!("{}({});\n", HIDE_JS.trim_end(), strings(&site.hide)), World::Own, true);
        }
        if s.ublock_cosmetic && !site.procedural.is_empty() {
            add(format!("{}({});\n", PROCEDURAL_JS.trim_end(), strings(&site.procedural)), World::Own, false);
        }
        out
    }

    // ------------------------------------------------ what the person changes

    fn save_trusted(&self) {
        let _ = write_atomic(&self.path("trusted-sites.txt"), &(self.trusted.join("\n") + "\n"));
    }

    /// Turns blocking off, or back on, for the site at `host`.
    pub fn toggle_site(&mut self, host: &str) {
        if ublock::is_trusted(host, &self.trusted) {
            self.trusted.retain(|t| !ublock::is_trusted(host, std::slice::from_ref(t)));
        } else {
            self.trusted.push(host.strip_prefix("www.").unwrap_or(host).to_ascii_lowercase());
        }
        self.save_trusted();
    }

    /// The trusted sites as typed, one a line.
    pub fn set_trusted(&mut self, text: &str) {
        let clean = |l: &str| l.trim().trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_ascii_lowercase();
        self.trusted = text.lines().map(clean).filter(|l| !l.is_empty()).collect();
        self.save_trusted();
    }

    /// Replaces My filters ([`Shield::rebuild`] after).
    pub fn set_my_filters(&mut self, text: &str) {
        self.my_filters = text.to_string();
        let _ = write_atomic(&self.path("my-filters.txt"), text);
    }

    /// The element picker, to run in the page in front.
    pub fn picker(&self) -> String {
        format!("{}({});", PICKER_JS.trim_end(), json::string(&self.nonce))
    }

    /// The picker chose something: `host##selector` joins My filters. False if
    /// the message isn't from our picker (pages can reach the same handler).
    pub fn picked(&mut self, message: &str) -> bool {
        let field = |k: &str| json::strings_for(message, k).into_iter().next().unwrap_or_default();
        let (host, selector) = (field("host"), field("selector"));
        if self.nonce.is_empty() || field("nonce") != self.nonce || host.is_empty() || selector.is_empty() || selector.contains(['\n', '{', '}']) {
            return false;
        }
        let mut text = self.my_filters.clone();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!("{}##{selector}\n", host.strip_prefix("www.").unwrap_or(&host)));
        self.set_my_filters(&text);
        true
    }

    /// The uBlock Origin release the scriptlets come from ("" before the first sync).
    pub fn ubo_version(&self) -> &str {
        self.resources.as_ref().map_or("", |r| r.version.as_str())
    }

    // ------------------------------------------------ for Volant's pages

    pub fn status_json(&self, s: &Settings) -> String {
        let c = self.counts;
        Obj::new()
            .bool("on", s.ublock)
            .num("network", c.network)
            .num("cosmetic", c.cosmetic)
            .num("scriptlets", c.scriptlets)
            .num("procedural", c.procedural)
            .str("status", &self.status)
            .str("error", &self.error)
            .num("updated", s.lists_updated)
            .str("ubo", self.ubo_version())
            .done()
    }

    /// Every list there is to choose from.
    pub fn catalog(&self) -> &[Entry] {
        &self.catalog
    }

    /// The trusted sites, one per line.
    pub fn trusted_text(&self) -> String {
        self.trusted.join("\n")
    }

    /// The data the blocker's settings page shows.
    pub fn page_data(&self, s: &Settings) -> String {
        let lists = json::array(self.catalog.iter().map(|l| {
            let on = s.ublock_lists.iter().any(|x| x == &l.id);
            let have = self.list_path(&l.id).exists();
            Obj::new().str("id", &l.id).str("title", &l.title).str("group", &l.group).bool("on", on).bool("downloaded", have).bool("default", l.default_on).done()
        }));
        Obj::new()
            .raw("status", &self.status_json(s))
            .raw("lists", &lists)
            .bool("cosmetic", s.ublock_cosmetic)
            .bool("fonts", s.ublock_fonts)
            .bool("noscript", s.ublock_noscript)
            .bool("pings", s.ublock_pings)
            .bool("webrtc", s.ublock_webrtc)
            .str("myFilters", &self.my_filters)
            .str("trusted", &self.trusted.join("\n"))
            .done()
    }
}

/// Fetches lists.
fn download(lists: &[Download], get: Get) -> Downloaded {
    let start = Instant::now();
    let mut d = Downloaded { total: lists.len(), changed: 0, failed: 0, ms: 0 };
    for l in lists {
        match fetch(&l.urls, &l.path, get) {
            Ok(true) => d.changed += 1,
            Ok(false) => {}
            Err(why) => {
                eprintln!("shield: {}: {why}", l.id);
                d.failed += 1;
            }
        }
    }
    d.ms = start.elapsed().as_millis();
    d
}

/// Fetches one list, trying each mirror. Sends what the last copy's server
/// said about it (ETag, Last-Modified), so an unchanged list costs one short
/// answer. `Ok(true)` if the file changed.
fn fetch(urls: &[String], path: &Path, get: Get) -> Result<bool, String> {
    let meta_path = path.with_extension("meta");
    let meta = std::fs::read_to_string(&meta_path).unwrap_or_default();
    let field = |k: &str| meta.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('\t')).map(String::from);
    let mut last = String::from("no address");
    for url in urls {
        let mut opts = http::Options { limit: 64 << 20, deadline: std::time::Duration::from_secs(180), ..Default::default() };
        if path.exists() && field("url").as_deref() == Some(url.as_str()) {
            opts.headers.extend(field("etag").map(|e| ("If-None-Match".into(), e)));
            opts.headers.extend(field("modified").map(|m| ("If-Modified-Since".into(), m)));
        }
        match get(url, &opts) {
            Ok(r) if r.status == 304 => return Ok(false),
            // A real list is more than a few hundred bytes; anything smaller is an error page.
            Ok(r) if r.ok() && r.body.len() > 200 => {
                let same = std::fs::read(path).is_ok_and(|old| old == r.body);
                if !same {
                    let tmp = path.with_extension("tmp");
                    std::fs::write(&tmp, &r.body).and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| e.to_string())?;
                }
                let line = |k: &str, h: &str| r.header(h).map(|v| format!("{k}\t{v}\n")).unwrap_or_default();
                let _ = std::fs::write(&meta_path, format!("url\t{url}\n{}{}", line("etag", "etag"), line("modified", "last-modified")));
                return Ok(!same);
            }
            Ok(r) => last = format!("{url} answered {}", r.status),
            Err(e) => last = e,
        }
    }
    Err(last)
}

impl Job {
    fn run(self) -> Built {
        let start = Instant::now();
        let mut texts: Vec<(String, String)> = self.sources.into_iter().filter_map(|(id, p)| Some((id, std::fs::read_to_string(p).ok()?))).collect();
        if texts.is_empty() {
            // Nothing downloaded yet (offline first launch): Volant's small built-in list.
            texts.push(("fallback".into(), ublock::FALLBACK.to_string()));
        }
        texts.push(("my-filters".into(), self.my_filters));
        let refresh = texts.iter().filter_map(|(_, t)| ublock::expires(t)).min().unwrap_or(UPDATE_MAX);
        let refs: Vec<(&str, &str)> = texts.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let c = ublock::compile(&refs, self.options);
        let _ = std::fs::write(self.dir.join("refresh.txt"), refresh.to_string());
        let _ = write_atomic(&self.dir.join("sites.txt"), &c.sites.serialize());
        let lists = c.network.into_iter().chain([c.cosmetic, c.extras]).filter(|l| !l.is_empty());
        let lists = lists.enumerate().map(|(i, l)| (format!("{NAME_PREFIX}ub-{}-{i}", self.key), l)).collect();
        let st = c.stats;
        eprintln!("shield: compiled {st:?} in {:?}", start.elapsed());
        Built {
            lists,
            key: self.key,
            sites: c.sites,
            counts: Counts { network: st.network_rules, cosmetic: st.cosmetic_rules, scriptlets: st.scriptlets, procedural: st.procedural },
            refresh,
            ms: start.elapsed().as_millis(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("canard-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    const LIST: &str = "! Expires: 1 days\n||ads.example^\n##.ad\nnews.example##.promo\nnews.example##+js(set, x, true)\nnews.example##h2:has-text(Ad)\n";

    /// A pretend app: carries out steps until there's nothing left to do. The
    /// server always has version 1 of everything. Returns what it did.
    fn drive(sh: &mut Shield, s: &mut Settings, mut step: Step, change: &mut dyn FnMut(&mut Shield, &mut Settings, &str)) -> Vec<String> {
        let get = |url: &str, o: &http::Options| {
            if url.contains("resolved") {
                return Err("offline".into());
            }
            let fresh = o.headers.iter().any(|h| *h == ("If-None-Match".to_string(), "\"1\"".to_string()));
            let body = if fresh { vec![] } else { LIST.repeat(6).into_bytes() };
            Ok(http::Response { status: if fresh { 304 } else { 200 }, headers: vec![("etag".into(), "\"1\"".into())], body, url: String::new() })
        };
        let mut did = Vec::new();
        loop {
            let name = match &step {
                Step::Rest => return did,
                Step::Clear => "clear",
                Step::Run(Task::Latest) => "latest",
                Step::Run(Task::Download(_)) => "download",
                Step::Run(Task::Build(_)) => "build",
                Step::Release(_) => "release",
                Step::LookUp(_) => "look up",
                Step::Compile(l) => {
                    assert!(l.len() == 3 && l.iter().all(|(n, _)| n.starts_with(NAME_PREFIX)), "network, hiding, switches");
                    "compile"
                }
            };
            did.push(name.to_string());
            change(sh, s, name);
            step = match step {
                Step::Run(t) => {
                    let d = t.run(&get);
                    sh.finished(s, d)
                }
                Step::Release(_) => sh.answered(s, ""),
                Step::LookUp(_) => sh.found(s, true),
                Step::Compile(_) => sh.compiled(s, Ok(()), 1),
                Step::Clear | Step::Rest => Step::Rest,
            };
        }
    }

    fn easylist() -> Settings {
        Settings { ublock: true, ublock_lists: vec!["easylist".into()], ..Settings::default() }
    }

    #[test]
    fn downloads_compiles_and_finds_it_again() {
        let dir = temp("round");
        let (mut s, mut sh) = (easylist(), Shield::open(dir.clone()));
        let first = sh.start(&s);
        assert_eq!(drive(&mut sh, &mut s, first, &mut |_, _, _| ()), ["latest", "download", "build", "compile"]);
        assert!(!sh.busy() && sh.status.is_empty() && !sh.stale(&s));
        // Asked again, the server says nothing changed, so nothing is compiled.
        let again = sh.refresh(&s);
        assert_eq!(drive(&mut sh, &mut s, again, &mut |_, _, _| ()), ["latest", "download"]);

        let mut next = Shield::open(dir.clone());
        let launch = next.start(&s);
        assert_eq!(drive(&mut next, &mut s, launch, &mut |_, _, _| ()), ["look up"]);
        assert_eq!(next.counts(), sh.counts());
        assert_eq!(next.scripts(&s, "www.news.example"), sh.scripts(&s, "www.news.example"));
        s.ublock_fonts = true;
        let other = next.rebuild(&s);
        assert_eq!(drive(&mut next, &mut s, other, &mut |_, _, _| ()), ["build", "compile"], "other settings, other rules");
        s.lists_updated = 0;
        let old = next.tick(&s);
        assert_eq!(drive(&mut next, &mut s, old, &mut |_, _, _| ()), ["latest", "download"], "expired");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn changes_on_the_way_are_taken_in() {
        let dir = temp("change");
        let (mut s, mut sh) = (easylist(), Shield::open(dir.clone()));
        let first = sh.start(&s);
        let mut once = true;
        let did = drive(&mut sh, &mut s, first, &mut |sh, s, now| {
            if now == "compile" && std::mem::take(&mut once) {
                s.ublock_pings = !s.ublock_pings;
                assert!(matches!(sh.rebuild(s), Step::Rest));
            }
        });
        assert_eq!(did, ["latest", "download", "build", "compile", "build", "compile"]);
        // Switched off half way: it stops there.
        s.ublock_fonts = true;
        let step = sh.rebuild(&s);
        let did = drive(&mut sh, &mut s, step, &mut |sh, s, _| {
            s.ublock = false;
            sh.rebuild(s);
        });
        assert_eq!(did, ["build", "clear"]);
        assert!(!sh.busy());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_site_gets_only_what_it_needs() {
        let dir = temp("site");
        let mut s = Settings { ublock: true, ublock_lists: vec![], ..Settings::default() };
        let mut sh = Shield::open(dir.clone());
        sh.set_my_filters(LIST);
        let step = sh.rebuild(&s);
        drive(&mut sh, &mut s, step, &mut |_, _, _| ());
        let got = sh.scripts(&s, "news.example");
        let worlds: Vec<_> = got.iter().map(|g| (g.world, g.frames)).collect();
        assert_eq!(worlds, [(World::Page, false), (World::Own, true), (World::Own, false)], "scriptlet, hiding, procedural");
        assert!(got[1].source.contains("[\".promo\"]"));
        assert!(sh.scripts(&s, "other.example").is_empty());
        sh.toggle_site("www.news.example");
        assert!(!sh.active(&s, "news.example") && !sh.active(&s, "a.news.example"));
        sh.toggle_site("news.example");
        assert!(sh.active(&s, "news.example"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_our_picker_adds_filters() {
        let dir = temp("pick");
        let mut sh = Shield::open(dir.clone());
        assert!(!sh.picked(r#"{"nonce":"guess","host":"a.example","selector":".x"}"#));
        let ok = format!(r#"{{"nonce":"{}","host":"www.a.example","selector":".x"}}"#, sh.nonce);
        assert!(sh.picked(&ok) && sh.my_filters == "a.example##.x\n");
        assert!(!sh.picked(&ok.replace(".x", ".x{}")));
        let _ = std::fs::remove_dir_all(dir);
    }
}
