//! Page scripts: runs a document's JavaScript with volant-js against a live
//! DOM, the way a browser's content process does.
//!
//! The DOM is volant-core's [`Dom`] (a vector of nodes), mutated in place;
//! detached nodes are their own parent. JavaScript sees nodes through wrapper
//! objects (one per node, so `===` works) whose prototypes carry the DOM API:
//! traversal, mutation, attributes, `innerHTML`, `querySelector` (with the
//! engine's own selector matching), `classList`, `style`, `dataset`, events
//! with capture and bubbling, and form controls. The rest of the platform
//! (URL, fetch, XMLHttpRequest, storage, observers, …) is written in
//! JavaScript in `prelude.js` on top of a few native hooks.
//!
//! [`Runtime`] owns the interpreter and the document. The app feeds it user
//! input (clicks, typing), advances its clock, and takes [`Snapshot`]s of the
//! document to lay out. Scripts run as if `defer`red: after the whole
//! document is parsed.

use crate::css::{self, Env};
use crate::style;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use volant_core::html::{self, Change, Data, Dom, Node, NodeId, ROOT};
use volant_js::interp::{Interp, Kind, Obj, Res, Slot, Value};

/// A request a page makes (a script, a style sheet, fetch(), a form).
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    /// Request headers the page set (`Content-Type`, …); cookies are the host's to add.
    pub headers: &'a [(String, String)],
    pub body: Option<&'a [u8]>,
    /// Send and keep cookies (a cross-origin `fetch` only does with `credentials: 'include'`).
    pub credentials: bool,
    /// The page that made the request, which decides the `SameSite` cookies
    /// that go with it; `None` when the person did (the address bar).
    pub initiator: Option<&'a str>,
    /// A top-level navigation (a link, a form), not a page's own request.
    pub navigation: bool,
    /// What the page will do with it.
    pub dest: Dest,
}

/// What a request is for (a script, a picture, …), as content blockers and servers want to know.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Dest {
    #[default]
    Other,
    Document,
    Script,
    Style,
    Image,
    Font,
    /// `fetch()` and XMLHttpRequest.
    Fetch,
    Frame,
    Media,
}

impl<'a> Request<'a> {
    /// A GET the person or the browser makes, with all its cookies.
    pub fn get(url: &'a str) -> Request<'a> {
        Request { method: "GET", url, headers: &[], body: None, credentials: true, initiator: None, navigation: false, dest: Dest::Other }
    }
}

/// What came back.
#[derive(Debug, Clone, Default)]
pub struct Reply {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    /// Where it finally came from (after redirects); empty means the address asked for.
    pub url: String,
    /// Response headers, lower-case names.
    pub headers: Vec<(String, String)>,
}

impl Reply {
    pub fn ok(status: u16, content_type: &str, body: Vec<u8>) -> Reply {
        Reply { status, content_type: content_type.into(), body, ..Default::default() }
    }
    pub fn success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// The network, as scripts see it (also used to load `<script src>`), and its cookies.
pub trait Host {
    /// Performs a request, or None if it failed.
    fn request(&self, req: &Request) -> Option<Reply>;
    /// A plain GET.
    fn get(&self, url: &str) -> Option<Reply> {
        self.request(&Request::get(url))
    }
    /// A GET for `page` (its scripts, style sheets, pictures).
    fn get_for(&self, url: &str, page: &str) -> Option<Reply> {
        self.get_as(url, page, Dest::Other)
    }
    /// A GET for `page`, saying what it's for.
    fn get_as(&self, url: &str, page: &str, dest: Dest) -> Option<Reply> {
        self.request(&Request { initiator: Some(page), dest, ..Request::get(url) })
    }
    /// `document.cookie` for a page (None: the host keeps no cookies, so the page keeps its own).
    fn cookie(&self, _url: &str) -> Option<String> {
        None
    }
    /// `document.cookie = …`; false if the host keeps no cookies.
    fn set_cookie(&self, _url: &str, _cookie: &str) -> bool {
        false
    }
    /// A way to GET a page's files (`url`, for `page`) on other threads, so they
    /// can all be on their way at once; None if the host can't.
    fn background(&self) -> Option<Fetch> {
        None
    }
    /// The network, usable from other threads while the page's scripts run
    /// (`fetch` doesn't hold the page up, `WebSocket` works); None if the host only has [`Host::request`].
    fn net(&self) -> Option<std::sync::Arc<dyn Net>> {
        None
    }
    /// What the site at `origin` keeps in the browser (shared by its tabs), or in this
    /// tab alone (`session`); None if the host keeps nothing: then it lasts as long as the page.
    fn site_data(&self, _origin: &str, _session: bool) -> Option<Site> {
        None
    }
    /// Starts `urls` (for `page`) on their way, to be asked for soon; does nothing if the host can't.
    fn prefetch(&self, _urls: Vec<String>, _page: &str, _dest: Dest) {}
    /// Decodes a picture the engine can't (anything but PNG) into straight RGBA: (width, height, pixels).
    fn decode_image(&self, _bytes: &[u8], _mime: &str) -> Option<(u32, u32, Vec<u8>)> {
        None
    }
    /// The message handlers the document at `url` may post to
    /// (`window.webkit.messageHandlers.<name>.postMessage`): none, but for the browser's own pages.
    fn message_handlers(&self, _url: &str) -> Vec<String> {
        Vec::new()
    }
    /// A message the page posted to one of its handlers.
    fn post_message(&self, _handler: &str, _message: &str) {}
}

/// GETs `url` for `page` from any thread (see [`Host::background`]).
pub type Fetch = std::sync::Arc<dyn Fn(&str, &str, Dest) -> Option<Reply> + Send + Sync>;

/// How many of a page's files are fetched at once.
const PRELOAD_THREADS: usize = 6;

/// A page's scripts and style sheets, fetched ahead and in parallel as soon as
/// the page is parsed (they still run in order; only the waiting overlaps).
#[derive(Default)]
pub struct Preload {
    /// By URL: None while on its way, then the reply (None if it failed).
    slots: std::sync::Mutex<HashMap<String, Option<Option<Reply>>>>,
    ready: std::sync::Condvar,
    /// Milliseconds the page spent waiting for preloaded files.
    waited: std::sync::Mutex<f64>,
}

impl Preload {
    fn start(self: &std::sync::Arc<Self>, urls: Vec<(String, Dest)>, page: &str, fetch: Fetch) {
        let mut queue = std::collections::VecDeque::new();
        {
            let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            // Not data: or blob: URLs: those are read where they're used.
            for (u, dest) in urls.into_iter().filter(|(u, _)| !u.starts_with("data:") && !u.starts_with("blob:")) {
                if !slots.contains_key(&u) {
                    slots.insert(u.clone(), None);
                    queue.push_back((u, dest));
                }
            }
        }
        let n = queue.len().min(PRELOAD_THREADS);
        let queue = std::sync::Arc::new(std::sync::Mutex::new(queue));
        let mut started = 0;
        for _ in 0..n {
            let (me, queue, fetch, page) = (self.clone(), queue.clone(), fetch.clone(), page.to_string());
            let spawned = std::thread::Builder::new().name("volant-preload".into()).spawn(move || loop {
                let next = queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                let Some((url, dest)) = next else { break };
                let reply = fetch(&url, &page, dest);
                if let Some(slot) = me.slots.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&url) {
                    *slot = Some(reply);
                }
                me.ready.notify_all();
            });
            if spawned.is_ok() {
                started += 1;
            }
        }
        if started == 0 {
            // No thread to fetch them: the page asks for each itself.
            let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            for (u, _) in queue.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
                slots.remove(&u);
            }
        }
    }

    /// The preloaded reply for `url` (waiting if it's on its way); None if it wasn't preloaded.
    fn take(&self, url: &str) -> Option<Option<Reply>> {
        let started = std::time::Instant::now();
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match slots.get(url) {
                None => return None,
                Some(Some(_)) => {
                    *self.waited.lock().unwrap_or_else(|e| e.into_inner()) += started.elapsed().as_secs_f64() * 1000.0;
                    return slots.remove(url).flatten();
                }
                Some(None) if started.elapsed() > std::time::Duration::from_secs(60) => {
                    slots.remove(url);
                    return None;
                }
                Some(None) => {
                    slots = self.ready.wait_timeout(slots, std::time::Duration::from_secs(1)).map(|r| r.0).unwrap_or_else(|e| e.into_inner().0);
                }
            }
        }
    }
}

/// The host as the page sees it: preloaded files come from the preload.
struct Preloading {
    inner: Rc<dyn Host>,
    preload: std::sync::Arc<Preload>,
}

impl Host for Preloading {
    fn request(&self, req: &Request) -> Option<Reply> {
        // A data: URL holds its own body (scripts, modules, fetch and XHR read it here).
        if req.url.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:")) {
            return volant_core::base64::data_url(req.url).map(|(mime, body)| Reply::ok(200, &mime, body));
        }
        if req.method == "GET" && req.body.is_none() {
            if let Some(r) = self.preload.take(req.url) {
                return r;
            }
        }
        self.inner.request(req)
    }
    fn cookie(&self, url: &str) -> Option<String> {
        self.inner.cookie(url)
    }
    fn set_cookie(&self, url: &str, cookie: &str) -> bool {
        self.inner.set_cookie(url, cookie)
    }
    fn background(&self) -> Option<Fetch> {
        self.inner.background()
    }
    fn site_data(&self, origin: &str, session: bool) -> Option<Site> {
        self.inner.site_data(origin, session)
    }
    fn net(&self) -> Option<std::sync::Arc<dyn Net>> {
        let inner = self.inner.net()?;
        Some(std::sync::Arc::new(net::PreloadedNet { inner, preload: self.preload.clone() }))
    }
    fn prefetch(&self, urls: Vec<String>, page: &str, dest: Dest) {
        if let Some(fetch) = self.inner.background() {
            self.preload.start(urls.into_iter().map(|u| (u, dest)).collect(), page, fetch);
        }
    }
    fn decode_image(&self, bytes: &[u8], mime: &str) -> Option<(u32, u32, Vec<u8>)> {
        self.inner.decode_image(bytes, mime)
    }
    fn message_handlers(&self, url: &str) -> Vec<String> {
        self.inner.message_handlers(url)
    }
    fn post_message(&self, handler: &str, message: &str) {
        self.inner.post_message(handler, message)
    }
}

/// The files a document will ask for first: its scripts, style sheets and preloads, in order.
fn subresources(dom: &Dom, base: &str) -> Vec<(String, Dest)> {
    let mut out = Vec::new();
    for id in descendants(dom, ROOT) {
        match dom.tag(id) {
            Some("script") if is_js(dom, id) => {
                if let Some(src) = dom.attr(id, "src").filter(|s| !s.trim().is_empty()) {
                    out.push((resolve_url(base, src), Dest::Script));
                }
            }
            Some("link") => {
                let rel = dom.attr(id, "rel").unwrap_or("").to_ascii_lowercase();
                let kind = dom.attr(id, "as").unwrap_or("").to_ascii_lowercase();
                let wanted = rel.split_whitespace().any(|r| r == "stylesheet" || r == "modulepreload") || (rel.split_whitespace().any(|r| r == "preload") && (kind == "script" || kind == "style"));
                if let Some(href) = dom.attr(id, "href").filter(|h| wanted && !h.trim().is_empty()) {
                    if !rel.contains("alternate") {
                        let dest = if rel.contains("modulepreload") || kind == "script" { Dest::Script } else { Dest::Style };
                        out.push((resolve_url(base, href), dest));
                    }
                }
            }
            _ => {}
        }
    }
    out.retain(|(u, _)| u.starts_with("http://") || u.starts_with("https://"));
    let mut seen = std::collections::HashSet::new();
    out.retain(|(u, _)| seen.insert(u.clone()));
    out
}


/// The element a `#fragment` points at: the one with that id, else an `<a name>`.
pub fn anchor_target(dom: &Dom, frag: &str) -> Option<NodeId> {
    let all = descendants(dom, ROOT);
    all.iter().copied().find(|&n| dom.attr(n, "id") == Some(frag)).or_else(|| all.iter().copied().find(|&n| dom.tag(n) == Some("a") && dom.attr(n, "name") == Some(frag)))
}

/// `%XX` escapes decoded (as in a URL's fragment).
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Where a `#fragment` is on a laid-out snapshot: the top of its target's first box.
pub fn anchor_y(snap: &Snapshot, page: &crate::Page, frag: &str) -> Option<f32> {
    let frag = percent_decode(frag);
    if frag.is_empty() || frag == "top" {
        return Some(0.0);
    }
    let t = anchor_target(&snap.dom, &frag)?;
    let inside: std::collections::HashSet<NodeId> = descendants(&snap.dom, t).into_iter().chain([t]).collect();
    page.hits.iter().filter(|h| inside.contains(&h.node)).map(|h| h.y).fold(None, |m: Option<f32>, y| Some(m.map_or(y, |m| m.min(y))))
}

/// One line of a `<select>`'s menu.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuItem {
    pub label: String,
    pub disabled: bool,
    pub selected: bool,
    /// An `<optgroup>`'s label, not an option.
    pub header: bool,
}

/// An element and its ancestors (up to the document).
fn element_chain(dom: &Dom, mut n: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    loop {
        if dom.tag(n).is_some() {
            out.push(n);
        }
        let p = dom.parent(n);
        if p == n || n == ROOT {
            break;
        }
        n = p;
    }
    out
}

/// No network: every request fails.
pub struct NoHost;

impl Host for NoHost {
    fn request(&self, _: &Request) -> Option<Reply> {
        None
    }
}

/// Where a page asked to go: a link or a GET form (no body), or a POST form.
#[derive(Debug, Clone, PartialEq)]
pub struct Navigation {
    pub url: String,
    pub method: String,
    pub body: Option<Vec<u8>>,
    /// The body's type (`application/x-www-form-urlencoded`, `multipart/form-data; boundary=…`).
    pub content_type: Option<String>,
    /// The page it came from (for `Referer` and `Origin`); the app fills it in.
    pub referrer: Option<String>,
}

impl Navigation {
    pub fn get(url: String) -> Navigation {
        Navigation { url, method: "GET".into(), body: None, content_type: None, referrer: None }
    }
}

/// Where window-level listeners are kept.
const WINDOW: NodeId = NodeId::MAX;
use volant_core::html::{FRAGMENT, SHADOW_ROOT};
/// XML's Name production, near enough: a letter, `_` or `:` (or any non-ASCII), then those, digits, `-` and `.`.
fn is_xml_name(s: &str) -> bool {
    let mut c = s.chars();
    let start = |ch: char| ch.is_ascii_alphabetic() || ch == '_' || ch == ':' || (ch as u32) >= 0xC0;
    matches!(c.next(), Some(f) if start(f)) && c.all(|ch| start(ch) || ch.is_ascii_digit() || ch == '-' || ch == '.' || ch == '\u{B7}')
}

/// DOM's "valid element local name".
fn is_element_local_name(s: &str) -> bool {
    let mut c = s.chars();
    match c.next() {
        None => false,
        Some(f) if f.is_ascii_alphabetic() => !s.contains(|ch: char| matches!(ch, '\t' | '\n' | '\x0c' | '\r' | ' ' | '\0' | '/' | '>')),
        Some(f) if f == ':' || f == '_' || f >= '\u{80}' => c.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.' | ':' | '_') || ch >= '\u{80}'),
        _ => false,
    }
}

/// DOM's "valid namespace prefix", "valid attribute local name" and "valid doctype name".
fn no_ws_or(s: &str, extra: &[char]) -> bool {
    !s.contains(|ch: char| matches!(ch, '\t' | '\n' | '\x0c' | '\r' | ' ' | '\0') || extra.contains(&ch))
}
fn is_doctype_name(s: &str) -> bool {
    no_ws_or(s, &['>'])
}
/// The native stack a thread running a [`Runtime`] needs.
pub const STACK: usize = 512 << 20;
/// The step budget for each script and each event (loop iterations and
/// calls), unless [`Runtime::budget`] says otherwise.
/// It's far past what real pages need (big web apps take tens of millions of
/// steps to start): the time limit is what stops a page that never ends.
const BUDGET: u64 = 2_000_000_000;
/// And the time each may take, however few its steps (`interp.time_limit`).
/// A page has a thread of its own, so a long script holds up only that page.
pub const TIME_LIMIT: std::time::Duration = std::time::Duration::from_secs(20);
/// The same once the page has started: clicks and keys wait for what's running.
const LATER_LIMIT: std::time::Duration = std::time::Duration::from_secs(8);

/// How long a page whose requests have had no answers yet is waited for before it's judged.
pub const PATIENCE: std::time::Duration = std::time::Duration::from_secs(8);

struct Listener {
    ty: String,
    f: Value,
    capture: bool,
    once: bool,
    /// Its preventDefault() calls are ignored.
    passive: bool,
}

struct Protos {
    node: Obj,
    /// HTMLElement.prototype (under Element's), and each element interface's own
    /// prototype by tag (HTMLScriptElement.prototype for `script`, …).
    html_element: Obj,
    /// Element interfaces by local name, for HTML's and SVG's namespaces.
    by_tag: HashMap<&'static str, Obj>,
    svg_tags: HashMap<&'static str, Obj>,
    element: Obj,
    svg: Obj,
    mathml: Obj,
    unknown: Obj,
    html_document: Obj,
    xml_document: Obj,
    text: Obj,
    comment: Obj,
    doctype: Obj,
    pi: Obj,
    cdata: Obj,
    fragment: Obj,
    shadow_root: Obj,
    class_list: Obj,
    style: Obj,
    event: Obj,
    /// NodeList.prototype: lists are arrays underneath, with `item()` on top.
    node_list: Obj,
}

pub struct State {
    pub dom: Dom,
    pub url: String,
    pub env: Env,
    /// Style sheets from outside the document (linked sheets), for getComputedStyle.
    pub sheets: Vec<String>,
    /// How scripts measure text when they ask for geometry (the host's fonts, if it set them).
    pub fonts: Option<Rc<dyn crate::Fonts>>,
    /// The last layout made for scripts (getBoundingClientRect, offsetWidth, …).
    geometry: Option<Rc<Geometry>>,
    /// Layout time spent for scripts in the current second, to stop a page that
    /// alternates writes and reads from relaying out without end.
    layout_spent: (std::time::Instant, std::time::Duration),
    listeners: HashMap<NodeId, Vec<Listener>>,
    wrappers: HashMap<NodeId, Value>,
    styles: HashMap<NodeId, Value>,
    datasets: HashMap<NodeId, Value>,
    /// The style (false) and dataset (true) objects by the numbers they're watched under,
    /// so `flush` writes back just those that changed.
    tracked: HashMap<u32, (NodeId, bool)>,
    handlers: HashMap<(NodeId, String), Value>,
    pub focus: Option<NodeId>,
    /// Where the caret is in the focused field (characters from the start).
    pub caret: usize,
    /// The element under the pointer.
    pub hover: Option<NodeId>,
    /// The `:hover` selectors of the page's style sheets, and what they were read from.
    hover_rules: Option<(usize, Rc<Vec<css::Selector>>)>,
    /// A `<select>` that was clicked: the app shows its menu.
    menu: Option<NodeId>,
    /// The 2D contexts' canvases, by `<canvas>`.
    contexts: HashMap<NodeId, crate::canvas::Context>,
    /// Pictures canvases drew, decoded, by URL (None if they didn't load).
    pictures: HashMap<String, Option<std::sync::Arc<crate::canvas::Image>>>,
    /// Web font files fetched for the page (family and URL), and whether Canard could read them.
    font_files: HashMap<String, bool>,
    /// The page moved to a `#fragment` (a link, `location.hash`): scroll there.
    pub scroll_to_anchor: bool,
    pub navigate: Option<Navigation>,
    /// Cookies when the host keeps none (tests, previews).
    cookies: volant_core::cookies::Jar,
    /// The requests and sockets its scripts have under way.
    inbox: net::Inbox,
    /// Its IndexedDB transactions under way.
    idb: HashMap<u32, storage::Open>,
    current_script: Option<NodeId>,
    /// document.readyState while the page loads: 0 loading, 1 interactive,
    /// 2 complete; 3 for a document not loaded through [`Runtime::run_scripts`].
    ready: u8,
    /// False for a page shown with scripting off: none of its scripts, handlers or `javascript:` links run.
    scripting: bool,
    /// Scripts already run (or scheduled), so moving one doesn't run it again.
    ran: std::collections::HashSet<NodeId>,
    host: Rc<dyn Host>,
    loader: Rc<PageLoader>,
    protos: Option<Protos>,
    /// Bumped on every change to the document (so the app knows to lay it out again).
    pub generation: u64,
    computed: HashMap<NodeId, Computed>,
    /// Transitions: the values each transitioning element had at the last look, the
    /// document's generation then, and the event timers of transitions under way.
    trans_seen: HashMap<NodeId, Vec<(&'static str, String)>>,
    trans_gen: u64,
    /// Time spent looking for them in the current second.
    trans_spent: (std::time::Instant, std::time::Duration),
    trans_running: HashMap<(NodeId, &'static str), Vec<u32>>,
    /// The CSS animations each element runs (by name), when last looked at, and
    /// the timers of each one's events still to come.
    anim_seen: HashMap<NodeId, Vec<String>>,
    anim_gen: u64,
    anim_running: HashMap<(NodeId, String), Vec<u32>>,
    /// When each CSS animation running began (on the timers' clock, in ms).
    anim_start: HashMap<(NodeId, String), f64>,
    /// Elements with a `scroll` event on its way.
    scroll_events: std::collections::HashSet<NodeId>,
    /// How far down the window shows the page, and where a script scrolled it to
    /// that the app hasn't heard of yet.
    page_y: f32,
    scrolled_to: Option<f32>,
    page_scroll_event: bool,
    /// What the observers last looked at: (generation, scroll, width, height).
    observed: (u64, f32, f32, f32),
    /// The page's style sheets parsed, and a hash of their text, so they're
    /// parsed again only when they change.
    /// Each document's parsed sheets (the page's, and those of documents in frames), by its root.
    cascade: HashMap<NodeId, (u64, Rc<style::Cascade>)>,
    /// Selector lists scripts have used (see [`parsed_selectors`]).
    selector_cache: HashMap<String, Option<Rc<Vec<css::Selector>>>>,
    /// The document's base URL, for the generation and URL it was worked out at.
    base_cache: RefCell<Option<(u64, String, String)>>,
    /// The page's encoding (document.characterSet), as its loader decoded it.
    pub charset: &'static str,
    lists: LiveLists,
    /// The document each node made by (or adopted into) a document other than
    /// the page's belongs to, where its tree doesn't say.
    owners: HashMap<NodeId, NodeId>,
    /// The URLs of documents other than the page's (those frames loaded).
    doc_urls: HashMap<NodeId, String>,
    /// Documents other than the page's, and their content types.
    documents: HashMap<NodeId, String>,
    /// Nodes mutation observers watch (how many observers each), and whether
    /// the page has live ranges: what tree changes scripts are told about.
    watched: HashMap<NodeId, u32>,
    ranges_live: bool,
    /// The page has defined custom elements: connected tree changes (and
    /// attribute changes on hyphenated elements) go to the registry.
    ce_active: bool,
    /// Each shadow root's adopted style sheets' texts.
    adopted: HashMap<NodeId, Vec<String>>,
    /// Frames' windows: by document, the node standing for the window (as an
    /// event target) and the window's script realm; and each window node's document.
    frame_windows: HashMap<NodeId, (NodeId, u32)>,
    window_docs: HashMap<NodeId, NodeId>,
    /// Each frame realm's iframe and document, and each iframe's current document:
    /// a realm whose document isn't its iframe's current one (or whose iframe
    /// was removed) isn't fully active, and its callbacks don't run.
    realm_frames: HashMap<u32, (NodeId, NodeId)>,
    frame_docs: HashMap<NodeId, NodeId>,
}

impl State {
    /// Whether listeners on `node` may run: not when it's in (or is the window
    /// of) a frame's document that is no longer fully active.
    fn target_active(&self, node: NodeId) -> bool {
        if self.frame_windows.is_empty() || node == WINDOW {
            return true;
        }
        let doc = match self.window_docs.get(&node) {
            Some(&d) => d,
            None => owner_doc(self, node),
        };
        doc == ROOT || self.frame_windows.get(&doc).is_none_or(|w| self.fully_active(w.1))
    }

    /// Whether code from `realm` may run: the page's always; a frame's while
    /// its document is the one shown in an iframe that's in the page.
    fn fully_active(&self, realm: u32) -> bool {
        if realm == 0 {
            return true;
        }
        match self.realm_frames.get(&realm) {
            Some(&(el, doc)) => self.frame_docs.get(&el) == Some(&doc) && connected(&self.dom, el),
            None => true,
        }
    }
}

/// The document a node belongs to: the document at the root of its tree, or
/// (out of the tree) the one that made or last adopted it.
fn owner_doc(s: &State, id: NodeId) -> NodeId {
    let mut r = id;
    loop {
        let p = s.dom.nodes[r as usize].parent;
        if p == r {
            break;
        }
        r = p;
    }
    if matches!(s.dom.nodes[r as usize].data, Data::Document) {
        return r;
    }
    s.owners.get(&r).or_else(|| s.owners.get(&id)).copied().unwrap_or(ROOT)
}

/// Moves a subtree into `doc` (as inserting it into another document's tree does).
fn adopt(st: &S, doc: NodeId, n: NodeId) {
    let mut s = st.borrow_mut();
    let doc = owner_doc(&s, doc);
    let mut all = descendants(&s.dom, n);
    all.push(n);
    for k in all {
        if doc == ROOT {
            s.owners.remove(&k);
        } else {
            s.owners.insert(k, doc);
        }
    }
}

/// Records that `doc` made node `n` (nothing to record for the page's own document).
fn made_by(st: &S, doc: NodeId, n: NodeId) {
    let doc = owner_doc(&st.borrow(), doc);
    if doc != ROOT {
        st.borrow_mut().owners.insert(n, doc);
    }
}

/// The document element: the document's first element child.
fn document_element(dom: &Dom, doc: NodeId) -> Option<NodeId> {
    dom.children(doc).iter().copied().find(|&c| dom.tag(c).is_some_and(|t| !t.starts_with('#')))
}

/// The document element's first child that is one of `tags`.
fn html_child(dom: &Dom, doc: NodeId, tags: &[&str]) -> Option<NodeId> {
    let html = document_element(dom, doc).filter(|&h| dom.tag(h) == Some("html"))?;
    dom.children(html).iter().copied().find(|&c| dom.tag(c).is_some_and(|t| tags.contains(&t)))
}

/// What `getComputedStyle` keeps between calls: the parsed sheets (until
/// they change) and the styles worked out since the document last changed.
struct Computed {
    generation: u64,
    cascade: Rc<style::Cascade>,
    memo: style::Memo,
    /// The elements shown that may have a transition or an animation, once looked for.
    moving: Option<Rc<Vec<(NodeId, Rc<style::Style>)>>>,
}

type S = Rc<RefCell<State>>;

// ------------------------------------------------------------------ URLs

fn scheme_len(s: &str) -> Option<usize> {
    let colon = s.find(':')?;
    let scheme = &s[..colon];
    (!scheme.is_empty() && scheme.chars().next()?.is_ascii_alphabetic() && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))).then_some(colon)
}

fn remove_dots(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let segs: Vec<&str> = path.split('/').collect();
    for (k, seg) in segs.iter().enumerate() {
        let last = k + 1 == segs.len();
        match *seg {
            "." => {
                if last {
                    out.push("");
                }
            }
            ".." => {
                if out.len() > 1 {
                    out.pop();
                }
                if last {
                    out.push("");
                }
            }
            s => out.push(s),
        }
    }
    let j = out.join("/");
    if j.starts_with('/') {
        j
    } else {
        format!("/{j}")
    }
}

/// Resolves `href` against `base` (RFC 3986), keeping fragments.
pub fn resolve_url(base: &str, href: &str) -> String {
    if let Some(u) = volant_core::url::resolve(base, href) {
        return u;
    }
    let h = href.trim();
    if scheme_len(h).is_some() {
        return h.to_string();
    }
    let base_nofrag = base.split('#').next().unwrap_or(base);
    if h.is_empty() {
        return base_nofrag.to_string();
    }
    let Some(sl) = scheme_len(base) else { return h.to_string() };
    let scheme = &base[..sl];
    let after = &base_nofrag[sl + 1..];
    if let Some(rest) = h.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    let (auth, path_q) = match after.strip_prefix("//") {
        Some(a) => {
            let end = a.find(['/', '?']).unwrap_or(a.len());
            (format!("//{}", &a[..end]), &a[end..])
        }
        None => (String::new(), after),
    };
    let (bpath, bquery) = match path_q.find('?') {
        Some(q) => (&path_q[..q], &path_q[q..]),
        None => (path_q, ""),
    };
    if h.starts_with('#') {
        return format!("{scheme}:{auth}{bpath}{bquery}{h}");
    }
    if h.starts_with('?') {
        return format!("{scheme}:{auth}{bpath}{h}");
    }
    let (hpath, tail) = match h.find(['?', '#']) {
        Some(p) => (&h[..p], &h[p..]),
        None => (h, ""),
    };
    let merged = if hpath.starts_with('/') {
        hpath.to_string()
    } else {
        let dir = match bpath.rfind('/') {
            Some(p) => &bpath[..=p],
            None => "/",
        };
        format!("{dir}{hpath}")
    };
    format!("{scheme}:{auth}{}{tail}", remove_dots(&merged))
}

// ------------------------------------------------------------------ DOM helpers

fn is_element(dom: &Dom, id: NodeId) -> bool {
    matches!(&dom.nodes.get(id as usize).map(|n| &n.data), Some(Data::Element { name, .. }) if !name.starts_with('#'))
}

pub const HTML_NS: &str = "http://www.w3.org/1999/xhtml";
const SVG_NS: &str = "http://www.w3.org/2000/svg";
const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";
const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS_NS: &str = "http://www.w3.org/2000/xmlns/";

/// An element's namespace and prefix.
fn ns_of(dom: &Dom, id: NodeId) -> (Option<&str>, Option<&str>) {
    match dom.ns.get(&id) {
        Some((n, p)) => (n.as_deref(), p.as_deref()),
        None => match dom.tag(id) {
            Some("svg") => (Some(SVG_NS), None),
            Some("math") => (Some(MATHML_NS), None),
            _ => (Some(HTML_NS), None),
        },
    }
}

/// Whether the document `id` belongs to is an HTML document (not XML).
fn in_html_doc(s: &State, id: NodeId) -> bool {
    s.documents.get(&owner_doc(s, id)).is_none_or(|t| t == "text/html")
}

/// An element's `tagName`: its qualified name, upper-cased for HTML elements in HTML documents.
fn tag_name(s: &State, id: NodeId) -> String {
    let name = tag_of(&s.dom, id);
    if ns_of(&s.dom, id).0 == Some(HTML_NS) && in_html_doc(s, id) {
        name.to_ascii_uppercase()
    } else {
        name
    }
}

/// Validates and splits a qualified name for `namespace`, as `createElementNS` does.
fn validate_and_extract(namespace: Option<&str>, qname: &str) -> Result<(Option<String>, String), (&'static str, &'static str)> {
    let (prefix, local) = match qname.split_once(':') {
        Some((p, l)) => (Some(p.to_string()), l.to_string()),
        None => (None, qname.to_string()),
    };
    if prefix.as_deref().is_some_and(|p| p.is_empty() || !no_ws_or(p, &['/', '>'])) || !is_element_local_name(&local) {
        return Err(("InvalidCharacterError", "not a valid qualified name"));
    }
    let bad = (prefix.is_some() && namespace.is_none())
        || (prefix.as_deref() == Some("xml") && namespace != Some(XML_NS))
        || ((qname == "xmlns" || prefix.as_deref() == Some("xmlns")) && namespace != Some(XMLNS_NS))
        || (namespace == Some(XMLNS_NS) && qname != "xmlns" && prefix.as_deref() != Some("xmlns"));
    if bad {
        return Err(("NamespaceError", "the name doesn't fit the namespace"));
    }
    Ok((prefix, local))
}

fn tag_of(dom: &Dom, id: NodeId) -> String {
    dom.tag(id).unwrap_or("").to_string()
}

fn attrs_mut(dom: &mut Dom, id: NodeId) -> Option<&mut Vec<(Box<str>, String)>> {
    match &mut dom.nodes.get_mut(id as usize)?.data {
        Data::Element { attrs, .. } => Some(attrs),
        _ => None,
    }
}

fn set_attr(dom: &mut Dom, id: NodeId, k: &str, v: &str) {
    dom.version.1 = dom.version.1.wrapping_add(1);
    if dom.log.is_some() {
        let old = dom.attr(id, k).map(|s| s.to_string());
        if let Some(log) = dom.log.as_mut() {
            log.push(Change::Attr { node: id, name: k.into(), old });
        }
    }
    if let Some(attrs) = attrs_mut(dom, id) {
        match attrs.iter_mut().find(|(a, _)| &**a == k) {
            Some(slot) => slot.1 = v.to_string(),
            None => attrs.push((k.into(), v.to_string())),
        }
    }
}

fn remove_attr(dom: &mut Dom, id: NodeId, k: &str) {
    dom.version.1 = dom.version.1.wrapping_add(1);
    if dom.log.is_some() {
        if let Some(old) = dom.attr(id, k).map(|s| s.to_string()) {
            if let Some(log) = dom.log.as_mut() {
                log.push(Change::Attr { node: id, name: k.into(), old: Some(old) });
            }
        }
    }
    if let Some(attrs) = attrs_mut(dom, id) {
        attrs.retain(|(a, _)| &**a != k);
    }
    if let Some(list) = dom.attr_ns.get_mut(&id) {
        list.retain(|(a, _, _)| &**a != k);
    }
}

/// An attribute's (namespace, prefix, local name), from its qualified name.
fn attr_name_parts<'a>(dom: &'a Dom, id: NodeId, k: &'a str) -> (Option<&'a str>, Option<&'a str>, &'a str) {
    match dom.attr_ns.get(&id).and_then(|l| l.iter().find(|(a, _, _)| &**a == k)) {
        Some((_, ns, Some(p))) => (Some(&**ns), Some(&**p), k.strip_prefix(&**p).and_then(|r| r.strip_prefix(':')).unwrap_or(k)),
        Some((_, ns, None)) => (Some(&**ns), None, k),
        None => (None, None, k),
    }
}

/// The qualified name of `id`'s attribute in `ns` named `local`, if it has one.
fn attr_by_ns(dom: &Dom, id: NodeId, ns: Option<&str>, local: &str) -> Option<String> {
    let Data::Element { attrs, .. } = &dom.nodes[id as usize].data else { return None };
    attrs.iter().map(|(k, _)| &**k).find(|k| {
        let (n, _, l) = attr_name_parts(dom, id, k);
        n == ns && l == local
    }).map(str::to_string)
}

/// `setAttribute` and friends lower-case names only on HTML elements in HTML documents.
fn attr_key(s: &State, id: NodeId, k: std::rc::Rc<str>) -> String {
    let html = match s.dom.ns.get(&id) {
        None => true,
        Some((ns, _)) => ns.as_deref() == Some(HTML_NS) && in_html_doc(s, id),
    };
    if html { k.to_ascii_lowercase() } else { k.to_string() }
}

fn new_node(dom: &mut Dom, data: Data) -> NodeId {
    let id = dom.nodes.len() as NodeId;
    dom.nodes.push(Node { parent: id, children: Vec::new(), data });
    id
}

fn detach(dom: &mut Dom, id: NodeId) {
    let p = dom.nodes[id as usize].parent;
    if p != id {
        if dom.log.is_some() {
            let kids = &dom.nodes[p as usize].children;
            let at = kids.iter().position(|&c| c == id).unwrap_or(0);
            let (prev, next) = (at.checked_sub(1).map(|k| kids[k]), kids.get(at + 1).copied());
            if let Some(log) = dom.log.as_mut() {
                log.push(Change::Removed { parent: p, node: id, index: at as u32, prev, next });
            }
        }
        dom.version.0 = dom.version.0.wrapping_add(1);
        dom.nodes[p as usize].children.retain(|&c| c != id);
        dom.nodes[id as usize].parent = id;
    }
}

fn is_inclusive_ancestor(dom: &Dom, anc: NodeId, mut id: NodeId) -> bool {
    loop {
        if id == anc {
            return true;
        }
        let p = dom.nodes[id as usize].parent;
        if p == id {
            return false;
        }
        id = p;
    }
}

fn connected(dom: &Dom, id: NodeId) -> bool {
    // (Through shadow roots to their hosts.)
    let mut r = tree_root(dom, id);
    while let Some(&h) = dom.shadow.hosts.get(&r) {
        r = tree_root(dom, h);
    }
    r == ROOT
}

/// `a` as seen from `b` (DOM's retargeting): while `a` is in a shadow tree
/// `b` isn't inside, its host.
fn retarget(dom: &Dom, mut a: NodeId, b: NodeId) -> NodeId {
    loop {
        let r = tree_root(dom, a);
        let Some(&h) = dom.shadow.hosts.get(&r) else { return a };
        // Is r one of b's tree roots (b's, its host's, and so on)?
        let mut br = tree_root(dom, b);
        loop {
            if br == r {
                return a;
            }
            match dom.shadow.hosts.get(&br) {
                Some(&bh) => br = tree_root(dom, bh),
                None => break,
            }
        }
        a = h;
    }
}

/// Inserts `child` into `parent` before `before` (or at the end); fragments insert their children.
/// DOM's "ensure pre-insert validity" (and the replace variant, when `replacing`):
/// the DOMException name and message for an insertion the DOM can't make.
fn check_insert(dom: &Dom, parent: NodeId, node: NodeId, before: Option<NodeId>, replacing: bool) -> Result<(), (&'static str, &'static str)> {
    let kind = |id: NodeId| match &dom.nodes[id as usize].data {
        Data::Document => 'D',
        Data::Text(_) | Data::CData(_) => 'T',
        Data::Comment(_) | Data::Pi { .. } => 'C',
        Data::Doctype { .. } => 'Y',
        Data::Element { name, .. } if &**name == FRAGMENT => 'F',
        Data::Element { .. } => 'E',
    };
    let hierarchy = |m| Err(("HierarchyRequestError", m));
    let pk = kind(parent);
    if matches!(pk, 'T' | 'C' | 'Y') {
        return hierarchy("this node can't have children");
    }
    if is_inclusive_ancestor(dom, node, parent) {
        return hierarchy("the new child contains the parent");
    }
    if let Some(b) = before {
        if dom.nodes[b as usize].parent != parent || b == parent {
            return Err(("NotFoundError", if replacing { "the node to replace isn't a child of this node" } else { "the node to insert before isn't a child of this node" }));
        }
    }
    let nk = kind(node);
    if nk == 'D' {
        return hierarchy("a document can't be inserted");
    }
    if nk == 'Y' && pk != 'D' {
        return hierarchy("a doctype can only be in a document");
    }
    if pk == 'D' {
        let elements = |id: NodeId| dom.children(id).iter().filter(|&&c| kind(c) == 'E').count();
        // Element children of the document other than the one being replaced.
        let others = dom.children(parent).iter().filter(|&&c| kind(c) == 'E' && !(replacing && Some(c) == before)).count();
        let kids = dom.children(parent);
        let at = before.and_then(|b| kids.iter().position(|&k| k == b));
        // Is there a doctype at or after the reference child (skipping it when it's being replaced)?
        let doctype_after = at.map(|p| kids[p + replacing as usize..].iter().any(|&k| kind(k) == 'Y')).unwrap_or(false);
        let element_before = match at {
            Some(p) => kids[..p].iter().any(|&k| kind(k) == 'E'),
            None => others > 0,
        };
        match nk {
            'T' => return hierarchy("a document can't hold text"),
            'F' => {
                if dom.children(node).iter().any(|&c| kind(c) == 'T') || elements(node) > 1 {
                    return hierarchy("a document can only have one element");
                }
                if elements(node) == 1 && (others > 0 || doctype_after) {
                    return hierarchy("the document already has an element");
                }
            }
            'E' if others > 0 || doctype_after => return hierarchy("the document already has an element"),
            'Y' => {
                if kids.iter().any(|&k| kind(k) == 'Y' && !(replacing && Some(k) == before)) || element_before {
                    return hierarchy("the document can't take a doctype there");
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn insert(dom: &mut Dom, parent: NodeId, child: NodeId, before: Option<NodeId>) -> Result<(), &'static str> {
    if is_inclusive_ancestor(dom, child, parent) {
        return Err("the new child contains the parent");
    }
    let moving: Vec<NodeId> = if dom.tag(child) == Some(FRAGMENT) { dom.nodes[child as usize].children.clone() } else { vec![child] };
    for c in moving {
        detach(dom, c);
        dom.version.0 = dom.version.0.wrapping_add(1);
        let kids = &mut dom.nodes[parent as usize].children;
        let at = before.and_then(|b| kids.iter().position(|&k| k == b)).unwrap_or(kids.len());
        kids.insert(at, c);
        dom.nodes[c as usize].parent = parent;
        if dom.log.is_some() {
            let kids = &dom.nodes[parent as usize].children;
            let (prev, next) = (at.checked_sub(1).map(|k| kids[k]), kids.get(at + 1).copied());
            if let Some(log) = dom.log.as_mut() {
                log.push(Change::Inserted { parent, node: c, index: at as u32, prev, next });
            }
        }
    }
    Ok(())
}

fn set_text(dom: &mut Dom, id: NodeId, text: &str) {
    match &mut dom.nodes[id as usize].data {
        Data::Text(t) | Data::Comment(t) | Data::Pi { data: t, .. } | Data::CData(t) => {
            let old = std::mem::replace(t, text.to_string());
            if let Some(log) = dom.log.as_mut() {
                log.push(Change::Data { node: id, old });
            }
            return;
        }
        Data::Doctype { .. } => return,
        _ => {}
    }
    for c in dom.nodes[id as usize].children.clone() {
        detach(dom, c);
    }
    if !text.is_empty() {
        let t = new_node(dom, Data::Text(text.to_string()));
        let _ = insert(dom, id, t, None);
    }
}

/// Copies a node (and its subtree when `deep`) within the document.
fn clone_node(dom: &mut Dom, id: NodeId, deep: bool) -> NodeId {
    // A copy is new: nothing can be watching it while it's built.
    let log = dom.log.take();
    let copy = clone_inner(dom, id, deep);
    dom.log = log;
    copy
}

fn clone_inner(dom: &mut Dom, id: NodeId, deep: bool) -> NodeId {
    let data = match &dom.nodes[id as usize].data {
        other => other.clone(),
    };
    let copy = new_node(dom, data);
    if let Some(ns) = dom.ns.get(&id).cloned() {
        dom.ns.insert(copy, ns);
    }
    if let Some(a) = dom.attr_ns.get(&id).cloned() {
        dom.attr_ns.insert(copy, a);
    }
    // An input's copy has its value and checkedness; a textarea's its value.
    if let Some(l) = dom.live.get(&id).filter(|_| matches!(dom.tag(id), Some("input" | "textarea"))).cloned() {
        dom.live.insert(copy, html::Live { selected: None, ..l });
    }
    // A clonable shadow root is copied with its host (deep or not).
    if let Some(&r) = dom.shadow.roots.get(&id).filter(|&&r| dom.attr(r, "clonable").is_some()) {
        let rc = new_node(dom, dom.nodes[r as usize].data.clone());
        for c in dom.nodes[r as usize].children.clone() {
            let cc = clone_inner(dom, c, true);
            let _ = insert(dom, rc, cc, None);
        }
        dom.shadow.roots.insert(copy, rc);
        dom.shadow.hosts.insert(rc, copy);
    }
    if deep {
        for c in dom.nodes[id as usize].children.clone() {
            let cc = clone_inner(dom, c, true);
            let _ = insert(dom, copy, cc, None);
        }
        // A template's copy gets a copy of its contents.
        if let Some(&f) = dom.contents.get(&id) {
            let cf = clone_inner(dom, f, true);
            dom.contents.insert(copy, cf);
        }
    }
    copy
}

/// Parses `h` as the content of `ctx`, as `innerHTML` does (a fragment or
/// document stands for a body).
fn parse_in(dom: &Dom, ctx: NodeId, h: &str) -> Dom {
    let ns = dom.ns.get(&ctx).and_then(|n| n.0.as_deref());
    let name = match dom.tag(ctx) {
        Some(FRAGMENT | SHADOW_ROOT) | None => "body",
        Some(t) => t,
    };
    html::parse_fragment(h, name, ns)
}

/// Whether `id` is an HTML `<template>`.
fn is_template(dom: &Dom, id: NodeId) -> bool {
    dom.tag(id) == Some("template") && dom.ns.get(&id).is_none_or(|n| n.0.as_deref().is_none_or(|u| u == "http://www.w3.org/1999/xhtml"))
}

/// A template's contents fragment (made empty the first time it's asked for).
fn contents_of(dom: &mut Dom, template: NodeId) -> NodeId {
    if let Some(&f) = dom.contents.get(&template) {
        return f;
    }
    let f = new_node(dom, Data::Element { name: FRAGMENT.into(), attrs: Vec::new() });
    dom.contents.insert(template, f);
    f
}

/// Copies a parsed fragment into the document under a new fragment node.
/// Scripts made by the fragment parser (`innerHTML` and friends) or by
/// DOMParser are "already started": they never run, even once inserted.
/// (React makes its script elements this way so they stay inert.)
fn mark_started(s: &mut State, frag: NodeId) {
    for n in descendants(&s.dom, frag) {
        if s.dom.tag(n) == Some("script") {
            s.ran.insert(n);
        }
    }
}

fn import(dom: &mut Dom, src: &Dom) -> NodeId {
    fn copy(dom: &mut Dom, src: &Dom, sid: NodeId, parent: NodeId) {
        let data = match &src.nodes[sid as usize].data {
            Data::Element { name, attrs } => Data::Element { name: name.clone(), attrs: attrs.clone() },
            Data::Text(t) => Data::Text(t.clone()),
            Data::Document => return,
            other => other.clone(),
        };
        let id = new_node(dom, data);
        if let Some(ns) = src.ns.get(&sid) {
            dom.ns.insert(id, ns.clone());
        }
        if let Some(a) = src.attr_ns.get(&sid) {
            dom.attr_ns.insert(id, a.clone());
        }
        let _ = insert(dom, parent, id, None);
        for &c in src.children(sid) {
            copy(dom, src, c, id);
        }
        if let Some(&f) = src.contents.get(&sid) {
            let frag = new_node(dom, Data::Element { name: FRAGMENT.into(), attrs: Vec::new() });
            for &c in src.children(f) {
                copy(dom, src, c, frag);
            }
            dom.contents.insert(id, frag);
        }
    }
    let log = dom.log.take();
    let frag = new_node(dom, Data::Element { name: FRAGMENT.into(), attrs: Vec::new() });
    for &c in src.children(ROOT) {
        copy(dom, src, c, frag);
    }
    dom.log = log;
    frag
}

/// Makes sure there's an `html` with a `head` and a `body`, as browsers always build.
fn ensure_structure(dom: &mut Dom) {
    let el = |name: &str| Data::Element { name: name.into(), attrs: Vec::new() };
    let html = match dom.find("html") {
        Some(h) => h,
        None => {
            let h = new_node(dom, el("html"));
            // The doctype (and comments before the first element) stay with the document.
            let kids = dom.children(ROOT).to_vec();
            let lead = kids.iter().take_while(|&&c| matches!(dom.nodes[c as usize].data, Data::Doctype { .. } | Data::Comment(_))).count();
            for &c in &kids[lead..] {
                let _ = insert(dom, h, c, None);
            }
            let _ = insert(dom, ROOT, h, None);
            h
        }
    };
    let head = match dom.find("head") {
        Some(h) => h,
        None => {
            let h = new_node(dom, el("head"));
            let first = dom.children(html).first().copied();
            let _ = insert(dom, html, h, first);
            h
        }
    };
    if dom.find("body").is_none() {
        let b = new_node(dom, el("body"));
        let head_like = |d: &Dom, n: NodeId| matches!(d.tag(n), Some("title" | "meta" | "link" | "base")) || matches!(&d.nodes[n as usize].data, Data::Text(t) if t.trim().is_empty());
        for c in dom.children(html).to_vec() {
            if c == head {
                continue;
            }
            if head_like(dom, c) {
                let _ = insert(dom, head, c, None);
            } else {
                let _ = insert(dom, b, c, None);
            }
        }
        let _ = insert(dom, html, b, None);
    } else {
        // Head content written before `<body>` without a `<head>` tag goes
        // into the head the parser implied (`<title>…<body>`).
        let head_like = |d: &Dom, n: NodeId| {
            matches!(d.tag(n), Some("title" | "meta" | "link" | "base" | "style" | "script" | "noscript" | "template"))
                || matches!(&d.nodes[n as usize].data, Data::Text(t) if t.trim().is_empty())
                || matches!(&d.nodes[n as usize].data, Data::Comment(_))
        };
        let kids = dom.children(html).to_vec();
        if let Some(at) = kids.iter().position(|&c| c == head) {
            for &c in &kids[at + 1..] {
                if !head_like(dom, c) {
                    break;
                }
                let _ = insert(dom, head, c, None);
            }
        }
    }
}

const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"];

fn serialize(dom: &Dom, id: NodeId, out: &mut String) {
    serialize_in(dom, id, out, None)
}

/// Which shadow roots `getHTML()` writes out as declarative templates.
struct Shadows<'a> {
    serializable: bool,
    roots: &'a [NodeId],
}

/// `id`'s shadow root as a `<template shadowrootmode>`, when `sh` asks for it.
fn shadow_template(dom: &Dom, id: NodeId, out: &mut String, sh: &Shadows) {
    let Some(&r) = dom.shadow.roots.get(&id) else { return };
    if !(sh.roots.contains(&r) || sh.serializable && dom.attr(r, "serializable").is_some()) {
        return;
    }
    out.push_str("<template shadowrootmode=\"");
    out.push_str(dom.attr(r, "mode").unwrap_or("open"));
    out.push('"');
    for (a, t) in [("delegatesfocus", " shadowrootdelegatesfocus=\"\""), ("serializable", " shadowrootserializable=\"\""), ("slotassignment", " shadowrootslotassignment=\"manual\""), ("clonable", " shadowrootclonable=\"\"")] {
        if dom.attr(r, a).is_some() {
            out.push_str(t);
        }
    }
    out.push('>');
    for &c in dom.children(r) {
        serialize_in(dom, c, out, Some(sh));
    }
    out.push_str("</template>");
}

fn serialize_in(dom: &Dom, id: NodeId, out: &mut String, sh: Option<&Shadows>) {
    match &dom.nodes[id as usize].data {
        Data::Text(t) => {
            let raw = matches!(dom.tag(dom.parent(id)), Some("script" | "style"));
            if raw {
                out.push_str(t);
            } else {
                html::escape_into(t, out, false);
            }
        }
        Data::Comment(t) => {
            out.push_str("<!--");
            out.push_str(t);
            out.push_str("-->");
        }
        Data::Doctype { name, .. } => {
            out.push_str("<!DOCTYPE ");
            out.push_str(name);
            out.push('>');
        }
        Data::CData(t) => {
            out.push_str("<![CDATA[");
            out.push_str(t);
            out.push_str("]]>");
        }
        Data::Pi { target, data } => {
            out.push_str("<?");
            out.push_str(target);
            out.push(' ');
            out.push_str(data);
            out.push('>');
        }
        Data::Element { name, attrs } if &**name != FRAGMENT => {
            out.push('<');
            out.push_str(name);
            for (k, v) in attrs {
                out.push(' ');
                out.push_str(k);
                out.push_str("=\"");
                html::escape_into(v, out, true);
                out.push('"');
            }
            out.push('>');
            if VOID.contains(&&**name) {
                return;
            }
            if let Some(sh) = sh {
                shadow_template(dom, id, out, sh);
            }
            for &c in dom.children(dom.contents.get(&id).copied().unwrap_or(id)) {
                serialize_in(dom, c, out, sh);
            }
            out.push_str("</");
            out.push_str(name);
            out.push('>');
        }
        _ => {
            for &c in dom.children(id) {
                serialize_in(dom, c, out, sh);
            }
        }
    }
}

fn inner_html(dom: &Dom, id: NodeId) -> String {
    let mut out = String::new();
    for &c in dom.children(dom.contents.get(&id).copied().unwrap_or(id)) {
        serialize(dom, c, &mut out);
    }
    out
}

/// A document's URL: the page's, a frame's, or about:blank.
fn doc_url(s: &State, doc: NodeId) -> String {
    if doc == ROOT {
        s.url.clone()
    } else {
        s.doc_urls.get(&doc).cloned().unwrap_or_else(|| "about:blank".into())
    }
}

/// The document's base URL: its first `<base href>`, resolved against its URL.
pub fn base_url(dom: &Dom, url: &str) -> String {
    base_url_in(dom, ROOT, url)
}

fn base_url_in(dom: &Dom, doc: NodeId, url: &str) -> String {
    let mut stack: Vec<NodeId> = dom.children(doc).iter().rev().copied().collect();
    while let Some(n) = stack.pop() {
        if dom.tag(n) == Some("base") {
            if let Some(h) = dom.attr(n, "href") {
                return volant_core::url::resolve(url, h).unwrap_or_else(|| url.to_string());
            }
        }
        stack.extend(dom.children(n).iter().rev());
    }
    url.to_string()
}

impl State {
    /// [`base_url`] for the page, worked out again only after a change.
    fn base(&self) -> String {
        let mut c = self.base_cache.borrow_mut();
        if let Some((g, u, b)) = &*c {
            if *g == self.generation && *u == self.url {
                return b.clone();
            }
        }
        let b = base_url(&self.dom, &self.url);
        *c = Some((self.generation, self.url.clone(), b.clone()));
        b
    }
}

/// Descendants of `id` in document order (not `id` itself).
/// A node's descendants in tree order, walked as they're asked for.
struct Descendants<'a> {
    dom: &'a Dom,
    stack: Vec<NodeId>,
}

impl<'a> Descendants<'a> {
    fn new(dom: &'a Dom, id: NodeId) -> Self {
        Descendants { dom, stack: dom.children(id).iter().rev().copied().collect() }
    }
}

impl Iterator for Descendants<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        let n = self.stack.pop()?;
        self.stack.extend(self.dom.children(n).iter().rev());
        Some(n)
    }
}

/// A selector list as scripts give it, parsed once and kept: None when it
/// isn't valid, empty when it's valid but Canard can't match it.
fn parsed_selectors(st: &S, text: &str) -> Option<Rc<Vec<css::Selector>>> {
    if let Some(v) = st.borrow().selector_cache.get(text) {
        return v.clone();
    }
    let v = if selector_syntax_error(text) { None } else { Some(Rc::new(selector_list(text).unwrap_or_default())) };
    let mut s = st.borrow_mut();
    if s.selector_cache.len() > 1000 {
        s.selector_cache.clear();
    }
    s.selector_cache.insert(text.to_string(), v.clone());
    v
}

fn descendants(dom: &Dom, id: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack: Vec<NodeId> = dom.children(id).iter().rev().copied().collect();
    while let Some(n) = stack.pop() {
        out.push(n);
        stack.extend(dom.children(n).iter().rev());
    }
    out
}

/// Splits a selector list at top-level commas.
fn selector_list(text: &str) -> Option<Vec<css::Selector>> {
    let mut parts = Vec::new();
    let (mut start, mut quote) = (0usize, None);
    let mut open: Vec<char> = Vec::new();
    let mut escaped = false;
    for (k, c) in text.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match (quote, c) {
            (_, '\\') => escaped = true,
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => open.push(')'),
            (None, '[') => open.push(']'),
            (None, ')' | ']') => {
                open.pop();
            }
            (None, ',') if open.is_empty() => {
                parts.push(&text[start..k]);
                start = k + 1;
            }
            _ => {}
        }
    }
    // What's still open at the end is closed there, as CSS does at the end of a style sheet.
    let closed;
    if quote.is_some() || !open.is_empty() {
        let mut t = text[start..].to_string();
        t.extend(quote);
        t.extend(open.iter().rev());
        closed = t;
        parts.push(&closed);
    } else {
        parts.push(&text[start..]);
    }
    parts.iter().map(|p| css::parse_selector(p.trim())).collect()
}

/// Pseudo-classes and pseudo-elements CSS defines: a selector naming one
/// Canard can't match yet is valid (it matches nothing); any other name is
/// a syntax error.
const KNOWN_PSEUDO_CLASSES: &[&str] = &[
    "active", "any-link", "autofill", "blank", "buffering", "checked", "closed", "current", "default", "defined", "dir", "disabled", "empty", "enabled",
    "first", "first-child", "first-of-type", "focus", "focus-visible", "focus-within", "fullscreen", "future", "has", "host", "host-context", "hover",
    "in-range", "indeterminate", "invalid", "is", "lang", "last-child", "last-of-type", "left", "link", "local-link", "matches", "modal", "muted", "not",
    "nth-child", "nth-col", "nth-last-child", "nth-last-col", "nth-last-of-type", "nth-of-type", "only-child", "only-of-type", "open", "optional",
    "out-of-range", "past", "paused", "picture-in-picture", "placeholder-shown", "playing", "popover-open", "read-only", "read-write", "required", "right",
    "root", "scope", "seeking", "stalled", "state", "target", "target-within", "user-invalid", "user-valid", "valid", "visited", "volume-locked", "where",
    "before", "after", "first-letter", "first-line",
];
const KNOWN_PSEUDO_ELEMENTS: &[&str] = &[
    "after", "backdrop", "before", "checkmark", "column", "cue", "details-content", "file-selector-button", "first-letter", "first-line", "grammar-error",
    "highlight", "marker", "part", "picker", "picker-icon", "placeholder", "scroll-button", "scroll-marker", "scroll-marker-group", "selection", "slotted",
    "spelling-error", "target-text", "view-transition", "view-transition-group", "view-transition-image-pair", "view-transition-new", "view-transition-old",
];

/// Whether a selector list is malformed (the DOM throws SyntaxError), as
/// opposed to valid but beyond what Canard matches.
fn selector_syntax_error(text: &str) -> bool {
    let c: Vec<char> = text.chars().collect();
    let n = c.len();
    let ident_start = |ch: char| ch.is_alphabetic() || ch == '_' || ch == '\\' || !ch.is_ascii();
    let name_char = |ch: char| ch.is_alphanumeric() || ch == '_' || ch == '-' || !ch.is_ascii();
    // Reads an identifier at i (CSS: optional '-', then a start char, or '--'); its end, if any.
    let ident = |i: usize| -> Option<usize> {
        let mut j = i;
        if c.get(j) == Some(&'-') {
            j += 1;
            if c.get(j) == Some(&'-') {
                j += 1;
            } else if !c.get(j).is_some_and(|&ch| ident_start(ch)) {
                return None;
            }
        } else if !c.get(j).is_some_and(|&ch| ident_start(ch)) {
            return None;
        }
        while j < n && (name_char(c[j]) || c[j] == '\\') {
            if c[j] == '\\' {
                j += 1;
                // A hex escape: up to six hex digits and one white space after.
                let start = j;
                while j < n && j - start < 6 && c[j].is_ascii_hexdigit() {
                    j += 1;
                }
                if j > start {
                    if j < n && c[j].is_whitespace() {
                        j += 1;
                    }
                    continue;
                }
            }
            j += 1;
        }
        Some(j.min(n))
    };
    // A bracketed or parenthesised run from i (at the opener): the index after its closer.
    let close = |i: usize, open: char, shut: char| -> Option<usize> {
        let (mut depth, mut j, mut quote) = (0, i, None::<char>);
        while j < n {
            let ch = c[j];
            match quote {
                Some(q) if ch == q => quote = None,
                Some(_) if ch == '\\' => j += 1,
                Some(_) => {}
                None if ch == '"' || ch == '\'' => quote = Some(ch),
                None if ch == '\\' => j += 1,
                None if ch == open => depth += 1,
                None if ch == shut => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(j + 1);
                    }
                }
                None => {}
            }
            j += 1;
        }
        // The end of the text closes what's open (as CSS's end of file does).
        Some(n + 1)
    };
    let mut i = 0;
    let mut compound = false; // something since the last combinator
    let mut explicit = false; // a > + ~ waiting for its right side
    let mut empty_part = true;
    while i < n {
        let ch = c[i];
        match ch {
            _ if ch.is_whitespace() => i += 1,
            ',' => {
                if empty_part || explicit {
                    return true;
                }
                empty_part = true;
                compound = false;
                i += 1;
            }
            '>' | '+' | '~' => {
                if explicit || !compound {
                    return true;
                }
                explicit = true;
                compound = false;
                i += 1;
            }
            '*' | '|' => {
                // Type selectors with namespaces: `*|x`, `|x` are fine; no prefixes are declared.
                let mut j = if ch == '*' { i + 1 } else { i };
                if c.get(j) == Some(&'|') && c.get(j + 1) != Some(&'=') {
                    j += 1;
                    if c.get(j) == Some(&'*') {
                        j += 1;
                    } else {
                        match ident(j) {
                            Some(e) => j = e,
                            None => return true,
                        }
                    }
                } else if ch == '|' {
                    return true;
                }
                i = j;
                compound = true;
                explicit = false;
                empty_part = false;
            }
            '#' | '.' => match ident(i + 1) {
                Some(e) => {
                    i = e;
                    compound = true;
                    explicit = false;
                    empty_part = false;
                }
                None => return true,
            },
            '[' => {
                let Some(e) = close(i, '[', ']') else { return true };
                let inner: String = c[i + 1..(e - 1).min(n)].iter().collect();
                if attr_syntax_error(inner.trim()) {
                    return true;
                }
                i = e;
                compound = true;
                explicit = false;
                empty_part = false;
            }
            ':' => {
                let double = c.get(i + 1) == Some(&':');
                let start = if double { i + 2 } else { i + 1 };
                let Some(e) = ident(start) else { return true };
                let name: String = c[start..e].iter().collect::<String>().to_ascii_lowercase();
                let known = if double { KNOWN_PSEUDO_ELEMENTS.contains(&name.as_str()) } else { KNOWN_PSEUDO_CLASSES.contains(&name.as_str()) };
                if !known && !name.starts_with('-') {
                    return true;
                }
                i = e;
                if c.get(i) == Some(&'(') {
                    let Some(e) = close(i, '(', ')') else { return true };
                    // Selector lists inside: checked the same way.
                    if !double && matches!(name.as_str(), "not" | "is" | "where" | "matches") {
                        let inner: String = c[i + 1..(e - 1).min(n)].iter().collect();
                        if !(matches!(name.as_str(), "is" | "where") && inner.trim().is_empty()) && selector_syntax_error(&inner) {
                            return true;
                        }
                    }
                    i = e;
                }
                compound = true;
                explicit = false;
                empty_part = false;
            }
            _ if ident_start(ch) || ch == '-' => {
                let Some(e) = ident(i) else { return true };
                i = e;
                if c.get(i) == Some(&'|') && c.get(i + 1) != Some(&'=') {
                    return true; // an undeclared namespace prefix
                }
                compound = true;
                explicit = false;
                empty_part = false;
            }
            _ => return true,
        }
    }
    empty_part || explicit
}

/// An attribute selector's inside: `name`, `ns|name`, then an optional
/// operator, value and case flag.
fn attr_syntax_error(s: &str) -> bool {
    let c: Vec<char> = s.chars().collect();
    let n = c.len();
    let name_char = |ch: char| ch.is_alphanumeric() || ch == '_' || ch == '-' || !ch.is_ascii();
    let mut i = 0;
    let read_name = |i: &mut usize| -> bool {
        let start = *i;
        while *i < n && (name_char(c[*i]) || c[*i] == '\\') {
            if c[*i] == '\\' {
                *i += 1;
            }
            *i += 1;
        }
        *i > start && !c[start].is_ascii_digit()
    };
    if c.first() == Some(&'*') || c.first() == Some(&'|') {
        // `*|name` or `|name`.
        i = if c[0] == '*' { 1 } else { 0 };
        if c.get(i) != Some(&'|') || c.get(i + 1) == Some(&'=') {
            return true;
        }
        i += 1;
        if !read_name(&mut i) {
            return true;
        }
    } else {
        if !read_name(&mut i) {
            return true;
        }
        if c.get(i) == Some(&'|') && c.get(i + 1) != Some(&'=') {
            return true; // an undeclared namespace prefix
        }
    }
    while i < n && c[i].is_whitespace() {
        i += 1;
    }
    if i == n {
        return false;
    }
    // The operator.
    if c[i] != '=' {
        if !matches!(c[i], '~' | '|' | '^' | '$' | '*') || c.get(i + 1) != Some(&'=') {
            return true;
        }
        i += 1;
    }
    i += 1;
    while i < n && c[i].is_whitespace() {
        i += 1;
    }
    if i == n {
        return true;
    }
    // The value: a string or an identifier.
    if c[i] == '"' || c[i] == '\'' {
        let q = c[i];
        i += 1;
        while i < n && c[i] != q {
            if c[i] == '\\' {
                i += 1;
            }
            i += 1;
        }
        if i >= n {
            return false; // an unclosed string ends at the bracket
        }
        i += 1;
    } else {
        let start = i;
        if c[i] == '-' {
            i += 1;
        }
        if i < n && c[i].is_ascii_digit() {
            return true;
        }
        while i < n && (name_char(c[i]) || c[i] == '\\') {
            if c[i] == '\\' {
                i += 1;
            }
            i += 1;
        }
        if i == start {
            return true;
        }
    }
    while i < n && c[i].is_whitespace() {
        i += 1;
    }
    if i < n && matches!(c[i], 'i' | 'I' | 's' | 'S') {
        i += 1;
        while i < n && c[i].is_whitespace() {
            i += 1;
        }
    }
    i != n
}

fn matches_any(dom: &Dom, id: NodeId, sels: &[css::Selector]) -> bool {
    // A selector of a pseudo-element (::before, ::first-letter) matches no element.
    is_element(dom, id) && sels.iter().any(|s| s.element.is_none() && style::matches(dom, id, s))
}

fn camel(kebab: &str) -> String {
    let mut out = String::new();
    let mut up = false;
    for c in kebab.trim_start_matches('-').chars() {
        if c == '-' {
            up = true;
        } else if up {
            out.extend(c.to_uppercase());
            up = false;
        } else {
            out.push(c);
        }
    }
    if kebab.starts_with("--") {
        return kebab.to_string();
    }
    out
}

fn kebab(camel: &str) -> String {
    if camel.starts_with("--") {
        return camel.to_string();
    }
    if camel == "cssFloat" {
        return "float".to_string();
    }
    let mut out = String::new();
    for c in camel.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    if out.starts_with("webkit-") || out.starts_with("moz-") || out.starts_with("ms-") {
        out.insert(0, '-');
    }
    out
}

// ------------------------------------------------------------------ JS glue

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or(Value::Undefined)
}

fn str_val(s: &str) -> Value {
    Value::Str(s.into())
}

fn hidden(o: &Obj, k: &str) -> Option<Value> {
    match o.borrow().get_own(k) {
        Some(Slot::Data(v)) => Some(v.clone()),
        _ => None,
    }
}

/// The node behind a wrapper (or the document for `window` calls).
pub fn node_of(v: &Value) -> Option<NodeId> {
    match v {
        Value::Obj(o) => match hidden(o, "\0node") {
            Some(Value::Num(n)) => Some(n as NodeId),
            _ => None,
        },
        _ => None,
    }
}

/// The prototype a node's wrapper starts with: its interface's, as in browsers.
fn proto_for(st: &S, id: NodeId) -> Obj {
    let s = st.borrow();
    let p = s.protos.as_ref().expect("protos");
    match &s.dom.nodes[id as usize].data {
        Data::Document if s.documents.get(&id).is_some_and(|t| t != "text/html") => p.xml_document.clone(),
        Data::Document => p.html_document.clone(),
        Data::Text(_) => p.text.clone(),
        Data::Comment(_) => p.comment.clone(),
        Data::Doctype { .. } => p.doctype.clone(),
        Data::Pi { .. } => p.pi.clone(),
        Data::CData(_) => p.cdata.clone(),
        Data::Element { name, .. } if &**name == FRAGMENT => p.fragment.clone(),
        Data::Element { name, .. } if &**name == SHADOW_ROOT => p.shadow_root.clone(),
        Data::Element { name, .. } if name.starts_with('#') => p.node.clone(),
        Data::Element { name, .. } => {
            let (ns, prefix) = ns_of(&s.dom, id);
            let local = if prefix.is_some() { name.split_once(':').map_or(&**name, |(_, l)| l) } else { name };
            match ns {
                // Unknown HTML elements are HTMLUnknownElements, unless they could be custom elements.
                Some(HTML_NS) => p.by_tag.get(local).unwrap_or(if local.contains('-') { &p.html_element } else { &p.unknown }).clone(),
                Some(SVG_NS) => p.svg_tags.get(local).unwrap_or(&p.svg).clone(),
                Some(MATHML_NS) => p.mathml.clone(),
                _ => p.element.clone(),
            }
        }
    }
}

/// The wrapper object for a node (made on first use).
fn wrap(i: &Interp, st: &S, id: NodeId) -> Value {
    if let Some(v) = st.borrow().wrappers.get(&id) {
        return v.clone();
    }
    let proto = proto_for(st, id);
    let o = i.obj(Kind::Plain);
    if let Value::Obj(oo) = &o {
        oo.borrow_mut().set_proto(Some(proto));
        oo.borrow_mut().set_own("\0node", Value::Num(id as f64));
    }
    st.borrow_mut().wrappers.insert(id, o.clone());
    o
}

fn wrap_opt(i: &Interp, st: &S, id: Option<NodeId>) -> Value {
    match id {
        Some(id) => wrap(i, st, id),
        None => Value::Null,
    }
}

fn wrap_list(i: &Interp, st: &S, ids: Vec<NodeId>) -> Value {
    let items = ids.into_iter().map(|id| wrap(i, st, id)).collect();
    let arr = i.array(items);
    if let (Value::Obj(o), Some(p)) = (&arr, st.borrow().protos.as_ref().map(|p| p.node_list.clone())) {
        o.borrow_mut().set_proto(Some(p));
    }
    arr
}

/// What a live list holds, of the nodes under its root.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Lively {
    ChildNodes,
    Children,
    /// `getElementsByTagName`: the name as given and lower-cased.
    Tag(String, String),
    TagNs(Option<String>, String),
    Class(Vec<String>),
    Name(String),
}

impl Lively {
    fn find(&self, s: &State, id: NodeId) -> Vec<NodeId> {
        let dom = &s.dom;
        let under = |ok: &dyn Fn(NodeId) -> bool| descendants(dom, id).into_iter().filter(|&n| is_element(dom, n) && ok(n)).collect();
        match self {
            Lively::ChildNodes => dom.children(id).to_vec(),
            Lively::Children => dom.children(id).iter().copied().filter(|&c| is_element(dom, c)).collect(),
            // (In HTML documents HTML elements match the name lower-cased, others as given.)
            Lively::Tag(t, lower) => {
                let html_doc = in_html_doc(s, id);
                under(&|n| t == "*" || dom.tag(n) == Some(if html_doc && ns_of(dom, n).0 == Some(HTML_NS) { lower.as_str() } else { t.as_str() }))
            }
            Lively::TagNs(ns, local) => under(&|n| {
                let (en, ep) = ns_of(dom, n);
                let tag = dom.tag(n).unwrap_or("");
                let l = ep.and_then(|p| tag.strip_prefix(p)).and_then(|r| r.strip_prefix(':')).unwrap_or(tag);
                (ns.as_deref() == Some("*") || ns.as_deref() == en) && (local == "*" || local == l)
            }),
            Lively::Class(want) if want.is_empty() => Vec::new(),
            Lively::Class(want) => under(&|n| dom.attr(n, "class").is_some_and(|c| want.iter().all(|w| c.split_whitespace().any(|x| x == w)))),
            Lively::Name(want) => under(&|n| dom.attr(n, "name") == Some(want)),
        }
    }
    /// The part of [`Dom::version`] it depends on.
    fn version(&self, dom: &Dom) -> (u32, u32) {
        match self {
            Lively::Class(_) | Lively::Name(_) => dom.version,
            _ => (dom.version.0, 0),
        }
    }
}

type WeakObj = std::rc::Weak<RefCell<volant_js::interp::Object>>;

/// The live lists scripts hold: each root's, by what they list, and by the array's address.
#[derive(Default)]
struct LiveLists {
    by_root: HashMap<(NodeId, Lively), WeakObj>,
    at: HashMap<usize, (WeakObj, NodeId, Lively, (u32, u32))>,
    /// How many there were after the last clearing out of dropped ones.
    kept: usize,
}

/// `el.childNodes` and the like: the same list each time while a script holds
/// it, brought up to date before it's read (see [`refresh_list`]).
fn wrap_live(i: &mut Interp, st: &S, root: NodeId, what: Lively) -> Value {
    let key = (root, what);
    let held = st.borrow().lists.by_root.get(&key).and_then(|w| w.upgrade());
    if let Some(o) = held {
        refresh_list(i, st, &o);
        return Value::Obj(o);
    }
    let (nodes, seen) = {
        let s = st.borrow();
        (key.1.find(&s, root), key.1.version(&s.dom))
    };
    let list = wrap_list(i, st, nodes);
    if let Value::Obj(o) = &list {
        o.borrow_mut().live = true;
        let weak = Rc::downgrade(o);
        let mut s = st.borrow_mut();
        let l = &mut s.lists;
        if l.at.len() > 2 * l.kept + 256 {
            l.at.retain(|_, v| v.0.strong_count() > 0);
            l.by_root.retain(|_, w| w.strong_count() > 0);
            l.kept = l.at.len();
        }
        l.at.insert(Rc::as_ptr(o) as usize, (weak.clone(), root, key.1.clone(), seen));
        l.by_root.insert(key, weak);
    }
    list
}

/// Brings a live list up to date with the document, if that changed.
fn refresh_list(i: &mut Interp, st: &S, o: &Obj) {
    let nodes = {
        let mut s = st.borrow_mut();
        let at = Rc::as_ptr(o) as usize;
        let Some((_, root, what, seen)) = s.lists.at.get(&at) else { return };
        let now = what.version(&s.dom);
        if *seen == now {
            return;
        }
        let nodes = what.find(&s, *root);
        if let Some(l) = s.lists.at.get_mut(&at) {
            l.3 = now;
        }
        nodes
    };
    let items: Vec<Value> = nodes.into_iter().map(|n| wrap(i, st, n)).collect();
    if let Kind::Array(a) = &mut o.borrow_mut().kind {
        *a = items;
    }
}

fn this_node(i: &Interp, this: &Value) -> Res<NodeId> {
    match node_of(this) {
        Some(n) => Ok(n),
        None => i.throw("TypeError", "Illegal invocation"),
    }
}

fn def(i: &Interp, o: &Obj, name: &str, f: impl Fn(&mut Interp, Value, Vec<Value>) -> Res<Value> + 'static) {
    let fv = i.native(f);
    if let Value::Obj(fo) = &fv {
        fo.borrow_mut().set_own("name", str_val(name));
    }
    o.borrow_mut().set_own(name, fv);
}

fn method(i: &Interp, st: &S, o: &Obj, name: &str, f: impl Fn(&mut Interp, &S, NodeId, Vec<Value>) -> Res<Value> + 'static) {
    let st = st.clone();
    def(i, o, name, move |i, t, a| {
        let id = this_node(i, &t)?;
        let r = f(i, &st, id, a);
        deliver_changes(i, &st)?;
        r
    });
}

/// Hands the tree changes made since the last call to the page's
/// `__domChanged` (live ranges, mutation observers), as
/// [kind, ...] arrays: 0 removed / 1 inserted [parent, node, index, prev, next],
/// 2 attribute [node, name, old], 3 data [node, old], each ending with the
/// watched nodes at or above the change's target (nearest first). Changes
/// nothing is watching (no live range, no observer above) are dropped here.
fn deliver_changes(i: &mut Interp, st: &S) -> Res<()> {
    let picked: Vec<(Change, Vec<NodeId>)> = {
        let mut s = st.borrow_mut();
        let log = match s.dom.log.as_mut() {
            Some(l) if !l.is_empty() => std::mem::take(l),
            _ => return Ok(()),
        };
        let s = &*s;
        let mut out = Vec::new();
        for c in log {
            let target = match &c {
                Change::Removed { parent, .. } | Change::Inserted { parent, .. } => *parent,
                Change::Attr { node, .. } | Change::Data { node, .. } => *node,
            };
            let mut watchers = Vec::new();
            let mut top = NodeId::MAX;
            if !s.watched.is_empty() || s.ce_active {
                let mut n = target;
                loop {
                    if s.watched.contains_key(&n) {
                        watchers.push(n);
                    }
                    let p = s.dom.nodes[n as usize].parent;
                    if p == n {
                        top = n;
                        break;
                    }
                    n = p;
                }
            }
            // (Shadow trees of connected hosts are connected too.)
            let ce = s.ce_active
                && match &c {
                    Change::Attr { node, name, .. } => s.dom.tag(*node).is_some_and(|t| t.contains('-')) || &**name == "slot" || (&**name == "name" && s.dom.tag(*node) == Some("slot")),
                    Change::Data { .. } => false,
                    _ => true,
                }
                && (top == ROOT || (top != NodeId::MAX && s.dom.shadow.hosts.get(&top).is_some_and(|&h| connected(&s.dom, h))) || (top == NodeId::MAX && connected(&s.dom, target)));
            // Ranges care about the tree and text, not attributes.
            if watchers.is_empty() && !ce && (!s.ranges_live || matches!(c, Change::Attr { .. })) {
                continue;
            }
            out.push((c, watchers));
        }
        out
    };
    if picked.is_empty() {
        return Ok(());
    }
    let hook = i.realms[0].0.borrow().get_own("__domChanged").cloned();
    let Some(Slot::Data(hook)) = hook else { return Ok(()) };
    let opt = |i: &Interp, n: Option<NodeId>| wrap_opt(i, st, n);
    let mut recs = Vec::with_capacity(picked.len());
    for (c, watchers) in picked {
        let w: Vec<Value> = watchers.into_iter().map(|n| wrap(i, st, n)).collect();
        let w = i.array(w);
        let mut r = match c {
            Change::Removed { parent, node, index, prev, next } | Change::Inserted { parent, node, index, prev, next } => {
                let kind = if matches!(c, Change::Removed { .. }) { 0.0 } else { 1.0 };
                vec![Value::Num(kind), wrap(i, st, parent), wrap(i, st, node), Value::Num(index as f64), opt(i, prev), opt(i, next)]
            }
            Change::Attr { node, name, old } => vec![Value::Num(2.0), wrap(i, st, node), str_val(&name), old.map_or(Value::Null, |o| str_val(&o))],
            Change::Data { node, old } => vec![Value::Num(3.0), wrap(i, st, node), str_val(&old)],
        };
        r.push(w);
        recs.push(i.array(r));
    }
    let list = i.array(recs);
    i.call(&hook, Value::Undefined, vec![list])?;
    Ok(())
}

fn getter(i: &Interp, st: &S, o: &Obj, name: &str, g: impl Fn(&mut Interp, &S, NodeId) -> Res<Value> + 'static) {
    let st = st.clone();
    let gv = i.native(move |i, t, _a| {
        let id = this_node(i, &t)?;
        g(i, &st, id)
    });
    o.borrow_mut().set_slot(name, Slot::accessor(Some(gv), None));
}

fn accessor(
    i: &Interp,
    st: &S,
    o: &Obj,
    name: &str,
    g: impl Fn(&mut Interp, &S, NodeId) -> Res<Value> + 'static,
    s: impl Fn(&mut Interp, &S, NodeId, Value) -> Res<()> + 'static,
) {
    let st1 = st.clone();
    let gv = i.native(move |i, t, _a| {
        let id = this_node(i, &t)?;
        g(i, &st1, id)
    });
    let st2 = st.clone();
    let sv = i.native(move |i, t, a| {
        let id = this_node(i, &t)?;
        let r = s(i, &st2, id, arg(&a, 0));
        deliver_changes(i, &st2)?;
        r?;
        Ok(Value::Undefined)
    });
    o.borrow_mut().set_slot(name, Slot::accessor(Some(gv), Some(sv)));
}

fn changed(st: &S) {
    let mut s = st.borrow_mut();
    s.generation += 1;
}

/// Has `flush` write an element's style object (`data` false) or dataset back.
fn watch(s: &mut State, id: NodeId, data: bool, v: &Value) {
    if let Value::Obj(o) = v {
        s.tracked.insert(o.borrow_mut().watch(), (id, data));
    }
}

/// Whether an element's style object gives `name` (in kebab case) the important priority.
/// Where a style object keeps a property's value: under a hidden key for the properties
/// it has accessors for (so every write goes through them and is checked), as itself
/// for others.
fn style_slot(camel_name: &str) -> String {
    thread_local! {
        static KNOWN: std::collections::HashSet<String> = crate::style::property_names().iter().map(|n| camel(n)).collect();
    }
    if KNOWN.with(|k| k.contains(camel_name)) {
        format!("\0css:{camel_name}")
    } else {
        camel_name.to_string()
    }
}

/// The properties set on a style object (camel-cased), in the order they were set.
fn style_keys(o: &Obj) -> Vec<Rc<str>> {
    let o = o.borrow();
    o.raw_keys()
        .into_iter()
        .filter_map(|k| match k.strip_prefix("\0css:") {
            Some(name) => Some(Rc::from(name)),
            None if !k.starts_with('\0') && o.is_enumerable(&k) => Some(k),
            None => None,
        })
        .collect()
}

fn is_important(o: &Obj, name: &str) -> bool {
    matches!(hidden(o, "\0important"), Some(Value::Str(s)) if s.split(' ').any(|n| n == name))
}

fn set_important(o: &Obj, name: &str, on: bool) {
    let old = match hidden(o, "\0important") {
        Some(Value::Str(s)) => s.to_string(),
        _ => String::new(),
    };
    let mut names: Vec<&str> = old.split(' ').filter(|n| !n.is_empty() && *n != name).collect();
    if on {
        names.push(name);
    }
    if on || old.split(' ').any(|n| n == name) {
        o.borrow_mut().set_own("\0important", str_val(&names.join(" ")));
    }
}

/// Writes `el.style` and `el.dataset` objects back into the attributes.
fn flush(i: &mut Interp, st: &S) {
    let (mut styles, mut sets) = (Vec::new(), Vec::new());
    {
        let s = &mut *st.borrow_mut();
        for n in volant_js::object::take_written(|n| s.tracked.contains_key(&n)) {
            let (id, data) = s.tracked[&n];
            let now = if data { s.datasets.get(&id) } else { s.styles.get(&id) };
            match now {
                Some(v @ Value::Obj(o)) if o.borrow().watched() == n => (if data { &mut sets } else { &mut styles }).push((id, v.clone())),
                // (The attribute was set since, and the element has a new one.)
                _ => _ = s.tracked.remove(&n),
            }
        }
    }
    for (id, obj) in styles {
        let Value::Obj(o) = &obj else { continue };
        let keys = style_keys(o);
        let mut decls = Vec::new();
        for k in keys {
            let v = i.get(&obj, &k).unwrap_or(Value::Undefined);
            let v = match v {
                Value::Str(s) => s.to_string(),
                Value::Num(n) => volant_js::interp::num_to_string(n),
                _ => continue,
            };
            if !v.trim().is_empty() {
                let name = kebab(&k);
                let imp = if is_important(o, &name) { " !important" } else { "" };
                decls.push(format!("{name}: {v}{imp}"));
            }
        }
        let text = decls.join("; ");
        let mut s = st.borrow_mut();
        let old = s.dom.attr(id, "style").unwrap_or("").to_string();
        if old != text {
            if text.is_empty() {
                remove_attr(&mut s.dom, id, "style");
            } else {
                set_attr(&mut s.dom, id, "style", &text);
            }
            s.generation += 1;
        }
    }
    for (id, obj) in sets {
        let Value::Obj(o) = &obj else { continue };
        let keys = o.borrow().own_keys();
        let mut want = Vec::new();
        for k in keys {
            let v = i.get(&obj, &k).unwrap_or(Value::Undefined);
            if matches!(v, Value::Undefined) {
                continue;
            }
            let v = i.to_str(&v).map(|s| s.to_string()).unwrap_or_default();
            want.push((format!("data-{}", kebab(&k)), v));
        }
        let mut s = st.borrow_mut();
        let have: Vec<(String, String)> = match &s.dom.nodes[id as usize].data {
            Data::Element { attrs, .. } => attrs.iter().filter(|(k, _)| k.starts_with("data-")).map(|(k, v)| (k.to_string(), v.clone())).collect(),
            _ => continue,
        };
        if have != want {
            if let Some(attrs) = attrs_mut(&mut s.dom, id) {
                attrs.retain(|(k, _)| !k.starts_with("data-"));
                attrs.extend(want.into_iter().map(|(k, v)| (k.into_boxed_str(), v)));
            }
            s.generation += 1;
        }
    }
    let _ = deliver_changes(i, st);
}

// ------------------------------------------------------------------ events

/// A new event object.
pub fn make_event(i: &mut Interp, st: &S, ty: &str, bubbles: bool, cancelable: bool) -> Value {
    let e = i.obj(Kind::Plain);
    // The interface the engine's own events have (the prelude's classes, once defined).
    let iface = match ty {
        "click" | "dblclick" | "mousedown" | "mouseup" | "mousemove" | "mouseover" | "mouseout" | "mouseenter" | "mouseleave" | "contextmenu" | "auxclick" => "MouseEvent",
        "keydown" | "keyup" | "keypress" => "KeyboardEvent",
        "input" | "beforeinput" => "InputEvent",
        "focus" | "blur" | "focusin" | "focusout" => "FocusEvent",
        "wheel" => "WheelEvent",
        "pointerdown" | "pointerup" | "pointermove" | "pointerover" | "pointerout" | "pointerenter" | "pointerleave" | "pointercancel" => "PointerEvent",
        "hashchange" => "HashChangeEvent",
        "popstate" => "PopStateEvent",
        "pageshow" | "pagehide" => "PageTransitionEvent",
        "submit" => "SubmitEvent",
        "transitionrun" | "transitionstart" | "transitionend" | "transitioncancel" => "TransitionEvent",
        "animationstart" | "animationiteration" | "animationend" | "animationcancel" => "AnimationEvent",
        _ => "",
    };
    let own = if iface.is_empty() {
        None
    } else {
        let ctor = i.realms[0].0.borrow().get_own(iface).cloned();
        match ctor {
            Some(Slot::Data(Value::Obj(c))) => match c.borrow().get_own("prototype") {
                Some(Slot::Data(Value::Obj(p))) => Some(p.clone()),
                _ => None,
            },
            _ => None,
        }
    };
    let proto = own.or_else(|| st.borrow().protos.as_ref().map(|p| p.event.clone()));
    if let Value::Obj(o) = &e {
        let mut b = o.borrow_mut();
        b.set_proto(proto);
        b.set_own("type", str_val(ty));
        b.set_own("bubbles", Value::Bool(bubbles));
        b.set_own("cancelable", Value::Bool(cancelable));
        b.set_own("defaultPrevented", Value::Bool(false));
        b.set_own("isTrusted", Value::Bool(true));
        // UI events cross shadow boundaries.
        b.set_own("composed", Value::Bool(matches!(iface, "MouseEvent" | "KeyboardEvent" | "InputEvent" | "FocusEvent" | "WheelEvent" | "PointerEvent") && !matches!(ty, "mouseenter" | "mouseleave" | "pointerenter" | "pointerleave")));
        b.set_own("timeStamp", Value::Num(i.now));
        b.set_own("eventPhase", Value::Num(0.0));
        for k in ["target", "currentTarget", "srcElement"] {
            b.set_own(k, Value::Null);
        }
    }
    e
}

/// The handler from an `on<type>` property or attribute.
fn inline_handler(i: &mut Interp, st: &S, node: NodeId, ty: &str) -> Option<Value> {
    if !st.borrow().scripting {
        return None;
    }
    let key = format!("on{ty}");
    let target = if node == WINDOW { Some(Value::Obj(i.realms[0].0.clone())) } else { st.borrow().wrappers.get(&node).cloned() };
    if let Some(Value::Obj(o)) = &target {
        let o = o.borrow();
        for k in [key.clone(), format!("\0{key}")] {
            if let Some(Slot::Data(f)) = o.get_own(&k) {
                if Interp::is_callable(f) {
                    return Some(f.clone());
                }
            }
        }
    }
    // Window's own events can be handled from attributes on <body> (`<body onload>`).
    let window_event = matches!(ty, "load" | "unload" | "beforeunload" | "pageshow" | "pagehide" | "resize" | "hashchange" | "popstate" | "message" | "online" | "offline" | "storage");
    let frame_doc = st.borrow().window_docs.get(&node).copied();
    if (node == WINDOW || frame_doc.is_some()) && !window_event {
        return None;
    }
    // The handler is compiled in the realm of the window whose document it's in.
    let realm = {
        let s = st.borrow();
        let doc = match frame_doc {
            Some(d) => d,
            None if node == WINDOW => ROOT,
            None => owner_doc(&s, node),
        };
        if doc == ROOT { 0 } else { s.frame_windows.get(&doc).map_or(0, |w| w.1) }
    };
    let code = if node == WINDOW || frame_doc.is_some() {
        let s = st.borrow();
        let body = match frame_doc {
            Some(d) => html_child(&s.dom, d, &["body"])?,
            None => s.dom.find("body")?,
        };
        s.dom.attr(body, &key).map(str::to_string)?
    } else {
        if window_event && st.borrow().dom.tag(node) == Some("body") {
            return None;
        }
        st.borrow().dom.attr(node, &key).map(str::to_string)?
    };
    if let Some(f) = st.borrow().handlers.get(&(node, code.clone())) {
        return Some(f.clone());
    }
    let src = format!("(function(event) {{\n{code}\n}})");
    // Compiling it runs nothing else (no promise reactions mid-dispatch).
    let f = i.eval_in_realm(realm, &src, None).ok()?;
    st.borrow_mut().handlers.insert((node, code), f.clone());
    Some(f)
}

fn call_listeners(i: &mut Interp, st: &S, node: NodeId, ev: &Value, phase: u8) {
    let ty = match i.get(ev, "type") {
        Ok(Value::Str(s)) => s.to_string(),
        _ => return,
    };
    let current = if node == WINDOW { Value::Obj(i.realms[0].0.clone()) } else { wrap(i, st, node) };
    let _ = i.set(ev, "currentTarget", current.clone());
    let _ = i.set(ev, "eventPhase", Value::Num(phase as f64));
    // (callback, once, passive, capture, an inline handler)
    let list: Vec<(Value, bool, bool, bool, bool)> = st
        .borrow()
        .listeners
        .get(&node)
        .map(|l| l.iter().filter(|x| x.ty == ty && (phase == 2 || x.capture == (phase == 1))).map(|x| (x.f.clone(), x.once, x.passive, x.capture, false)).collect())
        .unwrap_or_default();
    let mut fns = list;
    if phase != 1 {
        if let Some(h) = inline_handler(i, st, node, &ty) {
            fns.push((h, false, false, false, true));
        }
    }
    for (f, once, passive, capture, inline) in fns {
        // A callback from a frame that's gone (or moved on) doesn't run, nor
        // do listeners on that frame's nodes.
        if !st.borrow().fully_active(Interp::realm_of(&f)) || !st.borrow().target_active(node) {
            continue;
        }
        // One removed by an earlier listener doesn't run.
        let same = |x: &Listener| x.ty == ty && x.capture == capture && Interp::strict_eq(&x.f, &f);
        if !inline && !st.borrow().listeners.get(&node).is_some_and(|l| l.iter().any(same)) {
            continue;
        }
        if once {
            if let Some(l) = st.borrow_mut().listeners.get_mut(&node) {
                l.retain(|x| !same(x));
            }
        }
        let _ = i.set(ev, "\0passive", Value::Bool(passive));
        // A window's onerror gets the error's details as arguments, and `return true` cancels.
        let window_error = inline && ty == "error" && (node == WINDOW || st.borrow().window_docs.contains_key(&node)) && is_a(i, ev, "ErrorEvent");
        let r = if window_error {
            let args = ["message", "filename", "lineno", "colno", "error"].iter().map(|k| i.get(ev, k).unwrap_or(Value::Undefined)).collect();
            match i.call(&f, current.clone(), args) {
                Ok(Value::Bool(true)) => {
                    let _ = i.set(ev, "defaultPrevented", Value::Bool(true));
                    Ok(Value::Undefined)
                }
                Ok(_) => Ok(Value::Undefined),
                e => e,
            }
        } else if Interp::is_callable(&f) {
            i.call(&f, current.clone(), vec![ev.clone()])
        } else {
            match i.get(&f, "handleEvent") {
                Ok(h) if !st.borrow().fully_active(Interp::realm_of(&h)) => Ok(Value::Undefined),
                Ok(h) if Interp::is_callable(&h) => i.call(&h, f.clone(), vec![ev.clone()]),
                _ => Ok(Value::Undefined),
            }
        };
        match r {
            // `return false` from an inline handler cancels the event.
            Ok(Value::Bool(false)) => {
                let _ = i.set(ev, "defaultPrevented", Value::Bool(true));
            }
            Err(e) => {
                let d = i.describe(&e);
                i.errors.push(d);
            }
            _ => {}
        }
        let _ = i.set(ev, "\0passive", Value::Bool(false));
        if matches!(i.get(ev, "\0stopNow"), Ok(Value::Bool(true))) {
            break;
        }
    }
}

/// Dispatches `ev` at `target` (capture, target, bubble). Returns false if it was cancelled.
pub fn dispatch(i: &mut Interp, st: &S, target: NodeId, ev: &Value) -> bool {
    // `window.event` is the event being dispatched, while its listeners run
    // (kept hidden; the prelude's `event` accessor reads it until a page replaces it).
    let prev = i.realms[0].0.borrow().get_own("\0event").cloned();
    i.realms[0].0.borrow_mut().set_hidden("\0event", ev.clone());
    let _ = i.set(ev, "\0dispatching", Value::Bool(true));
    let r = dispatch_path(i, st, target, ev);
    // Done: the propagation flags clear, so the event can be dispatched again.
    for k in ["\0dispatching", "\0stop", "\0stopNow"] {
        let _ = i.set(ev, k, Value::Bool(false));
    }
    let _ = i.set(ev, "eventPhase", Value::Num(0.0));
    let _ = i.set(ev, "currentTarget", Value::Null);
    let prev = match prev {
        Some(Slot::Data(v)) => v,
        _ => Value::Undefined,
    };
    i.realms[0].0.borrow_mut().set_hidden("\0event", prev);
    r
}

/// EventTarget's addEventListener and removeEventListener, on `node`.
fn add_listener(i: &mut Interp, st: &S, node: NodeId, a: &[Value]) -> Res<Value> {
    let ty = i.to_str(&arg(a, 0))?.to_string();
    let f = arg(a, 1);
    if matches!(f, Value::Undefined | Value::Null) {
        return Ok(Value::Undefined);
    }
    let opts = arg(a, 2);
    let (capture, once, passive, signal) = match &opts {
        Value::Bool(b) => (*b, false, Value::Undefined, Value::Undefined),
        Value::Obj(_) => (
            Interp::truthy(&i.get(&opts, "capture")?),
            Interp::truthy(&i.get(&opts, "once")?),
            i.get(&opts, "passive")?,
            i.get(&opts, "signal")?,
        ),
        _ => (false, false, Value::Undefined, Value::Undefined),
    };
    if matches!(signal, Value::Obj(_)) && Interp::truthy(&i.get(&signal, "aborted")?) {
        return Ok(Value::Undefined);
    }
    // Touch and wheel listeners on the window, document, root and body are
    // passive unless they say otherwise.
    let passive = match passive {
        Value::Undefined => {
            matches!(&*ty, "touchstart" | "touchmove" | "wheel" | "mousewheel") && {
                let s = st.borrow();
                node == WINDOW || node == ROOT || s.dom.nodes.get(node as usize).is_some_and(|n| n.parent == ROOT && s.dom.tag(node) == Some("html")) || s.dom.tag(node) == Some("body") && s.dom.nodes[node as usize].parent != node && s.dom.tag(s.dom.nodes[node as usize].parent) == Some("html")
            }
        }
        v => Interp::truthy(&v),
    };
    let added = {
        let mut s = st.borrow_mut();
        let list = s.listeners.entry(node).or_default();
        let fresh = !list.iter().any(|l| l.ty == ty && l.capture == capture && Interp::strict_eq(&l.f, &f));
        if fresh {
            list.push(Listener { ty: ty.clone(), f: f.clone(), capture, once, passive });
        }
        fresh
    };
    // An abort signal takes the listener away again.
    if added && matches!(signal, Value::Obj(_)) {
        let st2 = st.clone();
        let remove = i.native(move |_i, _t, _a| {
            if let Some(l) = st2.borrow_mut().listeners.get_mut(&node) {
                l.retain(|x| !(x.ty == ty && x.capture == capture && Interp::strict_eq(&x.f, &f)));
            }
            Ok(Value::Undefined)
        });
        let add = i.get(&signal, "addEventListener")?;
        if Interp::is_callable(&add) {
            i.call(&add, signal, vec![str_val("abort"), remove])?;
        }
    }
    Ok(Value::Undefined)
}
fn remove_listener(i: &mut Interp, st: &S, node: NodeId, a: &[Value]) -> Res<Value> {
    let ty = i.to_str(&arg(a, 0))?.to_string();
    let f = arg(a, 1);
    let capture = match arg(a, 2) {
        Value::Bool(b) => b,
        o @ Value::Obj(_) => Interp::truthy(&i.get(&o, "capture")?),
        _ => false,
    };
    if let Some(l) = st.borrow_mut().listeners.get_mut(&node) {
        l.retain(|x| !(x.ty == ty && x.capture == capture && Interp::strict_eq(&x.f, &f)));
    }
    Ok(Value::Undefined)
}

fn dispatch_path(i: &mut Interp, st: &S, target: NodeId, ev: &Value) -> bool {
    // VOLANT_EVENTS=1 logs each dispatch (for finding event storms).
    if std::env::var_os("VOLANT_EVENTS").is_some() {
        let ty = i.get(ev, "type").ok().map(|t| i.to_str(&t).map(|s| s.to_string()).unwrap_or_default()).unwrap_or_default();
        let tag = st.borrow().dom.tag(target).unwrap_or("#").to_string();
        eprintln!("event {ty} at {tag}");
    }
    let mut path = vec![target];
    let mut crossed = false;
    if target != WINDOW {
        let composed = matches!(i.get(ev, "composed"), Ok(Value::Bool(true)));
        let dom_path = {
            let s = st.borrow();
            let mut p = Vec::new();
            let mut id = target;
            loop {
                let mut parent = s.dom.nodes[id as usize].parent;
                if parent == id {
                    // From a shadow root to its host, for composed events (and
                    // those dispatched at the host's own tree, retargeted).
                    match s.dom.shadow.hosts.get(&id) {
                        Some(&h) if composed || tree_root(&s.dom, target) != id => {
                            parent = h;
                            crossed = true;
                        }
                        _ => break,
                    }
                }
                p.push(parent);
                id = parent;
            }
            let win = if id == ROOT { Some(WINDOW) } else { s.frame_windows.get(&id).map(|w| w.0) };
            (p, win)
        };
        path.extend(dom_path.0);
        if let Some(w) = dom_path.1 {
            if !matches!(i.get(ev, "type"), Ok(Value::Str(t)) if &*t == "load") {
                path.push(w);
            }
        }
    }
    let tv = if target == WINDOW { Value::Obj(i.realms[0].0.clone()) } else { wrap(i, st, target) };
    let _ = i.set(ev, "target", tv.clone());
    let _ = i.set(ev, "srcElement", tv.clone());
    // composedPath(): the path, while the event is dispatched.
    let list: Vec<Value> = path.iter().map(|&n| if n == WINDOW { Value::Obj(i.realms[0].0.clone()) } else { wrap(i, st, n) }).collect();
    let list = i.array(list);
    let _ = i.set(ev, "\0path", list);
    // Past a shadow root, listeners see the host (or its host...) as the target.
    let aim = |i: &mut Interp, n: NodeId| {
        if crossed && n != WINDOW {
            let t = retarget(&st.borrow().dom, target, n);
            let v = wrap(i, st, t);
            let _ = i.set(ev, "target", v.clone());
            let _ = i.set(ev, "srcElement", v);
        }
    };
    let stopped = |i: &mut Interp| matches!(i.get(ev, "\0stop"), Ok(Value::Bool(true)));
    for &n in path.iter().skip(1).rev() {
        aim(i, n);
        call_listeners(i, st, n, ev, 1);
        if stopped(i) {
            let _ = i.set(ev, "\0path", Value::Undefined);
            return !matches!(i.get(ev, "defaultPrevented"), Ok(Value::Bool(true)));
        }
    }
    aim(i, target);
    call_listeners(i, st, target, ev, 2);
    let bubbles = matches!(i.get(ev, "bubbles"), Ok(Value::Bool(true)));
    if bubbles {
        for &n in path.iter().skip(1) {
            if stopped(i) {
                break;
            }
            aim(i, n);
            call_listeners(i, st, n, ev, 3);
        }
    }
    if crossed {
        // (Afterwards, the target as seen from outside.)
        let last = path.iter().rev().find(|&&n| n != WINDOW).copied().unwrap_or(target);
        let t = retarget(&st.borrow().dom, target, last);
        let v = wrap(i, st, t);
        let _ = i.set(ev, "target", v.clone());
        let _ = i.set(ev, "srcElement", v);
    }
    let _ = i.set(ev, "\0path", Value::Undefined);
    let _ = i.set(ev, "currentTarget", Value::Null);
    !matches!(i.get(ev, "defaultPrevented"), Ok(Value::Bool(true)))
}

fn fire(i: &mut Interp, st: &S, target: NodeId, ty: &str, bubbles: bool) -> bool {
    let ev = make_event(i, st, ty, bubbles, true);
    dispatch(i, st, target, &ev)
}

// ------------------------------------------------------------------ scripts

#[derive(Clone, Copy, PartialEq)]
enum ScriptKind {
    Classic,
    Module,
    ImportMap,
}

/// What a `<script>` holds, if it's something to run.
fn script_kind(dom: &Dom, id: NodeId) -> Option<ScriptKind> {
    let ty = dom.attr(id, "type").unwrap_or("").trim().to_ascii_lowercase();
    match ty.as_str() {
        "module" => Some(ScriptKind::Module),
        "importmap" => Some(ScriptKind::ImportMap),
        // A `nomodule` script is the fallback for browsers without modules.
        _ if dom.attr(id, "nomodule").is_some() => None,
        t if t.is_empty() || t.contains("javascript") || t.contains("ecmascript") => Some(ScriptKind::Classic),
        _ => None,
    }
}

fn is_js(dom: &Dom, id: NodeId) -> bool {
    script_kind(dom, id).is_some()
}

/// A subresource's text: in its BOM's or Content-Type's encoding, else UTF-8.
fn decode_text(body: &[u8], content_type: &str) -> String {
    let named = content_type.split(';').skip(1).find_map(|p| p.trim().strip_prefix("charset=")).and_then(volant_core::encoding::for_label);
    let enc = volant_core::encoding::bom(body).map(|b| b.0).or(named).unwrap_or("UTF-8");
    let skip = volant_core::encoding::bom(body).filter(|b| b.0 == enc).map_or(0, |b| b.1);
    volant_core::encoding::decode(enc, &body[skip..], false, false).map(|t| t.0).unwrap_or_default()
}

/// A script's source and where it came from: inline, or fetched from its `src`.
fn script_source(st: &S, id: NodeId) -> Result<(String, String), String> {
    let (src, text, url, host) = {
        let s = st.borrow();
        let doc = owner_doc(&s, id);
        let (base, url) = if doc == ROOT { (s.base(), s.url.clone()) } else { let u = doc_url(&s, doc); (base_url_in(&s.dom, doc, &u), u) };
        (s.dom.attr(id, "src").map(|x| resolve_url(&base, x)), s.dom.text(id), url, s.host.clone())
    };
    match src {
        // (`src=""` isn't the page itself.)
        Some(_) if st.borrow().dom.attr(id, "src").is_some_and(|x| x.trim().is_empty()) => Err("a script's src is empty".into()),
        Some(abs) if abs.starts_with("blob:") => {
            let text = st.borrow().loader.blobs.borrow().get(&abs).cloned();
            text.map(|t| (t, abs.clone())).ok_or_else(|| format!("couldn't load {abs}"))
        }
        Some(abs) => match host.get_as(&abs, &url, Dest::Script) {
            Some(r) if r.success() => Ok((decode_text(&r.body, &r.content_type), abs)),
            _ => Err(format!("couldn't load {abs}")),
        },
        None => Ok((text, url)),
    }
}

/// Runs one script element now (fetching it if needed), then fires load or error at it.
fn execute(i: &mut Interp, st: &S, id: NodeId) {
    if st.borrow().scripting {
        execute_in(i, st, id, 0)
    }
}

/// [`execute`] in a realm: a frame's scripts run with its window as their global.
fn execute_in(i: &mut Interp, st: &S, id: NodeId, realm: u32) {
    let (kind, external) = {
        let s = st.borrow();
        (script_kind(&s.dom, id), s.dom.attr(id, "src").is_some())
    };
    let Some(kind) = kind else { return };
    let ok = match i.waiting(|| script_source(st, id)) {
        Ok((code, origin)) => {
            let r = match kind {
                ScriptKind::ImportMap | ScriptKind::Module if realm != 0 => return,
                ScriptKind::ImportMap => {
                    st.borrow().loader.add_map(&code, &origin);
                    return;
                }
                ScriptKind::Module => {
                    // An inline module is its own module, at the document's URL.
                    let key = if external { origin.clone() } else { format!("{origin}#inline-module-{id}") };
                    i.run_module(&code, &key)
                }
                ScriptKind::Classic => {
                    let prev = st.borrow_mut().current_script.replace(id);
                    let r = if realm == 0 { i.run_at(&code, external.then_some(origin.as_str())) } else { i.run_in_realm(realm, &code, external.then_some(origin.as_str())) }.map(|_| ());
                    st.borrow_mut().current_script = prev;
                    r
                }
            };
            if let Err(e) = r {
                let place = if external { origin } else { format!("inline script in {origin}") };
                if std::env::var_os("VOLANT_SCRIPT_ERRORS").is_some() && !external {
                    eprintln!("--- {place}: {e}\n{}\n---", code.chars().take(400).collect::<String>());
                    let _ = std::fs::write(format!("/tmp/volant-script-error-{id}.js"), &code);
                }
                i.errors.push(format!("{place}: {e}"));
            }
            true
        }
        Err(e) => {
            i.errors.push(e);
            false
        }
    };
    fire(i, st, id, if ok { "load" } else { "error" }, false);
}

/// Loads a page's modules over its network, after its import maps.
pub struct PageLoader {
    host: Rc<dyn Host>,
    /// The page whose modules these are.
    page: String,
    /// (specifier or prefix ending in '/', absolute URL), from `<script type="importmap">`.
    imports: RefCell<Vec<(String, String)>>,
    /// What the page's `blob:` URLs hold that could be scripts.
    blobs: RefCell<HashMap<String, String>>,
}

impl PageLoader {
    fn add_map(&self, json: &str, base: &str) {
        let Some(map) = volant_core::json::parse(json) else { return };
        if let Some(volant_core::json::Value::Obj(entries)) = map.get("imports") {
            let mut imports = self.imports.borrow_mut();
            for (k, v) in entries {
                if let Some(v) = v.as_str() {
                    imports.push((k.clone(), resolve_url(base, v)));
                }
            }
        }
    }
}

impl volant_js::module::Loader for PageLoader {
    fn expect(&self, urls: Vec<String>) {
        let urls: Vec<String> = urls.into_iter().filter(|u| u.starts_with("http://") || u.starts_with("https://")).collect();
        if urls.len() > 1 {
            self.host.prefetch(urls, &self.page, Dest::Script);
        }
    }
    fn resolve(&self, spec: &str, base: &str) -> String {
        let imports = self.imports.borrow();
        if let Some((_, target)) = imports.iter().find(|(k, _)| k == spec) {
            return target.clone();
        }
        // The longest matching prefix ("lib/" → "https://cdn/lib/").
        let prefix = imports.iter().filter(|(k, _)| k.ends_with('/') && spec.starts_with(k.as_str())).max_by_key(|(k, _)| k.len());
        if let Some((k, target)) = prefix {
            return format!("{target}{}", &spec[k.len()..]);
        }
        if spec.starts_with("blob:") {
            return spec.to_string();
        }
        let relative = spec.starts_with('/') || spec.starts_with("./") || spec.starts_with("../");
        if relative || spec.contains("://") {
            resolve_url(base, spec)
        } else if spec.starts_with("data:") {
            spec.to_string()
        } else {
            format!("bare:{spec}") // a bare name no import map maps: it fails to load
        }
    }
    fn load(&self, url: &str) -> Result<String, String> {
        if url.starts_with("bare:") {
            return Err("bare module names need an import map".into());
        }
        if url.starts_with("blob:") {
            return self.blobs.borrow().get(url).cloned().ok_or_else(|| "a blob: URL that's gone".into());
        }
        if url.starts_with("data:") {
            return volant_core::base64::data_url(url).map(|(_, b)| decode_text(&b, "")).ok_or_else(|| "a broken data: URL".into());
        }
        match self.host.get_as(url, &self.page, Dest::Script) {
            Some(r) if r.success() => Ok(decode_text(&r.body, "")),
            Some(r) => Err(format!("HTTP {}", r.status)),
            None => Err("network error".into()),
        }
    }
}

/// Scripts that just entered the document run soon after (as browsers do for inserted scripts).
fn inserted(i: &mut Interp, st: &S, node: NodeId) {
    let new: Vec<NodeId> = {
        let s = st.borrow();
        if !connected(&s.dom, node) {
            return;
        }
        let mut all = vec![node];
        all.extend(descendants(&s.dom, node));
        all.into_iter().filter(|&n| matches!(s.dom.tag(n), Some("script" | "iframe")) && !s.ran.contains(&n)).collect()
    };
    // Frames get their documents as they're connected.
    let (frames, new): (Vec<NodeId>, Vec<NodeId>) = new.into_iter().partition(|&n| st.borrow().dom.tag(n) == Some("iframe"));
    let new: Vec<NodeId> = new.into_iter().filter(|&n| is_js(&st.borrow().dom, n)).collect();
    if !frames.is_empty() {
        let hook = i.realms[0].0.borrow().get_own("__frameInserted").cloned();
        if let Some(Slot::Data(hook)) = hook {
            for f in frames {
                let el = wrap(i, st, f);
                let _ = i.call(&hook, Value::Undefined, vec![el]);
            }
        }
    }
    // Their files all start downloading now, side by side, as browsers do; each
    // script runs when its turn comes (an inserted script is async).
    let (urls, page, host) = {
        let s = st.borrow();
        let urls: Vec<String> = new.iter().filter_map(|&n| s.dom.attr(n, "src")).map(|x| resolve_url(&s.base(), x)).filter(|u| u.starts_with("http://") || u.starts_with("https://")).collect();
        (urls, s.url.clone(), s.host.clone())
    };
    if !urls.is_empty() {
        host.prefetch(urls, &page, Dest::Script);
    }
    for n in new {
        let empty = {
            let s = st.borrow();
            s.dom.attr(n, "src").is_none() && s.dom.text(n).trim().is_empty()
        };
        if empty {
            continue; // its text may come later
        }
        st.borrow_mut().ran.insert(n);
        let st2 = st.clone();
        let job = i.native(move |i, _t, _a| {
            execute(i, &st2, n);
            Ok(Value::Undefined)
        });
        i.add_timer(job, 0.0, Vec::new(), false);
    }
}

// ------------------------------------------------------------------ forms

fn closest(dom: &Dom, mut id: NodeId, pred: impl Fn(&Dom, NodeId) -> bool) -> Option<NodeId> {
    loop {
        if pred(dom, id) {
            return Some(id);
        }
        let p = dom.nodes[id as usize].parent;
        if p == id {
            return None;
        }
        id = p;
    }
}

fn input_type(dom: &Dom, id: NodeId) -> String {
    dom.attr(id, "type").unwrap_or("text").to_ascii_lowercase()
}

fn is_text_field(dom: &Dom, id: NodeId) -> bool {
    match dom.tag(id) {
        Some("textarea") => true,
        Some("input") => !matches!(input_type(dom, id).as_str(), "checkbox" | "radio" | "submit" | "button" | "reset" | "image" | "hidden" | "file" | "range" | "color"),
        _ => false,
    }
}

/// How an input's `value` behaves (HTML's value modes).
#[derive(PartialEq)]
enum ValueMode {
    /// Its own value, apart from the attribute (text fields and the like).
    Value,
    /// The value attribute (hidden, submit, reset, button, image).
    Default,
    /// The value attribute, or "on" (checkbox, radio).
    DefaultOn,
    /// The chosen file's name.
    Filename,
}

fn value_mode(dom: &Dom, id: NodeId) -> ValueMode {
    match input_type(dom, id).as_str() {
        "hidden" | "submit" | "reset" | "button" | "image" => ValueMode::Default,
        "checkbox" | "radio" => ValueMode::DefaultOn,
        "file" => ValueMode::Filename,
        _ => ValueMode::Value,
    }
}

fn field_value(dom: &Dom, id: NodeId) -> String {
    match dom.tag(id) {
        Some("textarea") => dom.live_value(id).map(str::to_string).unwrap_or_else(|| dom.text(id)),
        Some("select") => crate::forms::selected_option(dom, id).map(|o| option_value(dom, o)).unwrap_or_default(),
        Some("option") => option_value(dom, id),
        Some("input") => match value_mode(dom, id) {
            ValueMode::Value => dom.live_value(id).or_else(|| dom.attr(id, "value")).unwrap_or("").to_string(),
            ValueMode::DefaultOn => dom.attr(id, "value").unwrap_or("on").to_string(),
            ValueMode::Filename => String::new(),
            ValueMode::Default => dom.attr(id, "value").unwrap_or("").to_string(),
        },
        _ => dom.attr(id, "value").unwrap_or("").to_string(),
    }
}

/// Sets a checkbox's or radio button's checkedness (a radio button turned
/// on turns the rest of its group off).
fn set_checked(dom: &mut Dom, id: NodeId, on: bool) {
    if on && dom.tag(id) == Some("input") && input_type(dom, id) == "radio" {
        for x in radio_group(dom, id) {
            if x != id {
                dom.live.entry(x).or_default().checked = Some(false);
            }
        }
    }
    dom.live.entry(id).or_default().checked = Some(on);
}

/// The options of the `<select>` an option is in (if any).
fn select_of(dom: &Dom, o: NodeId) -> Option<NodeId> {
    let p = dom.parent(o);
    match dom.tag(p) {
        Some("select") => Some(p),
        Some("optgroup") if dom.tag(dom.parent(p)) == Some("select") => Some(dom.parent(p)),
        _ => None,
    }
}

/// Sets an option's selectedness (in a single-choice select, choosing one
/// unchooses the rest).
fn set_selected(dom: &mut Dom, o: NodeId, on: bool) {
    if on {
        if let Some(sel) = select_of(dom, o).filter(|&s| dom.attr(s, "multiple").is_none()) {
            for x in descendants(dom, sel) {
                if x != o && dom.tag(x) == Some("option") {
                    dom.live.entry(x).or_default().selected = Some(false);
                }
            }
        }
    }
    dom.live.entry(o).or_default().selected = Some(on);
}

/// form.reset() and reset buttons: a cancelable "reset" event, then the reset.
fn reset(i: &mut Interp, st: &S, form: NodeId) {
    let ev = make_event(i, st, "reset", true, true);
    if dispatch(i, st, form, &ev) {
        let mut s = st.borrow_mut();
        reset_form(&mut s.dom, form);
        s.generation += 1;
    }
}

/// A form's reset: every control goes back to what its markup says.
fn reset_form(dom: &mut Dom, form: NodeId) {
    for x in descendants(dom, form) {
        if matches!(dom.tag(x), Some("input" | "textarea" | "option")) {
            dom.live.remove(&x);
        }
    }
}

fn option_value(dom: &Dom, o: NodeId) -> String {
    dom.attr(o, "value").map(str::to_string).unwrap_or_else(|| dom.text(o).trim().to_string())
}

fn set_field_value(dom: &mut Dom, id: NodeId, v: &str) {
    match dom.tag(id) {
        Some("textarea") => dom.live.entry(id).or_default().value = Some(v.replace("\r\n", "\n").replace('\r', "\n")),
        Some("input") => match value_mode(dom, id) {
            // An input is one line: line breaks are dropped.
            ValueMode::Value => dom.live.entry(id).or_default().value = Some(v.replace(['\r', '\n'], "")),
            ValueMode::Filename => {}
            _ => set_attr(dom, id, "value", v),
        },
        Some("select") => {
            // Every option unchosen, then the first with this value chosen.
            let options: Vec<NodeId> = descendants(dom, id).into_iter().filter(|&o| dom.tag(o) == Some("option")).collect();
            let pick = options.iter().copied().find(|&o| option_value(dom, o) == v);
            for o in options {
                dom.live.entry(o).or_default().selected = Some(Some(o) == pick);
            }
        }
        _ => set_attr(dom, id, "value", v),
    }
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Submits a form: navigates to its action, GET with the fields as the query or
/// POST with them as the body (url-encoded, multipart or plain text).
fn submit(i: &mut Interp, st: &S, form: NodeId, submitter: Option<NodeId>) {
    if !fire(i, st, form, "submit", true) {
        return;
    }
    flush(i, st);
    let mut s = st.borrow_mut();
    let dom = &s.dom;
    let mut pairs = Vec::new();
    for f in descendants(dom, form) {
        let Some(tag) = dom.tag(f) else { continue };
        if !matches!(tag, "input" | "select" | "textarea" | "button") || dom.attr(f, "disabled").is_some() {
            continue;
        }
        let Some(name) = dom.attr(f, "name").filter(|n| !n.is_empty()) else { continue };
        let ty = input_type(dom, f);
        if tag == "button" || matches!(ty.as_str(), "submit" | "image" | "reset" | "button") {
            if Some(f) != submitter || ty == "reset" {
                continue;
            }
        }
        if matches!(ty.as_str(), "checkbox" | "radio") && tag == "input" {
            if !dom.checked(f) {
                continue;
            }
            pairs.push((name.to_string(), dom.attr(f, "value").unwrap_or("on").to_string()));
            continue;
        }
        pairs.push((name.to_string(), field_value(dom, f)));
    }
    // The submit button can override the form's action, method and encoding.
    let attr = |name: &str| {
        let over = submitter.and_then(|b| dom.attr(b, &format!("form{name}"))).filter(|v| !v.trim().is_empty());
        over.or_else(|| dom.attr(form, name)).map(|v| v.trim().to_string())
    };
    let action = attr("action").filter(|a| !a.is_empty()).map(|a| resolve_url(&s.base(), &a)).unwrap_or_else(|| s.url.clone());
    let method = attr("method").map(|m| m.to_ascii_uppercase()).filter(|m| m == "POST" || m == "DIALOG").unwrap_or_else(|| "GET".into());
    if method == "DIALOG" {
        return;
    }
    let query = form_urlencode(&pairs);
    s.navigate = Some(if method == "POST" {
        let enctype = attr("enctype").unwrap_or_default().to_ascii_lowercase();
        if enctype == "multipart/form-data" {
            let boundary = format!("----VolantFormBoundary{:x}", s.generation.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ pairs.len() as u64);
            let mut body = String::new();
            for (k, v) in &pairs {
                body.push_str(&format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n{v}\r\n", k.replace('"', "%22")));
            }
            body.push_str(&format!("--{boundary}--\r\n"));
            Navigation { url: action, method, body: Some(body.into_bytes()), content_type: Some(format!("multipart/form-data; boundary={boundary}")), referrer: None }
        } else if enctype == "text/plain" {
            let body: String = pairs.iter().map(|(k, v)| format!("{k}={v}\r\n")).collect();
            Navigation { url: action, method, body: Some(body.into_bytes()), content_type: Some("text/plain".into()), referrer: None }
        } else {
            Navigation { url: action, method, body: Some(query.into_bytes()), content_type: Some("application/x-www-form-urlencoded".into()), referrer: None }
        }
    } else {
        // A GET form replaces the action's query; its fragment goes.
        let base = action.split(['?', '#']).next().unwrap_or(&action).to_string();
        Navigation::get(format!("{base}?{query}"))
    });
}

/// The headers a browser adds to a page's request: `Referer`, and `Origin` when it isn't a GET.
pub fn request_context(headers: &mut Vec<(String, String)>, page: &str, method: &str) {
    let has = |h: &[(String, String)], n: &str| h.iter().any(|(k, _)| k.eq_ignore_ascii_case(n));
    if !page.starts_with("http") {
        return;
    }
    if !has(headers, "referer") {
        headers.push(("Referer".into(), page.split('#').next().unwrap_or(page).to_string()));
    }
    if method != "GET" && method != "HEAD" && !has(headers, "origin") {
        if let Some(u) = volant_core::http::Url::parse(page) {
            headers.push(("Origin".into(), u.origin()));
        }
    }
}

/// The origin of a web address (`https://example.com:8443`), or `null`.
pub fn origin_of(url: &str) -> String {
    volant_core::http::Url::parse(url).map(|u| u.origin()).unwrap_or_else(|| "null".into())
}

/// Request headers a page may send anywhere without asking first (CORS "safelisted").
fn safelisted(name: &str, value: &str) -> bool {
    match name.to_ascii_lowercase().as_str() {
        "accept" | "accept-language" | "content-language" => value.len() <= 128,
        "content-type" => {
            let mime = value.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
            matches!(mime.as_str(), "application/x-www-form-urlencoded" | "multipart/form-data" | "text/plain")
        }
        _ => false,
    }
}

/// Did the server let `origin` read this answer?
fn cors_allows(headers: &[(String, String)], origin: &str, include: bool) -> bool {
    let h = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.trim());
    let allowed = match h("access-control-allow-origin") {
        Some("*") => !include,
        Some(o) => o == origin,
        None => false,
    };
    allowed && (!include || h("access-control-allow-credentials") == Some("true"))
}

/// A cross-origin check in progress: what [`cors_prepare`] settled.
struct Cors {
    origin: String,
    include: bool,
    /// Whether cookies go with the request.
    cookies: bool,
    /// `mode: 'no-cors'` to another origin: sent, but the page learns nothing of the answer.
    opaque: bool,
}

/// Before a page's `fetch`/XHR goes out, under the same-origin policy: another
/// origin's answer is only readable if it allows it (CORS, with a preflight,
/// sent with `ask`, when the request isn't a simple one), and cookies go to
/// other origins only with `credentials: 'include'`. Leaves in `headers` what
/// to send. `Err` says why it was refused, as the console shows it.
fn cors_prepare(ask: &mut dyn FnMut(&Request) -> Option<Reply>, page: &str, method: &str, url: &str, headers: &mut Vec<(String, String)>, credentials: &str, mode: &str) -> Result<Cors, String> {
    let fail = || format!("TypeError: Failed to fetch {url}");
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(fail());
    }
    // Pages can't set the headers that carry the browser's own word.
    headers.retain(|(k, _)| {
        let k = k.to_ascii_lowercase();
        !(matches!(k.as_str(), "cookie" | "cookie2" | "host" | "origin" | "referer" | "connection" | "content-length" | "transfer-encoding" | "keep-alive" | "te" | "trailer" | "upgrade" | "via" | "expect" | "date" | "dnt") || k.starts_with("proxy-") || k.starts_with("sec-"))
    });
    let origin = origin_of(page);
    let same = origin_of(url) == origin;
    let include = credentials == "include";
    let cookies = match credentials {
        "omit" => false,
        "include" => true,
        _ => same,
    };
    let simple_method = matches!(method, "GET" | "HEAD" | "POST");
    if !same {
        match mode {
            "same-origin" => return Err(format!("Blocked: {url} isn't on this page's origin (mode: same-origin)")),
            // A worker's importScripts() runs scripts from anywhere, as <script> does
            // (the prelude's own word: `fetch` takes no such mode from pages).
            "classic-script" if simple_method => {
                request_context(headers, page, method);
                return Ok(Cors { origin: origin_of(url), include, cookies, opaque: false });
            }
            "no-cors" => {
                if !simple_method {
                    return Err(fail());
                }
                headers.retain(|(k, v)| safelisted(k, v));
                request_context(headers, page, method);
                return Ok(Cors { origin, include, cookies, opaque: true });
            }
            _ => {}
        }
        // Anything beyond a simple request needs the server's permission first.
        let mut extra: Vec<String> = headers.iter().filter(|(k, v)| !safelisted(k, v)).map(|(k, _)| k.to_ascii_lowercase()).collect();
        extra.sort();
        extra.dedup();
        // (An EventSource's own headers need no asking: "event-source" is the prelude's word for it.)
        if mode != "event-source" && (!simple_method || !extra.is_empty()) {
            let mut pre = vec![("Origin".to_string(), origin.clone()), ("Access-Control-Request-Method".to_string(), method.to_string())];
            if !extra.is_empty() {
                pre.push(("Access-Control-Request-Headers".into(), extra.join(",")));
            }
            request_context(&mut pre, page, "OPTIONS");
            let req = Request { method: "OPTIONS", url, headers: &pre, body: None, credentials: false, initiator: Some(page), navigation: false, dest: Dest::Fetch };
            let r = ask(&req).ok_or_else(fail)?;
            let list = |n: &str| -> Vec<String> {
                r.headers.iter().filter(|(k, _)| k == n).flat_map(|(_, v)| v.split(',').map(|x| x.trim().to_ascii_lowercase()).collect::<Vec<_>>()).collect()
            };
            let methods = list("access-control-allow-methods");
            let allowed_headers = list("access-control-allow-headers");
            let ok = r.success()
                && cors_allows(&r.headers, &origin, include)
                && (simple_method || methods.iter().any(|m| m.eq_ignore_ascii_case(method)) || (!include && methods.iter().any(|m| m == "*")))
                && extra.iter().all(|h| allowed_headers.contains(h) || (!include && h != "authorization" && allowed_headers.iter().any(|a| a == "*")));
            if !ok {
                return Err(format!("Blocked by CORS: {origin} may not {method} {url} (the server's preflight didn't allow it)"));
            }
        }
        headers.push(("Origin".into(), origin.clone()));
    }
    request_context(headers, page, method);
    Ok(Cors { origin, include, cookies, opaque: false })
}

/// The answer to a request [`cors_prepare`] let through, as the page may see it.
fn cors_answer(c: &Cors, url: &str, mut r: Reply) -> Result<Reply, String> {
    if c.opaque {
        return Ok(Reply::ok(0, "", Vec::new()));
    }
    // Where it ended up (a same-origin request may have been redirected away).
    if r.url.is_empty() {
        r.url = url.to_string();
    }
    if origin_of(&r.url) != c.origin {
        if !cors_allows(&r.headers, &c.origin, c.include) {
            return Err(format!("Blocked by CORS: {} didn't allow {} to read it", r.url, c.origin));
        }
        // Only the headers the server chose to show.
        let expose: Vec<String> = r.headers.iter().filter(|(k, _)| k == "access-control-expose-headers").flat_map(|(_, v)| v.split(',').map(|x| x.trim().to_ascii_lowercase()).collect::<Vec<_>>()).collect();
        let all = !c.include && expose.iter().any(|e| e == "*");
        r.headers.retain(|(k, _)| {
            matches!(k.as_str(), "cache-control" | "content-language" | "content-length" | "content-type" | "expires" | "last-modified" | "pragma") || (all && k != "set-cookie") || expose.contains(k)
        });
    }
    Ok(r)
}

/// A page's `fetch`/XHR while it waits (see [`cors_prepare`] for the rules).
#[allow(clippy::too_many_arguments)]
pub fn cors_fetch(host: &dyn Host, page: &str, method: &str, url: &str, mut headers: Vec<(String, String)>, body: Option<&[u8]>, credentials: &str, mode: &str) -> Result<Reply, String> {
    // A data: URL's body is in the URL (Fetch's scheme fetch: any method, no CORS).
    if url.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:")) {
        return volant_core::base64::data_url(url).map(|(mime, body)| Reply::ok(200, &mime, body)).ok_or_else(|| format!("TypeError: Failed to fetch {url}"));
    }
    let c = cors_prepare(&mut |r| host.request(r), page, method, url, &mut headers, credentials, mode)?;
    let req = Request { method, url, headers: &headers, body, credentials: c.cookies, initiator: Some(page), navigation: false, dest: Dest::Fetch };
    let r = host.request(&req).ok_or_else(|| format!("TypeError: Failed to fetch {url}"))?;
    cors_answer(&c, url, r)
}

/// `application/x-www-form-urlencoded` (spaces as `+`).
fn form_urlencode(pairs: &[(String, String)]) -> String {
    pairs.iter().map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v))).collect::<Vec<_>>().join("&")
}

/// The element a click at `target` activates: the target or (for a click
/// that bubbles) its nearest ancestor with an activation behavior.
fn activation_target(dom: &Dom, target: NodeId, bubbles: bool) -> Option<NodeId> {
    let has = |d: &Dom, n: NodeId| {
        matches!(d.tag(n), Some("a" | "area")) && d.attr(n, "href").is_some() || matches!(d.tag(n), Some("button" | "input" | "select" | "textarea" | "summary" | "label"))
    };
    if bubbles { closest(dom, target, has) } else { has(dom, target).then_some(target) }
}

/// What a checkbox or radio button looked like before a click changed it
/// ahead of the listeners (HTML's legacy-pre-activation behavior).
struct PreActivation {
    input: NodeId,
    was: bool,
    /// The radio buttons of its group that were checked.
    others: Vec<NodeId>,
}

fn pre_activate(st: &S, target: NodeId, bubbles: bool) -> Option<PreActivation> {
    let mut s = st.borrow_mut();
    let n = activation_target(&s.dom, target, bubbles)?;
    if s.dom.tag(n) != Some("input") {
        return None;
    }
    let ty = input_type(&s.dom, n);
    let was = s.dom.checked(n);
    let others = match ty.as_str() {
        "checkbox" => {
            set_checked(&mut s.dom, n, !was);
            Vec::new()
        }
        "radio" => {
            let others: Vec<NodeId> = radio_group(&s.dom, n).into_iter().filter(|&x| x != n && s.dom.checked(x)).collect();
            set_checked(&mut s.dom, n, true);
            others
        }
        _ => return None,
    };
    s.generation += 1;
    Some(PreActivation { input: n, was, others })
}

/// The other radio buttons a radio button unchecks: same name, same form (or
/// none), same tree.
fn radio_group(dom: &Dom, n: NodeId) -> Vec<NodeId> {
    let name = dom.attr(n, "name").unwrap_or("");
    if name.is_empty() {
        return vec![n];
    }
    let form_of = |x: NodeId| closest(dom, x, |d, y| d.tag(y) == Some("form"));
    let root_of = |mut x: NodeId| {
        while dom.nodes[x as usize].parent != x {
            x = dom.nodes[x as usize].parent;
        }
        x
    };
    let (form, root) = (form_of(n), root_of(n));
    descendants(dom, root)
        .into_iter()
        .chain(std::iter::once(root))
        .filter(|&x| dom.tag(x) == Some("input") && dom.attr(x, "name") == Some(name) && input_type(dom, x) == "radio" && form_of(x) == form)
        .collect()
}

/// A click: the checkbox or radio button changes first, the event goes out,
/// then either the change is undone (cancelled) or the click's activation
/// behavior runs. Returns false if cancelled.
fn dispatch_click(i: &mut Interp, st: &S, target: NodeId, ev: &Value) -> bool {
    let bubbles = matches!(i.get(ev, "bubbles"), Ok(Value::Bool(true)));
    let pre = pre_activate(st, target, bubbles);
    let ok = dispatch(i, st, target, ev);
    if !ok {
        if let Some(p) = pre {
            let mut s = st.borrow_mut();
            s.dom.live.entry(p.input).or_default().checked = Some(p.was);
            for x in p.others {
                s.dom.live.entry(x).or_default().checked = Some(true);
            }
            s.generation += 1;
        }
        return false;
    }
    activate(i, st, target, bubbles, pre.as_ref());
    true
}

/// What a click does when no script cancelled it.
fn activate(i: &mut Interp, st: &S, target: NodeId, bubbles: bool, pre: Option<&PreActivation>) {
    enum Act {
        Link(String),
        Hash(String),
        Script(String),
        Toggle(NodeId, bool),
        Submit(NodeId, NodeId),
        Reset(NodeId),
        Focus(NodeId),
        Select(NodeId),
        Details(NodeId),
        Label(NodeId),
        None,
    }
    let act = {
        let s = st.borrow();
        let dom = &s.dom;
        let el = activation_target(dom, target, bubbles);
        match el {
            None => Act::None,
            Some(n) => match dom.tag(n).unwrap_or("") {
                "a" | "area" => {
                    let href = dom.attr(n, "href").unwrap_or("");
                    match href.trim().strip_prefix("javascript:") {
                        Some(code) => Act::Script(code.to_string()),
                        None => {
                            let abs = resolve_url(&s.base(), href);
                            // Another place on this page: no new page, just the address and a scroll.
                            let same_doc = abs.split('#').next() == s.url.split('#').next() && href.contains('#');
                            if same_doc { Act::Hash(abs) } else { Act::Link(abs) }
                        }
                    }
                }
                "summary" => dom.parent(n).ne(&n).then(|| Act::Details(dom.parent(n))).unwrap_or(Act::None),
                "label" => match dom.attr(n, "for") {
                    Some(f) => (0..dom.nodes.len() as NodeId).find(|&x| dom.attr(x, "id") == Some(f)).map(Act::Label).unwrap_or(Act::None),
                    None => descendants(dom, n).into_iter().find(|&x| matches!(dom.tag(x), Some("input" | "select" | "textarea"))).map(Act::Label).unwrap_or(Act::None),
                },
                "select" => Act::Select(n),
                "textarea" => Act::Focus(n),
                "button" | "input" => {
                    let ty = if dom.tag(n) == Some("button") { dom.attr(n, "type").unwrap_or("submit").to_ascii_lowercase() } else { input_type(dom, n) };
                    let form = closest(dom, n, |d, x| d.tag(x) == Some("form"));
                    match ty.as_str() {
                        "checkbox" => Act::Toggle(n, false),
                        "radio" => Act::Toggle(n, true),
                        "submit" | "image" => form.map(|f| Act::Submit(f, n)).unwrap_or(Act::None),
                        "reset" => form.map(Act::Reset).unwrap_or(Act::None),
                        _ if dom.tag(n) == Some("input") && is_text_field(dom, n) => Act::Focus(n),
                        _ => Act::None,
                    }
                }
                _ => Act::None,
            },
        }
    };
    match act {
        Act::Link(url) => st.borrow_mut().navigate = Some(Navigation::get(url)),
        Act::Hash(url) => {
            let changed = {
                let mut s = st.borrow_mut();
                let changed = s.url != url;
                s.url = url;
                s.generation += 1; // the app scrolls to the target
                s.scroll_to_anchor = true;
                changed
            };
            if changed {
                fire(i, st, WINDOW, "hashchange", false);
            }
        }
        Act::Script(_) if !st.borrow().scripting => {}
        Act::Script(code) => {
            let code = code.replace("%20", " ");
            if let Err(e) = i.run(&code) {
                i.errors.push(e);
            }
        }
        Act::Toggle(n, _) if pre.is_some_and(|p| p.input == n) => {
            // Changed before the listeners ran: now say so (a radio button
            // that was already on didn't change).
            let p = pre.expect("pre-activation");
            let radio = input_type(&st.borrow().dom, n) == "radio";
            if !(radio && p.was) && connected(&st.borrow().dom, n) {
                fire(i, st, n, "input", true);
                fire(i, st, n, "change", true);
            }
        }
        Act::Toggle(n, radio) => {
            {
                let mut s = st.borrow_mut();
                let on = radio || !s.dom.checked(n);
                set_checked(&mut s.dom, n, on);
                s.generation += 1;
            }
            fire(i, st, n, "input", true);
            fire(i, st, n, "change", true);
        }
        Act::Submit(form, by) => submit(i, st, form, Some(by)),
        Act::Reset(form) => reset(i, st, form),
        Act::Focus(n) => focus(i, st, Some(n)),
        Act::Label(n) => {
            let is_check = matches!(input_type(&st.borrow().dom, n).as_str(), "checkbox" | "radio");
            if is_check {
                // The control's click(): nothing for a disabled one.
                if st.borrow().dom.attr(n, "disabled").is_none() {
                    let ev = make_event(i, st, "click", true, true);
                    dispatch_click(i, st, n, &ev);
                }
            } else {
                focus(i, st, Some(n));
            }
        }
        Act::Select(n) => {
            // The app shows the options as a menu (see `Runtime::take_menu`).
            focus(i, st, Some(n));
            if st.borrow().dom.attr(n, "disabled").is_none() {
                st.borrow_mut().menu = Some(n);
            }
        }
        Act::Details(d) => {
            let mut s = st.borrow_mut();
            if s.dom.attr(d, "open").is_some() {
                remove_attr(&mut s.dom, d, "open");
            } else {
                set_attr(&mut s.dom, d, "open", "");
            }
            s.generation += 1;
        }
        Act::None => {}
    }
}

fn focus(i: &mut Interp, st: &S, n: Option<NodeId>) {
    let old = st.borrow().focus;
    if old == n {
        return;
    }
    if let Some(o) = old {
        fire(i, st, o, "blur", false);
        fire(i, st, o, "focusout", true);
    }
    {
        let mut s = st.borrow_mut();
        s.focus = n;
        s.caret = n.map(|f| field_value(&s.dom, f).chars().count()).unwrap_or(0);
        s.generation += 1; // the caret and :focus styles move
    }
    if let Some(n) = n {
        fire(i, st, n, "focus", false);
        fire(i, st, n, "focusin", true);
    }
}

// ------------------------------------------------------------------ the API

/// `window.webkit.messageHandlers`, for a document its host lets talk to it (the browser's own pages).
fn install_message_handlers(i: &Interp, host: &Rc<dyn Host>, url: &str) {
    let names = host.message_handlers(url);
    if names.is_empty() {
        return;
    }
    let plain = |i: &Interp| match i.obj(Kind::Plain) {
        Value::Obj(o) => o,
        _ => unreachable!("a new object"),
    };
    let handlers = plain(i);
    for name in names {
        let h = plain(i);
        let (host, handler) = (host.clone(), name.clone());
        def(i, &h, "postMessage", move |i, _t, a| {
            let text = i.to_str(a.first().unwrap_or(&Value::Undefined))?;
            host.post_message(&handler, &text);
            Ok(Value::Undefined)
        });
        handlers.borrow_mut().set_own(&name, Value::Obj(h));
    }
    let webkit = plain(i);
    webkit.borrow_mut().set_own("messageHandlers", Value::Obj(handlers));
    i.global_obj.borrow_mut().set_own("webkit", Value::Obj(webkit));
}

fn install(i: &mut Interp, st: &S) {
    // Named access: an element's id works as a global name (when nothing else has it).
    {
        let st = st.clone();
        i.global_fallback = Some(Rc::new(move |i: &mut Interp, k: &str| {
            let found = {
                let s = st.borrow();
                descendants(&s.dom, ROOT).into_iter().find(|&n| s.dom.attr(n, "id") == Some(k))
            }?;
            Some(wrap(i, &st, found))
        }));
    }
    let mk = |i: &Interp, proto: Option<Obj>| -> Obj {
        let o = i.obj(Kind::Plain);
        let Value::Obj(o) = o else { unreachable!() };
        o.borrow_mut().set_proto(proto);
        o
    };
    let node = mk(i, Some(i.object_proto.clone()));
    let element = mk(i, Some(node.clone()));
    let character_data = mk(i, Some(node.clone()));
    let text = mk(i, Some(character_data.clone()));
    let comment = mk(i, Some(character_data.clone()));
    let pi = mk(i, Some(character_data.clone()));
    let cdata = mk(i, Some(text.clone()));
    let doctype = mk(i, Some(node.clone()));
    let fragment = mk(i, Some(node.clone()));
    let shadow_root = mk(i, Some(fragment.clone()));
    let document = mk(i, Some(node.clone()));
    let class_list = mk(i, Some(i.object_proto.clone()));
    let style_p = mk(i, Some(i.object_proto.clone()));
    let event = mk(i, Some(i.object_proto.clone()));
    let html_element = mk(i, Some(element.clone()));
    let html_document = mk(i, Some(document.clone()));
    let node_list = mk(i, Some(i.array_proto.clone()));
    // Each element interface: (name, its tags, the interface it extends).
    let mut by_tag: HashMap<&'static str, Obj> = HashMap::new();
    let mut svg_tags: HashMap<&'static str, Obj> = HashMap::new();
    let mut ifaces: Vec<(&'static str, Obj)> = Vec::new();
    let media = mk(i, Some(html_element.clone()));
    let svg = mk(i, Some(element.clone()));
    let svg_graphics = mk(i, Some(svg.clone()));
    let mathml = mk(i, Some(element.clone()));
    let unknown = mk(i, Some(html_element.clone()));
    ifaces.extend([("HTMLMediaElement", media.clone()), ("SVGElement", svg.clone()), ("SVGGraphicsElement", svg_graphics.clone()), ("MathMLElement", mathml.clone()), ("HTMLUnknownElement", unknown.clone())]);
    for (name, tags, parent) in ELEMENT_INTERFACES {
        let parent = match *parent {
            "media" => &media,
            "svg" => &svg,
            "svg-graphics" => &svg_graphics,
            "mathml" => &mathml,
            _ => &html_element,
        };
        let is_svg = parent.as_ptr() == svg.as_ptr() || parent.as_ptr() == svg_graphics.as_ptr();
        let proto = mk(i, Some(parent.clone()));
        for t in tags.iter() {
            if is_svg {
                svg_tags.entry(t).or_insert_with(|| proto.clone());
            } else {
                by_tag.entry(t).or_insert_with(|| proto.clone());
            }
        }
        ifaces.push((name, proto));
    }
    // HTML's elements that are plain HTMLElements.
    for t in HTML_PLAIN {
        by_tag.entry(t).or_insert_with(|| html_element.clone());
    }
    let xml_document = mk(i, Some(document.clone()));
    st.borrow_mut().protos = Some(Protos {
        html_element: html_element.clone(),
        by_tag,
        svg_tags,
        element: element.clone(),
        svg: svg.clone(),
        mathml: mathml.clone(),
        unknown: unknown.clone(),
        html_document: html_document.clone(),
        xml_document: xml_document.clone(),
        node: node.clone(),
        text: text.clone(),
        comment: comment.clone(),
        doctype: doctype.clone(),
        pi: pi.clone(),
        cdata: cdata.clone(),
        fragment: fragment.clone(),
        shadow_root: shadow_root.clone(),
        class_list: class_list.clone(),
        style: style_p.clone(),
        event: event.clone(),
        node_list: node_list.clone(),
    });

    // Constructors, for instanceof.
    let ctor = |i: &mut Interp, name: &str, proto: &Obj| {
        let f = i.native(|i, _t, _a| i.throw("TypeError", "Illegal constructor"));
        if let Value::Obj(fo) = &f {
            fo.borrow_mut().set_own("prototype", Value::Obj(proto.clone()));
            fo.borrow_mut().set_own("name", str_val(name));
        }
        proto.borrow_mut().set_own("constructor", f.clone());
        i.realms[0].0.borrow_mut().set_own(name, f.clone());
        f
    };
    let node_ctor = ctor(i, "Node", &node);
    let element_ctor = ctor(i, "Element", &element);
    ctor(i, "CharacterData", &character_data);
    ctor(i, "Text", &text);
    ctor(i, "Comment", &comment);
    ctor(i, "ProcessingInstruction", &pi);
    ctor(i, "CDATASection", &cdata);
    ctor(i, "DocumentType", &doctype);
    ctor(i, "DocumentFragment", &fragment);
    ctor(i, "Document", &document);
    ctor(i, "Event", &event);
    ctor(i, "CSSStyleDeclaration", &style_p);
    ctor(i, "DOMTokenList", &class_list);
    #[rustfmt::skip]
    let node_types = [("ELEMENT_NODE", 1.0), ("ATTRIBUTE_NODE", 2.0), ("TEXT_NODE", 3.0), ("CDATA_SECTION_NODE", 4.0), ("ENTITY_REFERENCE_NODE", 5.0),
        ("ENTITY_NODE", 6.0), ("PROCESSING_INSTRUCTION_NODE", 7.0), ("COMMENT_NODE", 8.0), ("DOCUMENT_NODE", 9.0), ("DOCUMENT_TYPE_NODE", 10.0),
        ("DOCUMENT_FRAGMENT_NODE", 11.0), ("NOTATION_NODE", 12.0), ("DOCUMENT_POSITION_DISCONNECTED", 1.0), ("DOCUMENT_POSITION_PRECEDING", 2.0),
        ("DOCUMENT_POSITION_FOLLOWING", 4.0), ("DOCUMENT_POSITION_CONTAINS", 8.0), ("DOCUMENT_POSITION_CONTAINED_BY", 16.0),
        ("DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC", 32.0)];
    for (k, v) in node_types {
        if let Value::Obj(n) = &node_ctor {
            n.borrow_mut().set_own(k, Value::Num(v));
        }
        node.borrow_mut().set_own(k, Value::Num(v));
    }
    let _ = element_ctor;
    ctor(i, "HTMLElement", &html_element);
    ctor(i, "HTMLDocument", &html_document);
    ctor(i, "XMLDocument", &xml_document);
    ctor(i, "NodeList", &node_list);
    node_list.borrow_mut().set_own("\0@toStringTag", str_val("NodeList"));
    def(i, &node_list, "item", |i, t, a| {
        let n = i.to_number(&arg(&a, 0))?;
        let v = i.get(&t, &(if n.is_finite() && n >= 0.0 { n as usize } else { usize::MAX }).to_string())?;
        Ok(if matches!(v, Value::Undefined) { Value::Null } else { v })
    });
    def(i, &node_list, "namedItem", |i, t, a| {
        let name = i.to_str(&arg(&a, 0))?;
        for el in volant_js::builtins::items(i, &t)? {
            for k in ["id", "name"] {
                if let Value::Str(v) = i.get(&el, k)? {
                    if *v == *name {
                        return Ok(el);
                    }
                }
            }
        }
        Ok(Value::Null)
    });
    for (name, proto) in &ifaces {
        ctor(i, name, proto);
        proto.borrow_mut().set_own("\0@toStringTag", str_val(name));
    }
    ctor(i, "ShadowRoot", &shadow_root);
    shadow_root.borrow_mut().set_own("\0@toStringTag", str_val("ShadowRoot"));
    // Event handler properties (`el.onclick = f`), on HTMLElement's prototype as in browsers.
    for (ev, everywhere) in EVENT_HANDLERS.iter().map(|e| (e, true)).chain(DOCUMENT_HANDLERS.iter().map(|e| (e, false))) {
        let key = format!("\0on{ev}");
        let k2 = key.clone();
        let st2 = st.clone();
        let get = i.native(move |i, t, _a| {
            let own = match &t {
                Value::Obj(o) => match o.borrow().get_own(&k2) {
                    Some(Slot::Data(v)) => Some(v.clone()),
                    _ => None,
                },
                _ => return Ok(Value::Undefined),
            };
            if let Some(v) = own {
                return Ok(v);
            }
            // From its content attribute (`<div onclick="…">`), compiled when first asked for.
            let n = match node_of(&t) {
                Some(n) if st2.borrow().dom.attr(n, &format!("on{ev}")).is_some() => n,
                _ => return Ok(Value::Null),
            };
            Ok(inline_handler(i, &st2, n, ev).unwrap_or(Value::Null))
        });
        let set = i.native(move |_i, t, a| {
            if let Value::Obj(o) = &t {
                let v = arg(&a, 0);
                o.borrow_mut().set_own(&key, if Interp::is_callable(&v) { v } else { Value::Null });
            }
            Ok(Value::Undefined)
        });
        if everywhere {
            for proto in [&html_element, &svg, &mathml] {
                proto.borrow_mut().set_slot(&format!("on{ev}"), Slot::accessor(Some(get.clone()), Some(set.clone())));
            }
        }
        html_document.borrow_mut().set_slot(&format!("on{ev}"), Slot::accessor(Some(get), Some(set)));
        if !everywhere {
            continue;
        }
        // On window they're plain properties, so `onload = f` works as a global too.
        let mut g = i.realms[0].0.borrow_mut();
        if g.get_own(&format!("on{ev}")).is_none() {
            g.set_own(&format!("on{ev}"), Value::Null);
        }
    }
    for ev in ["message", "messageerror", "popstate", "hashchange", "beforeunload", "unload", "pageshow", "pagehide", "online", "offline", "storage", "languagechange", "unhandledrejection", "rejectionhandled", "orientationchange", "devicemotion", "deviceorientation"] {
        let mut g = i.realms[0].0.borrow_mut();
        if g.get_own(&format!("on{ev}")).is_none() {
            g.set_own(&format!("on{ev}"), Value::Null);
        }
    }

    // Object.prototype.toString tags (libraries tell plain objects from host objects by these).
    for (o, tag) in [(&comment, "Comment"), (&doctype, "DocumentType"), (&pi, "ProcessingInstruction"), (&cdata, "CDATASection"), (&fragment, "DocumentFragment"), (&character_data, "CharacterData"), (&element, "Element"), (&html_element, "HTMLElement"), (&text, "Text"), (&document, "Document"), (&html_document, "HTMLDocument"), (&node, "Node"), (&event, "Event"), (&class_list, "DOMTokenList"), (&style_p, "CSSStyleDeclaration")] {
        o.borrow_mut().set_own("\0@toStringTag", str_val(tag));
    }
    i.realms[0].0.borrow_mut().set_own("\0@toStringTag", str_val("Window"));

    // ---------------------------------------------------------- events
    fn prevent(i: &mut Interp, t: &Value) -> Res<()> {
        if matches!(i.get(t, "cancelable"), Ok(Value::Bool(true))) && !matches!(i.get(t, "\0passive"), Ok(Value::Bool(true))) {
            i.set(t, "defaultPrevented", Value::Bool(true))?;
        }
        Ok(())
    }
    def(i, &event, "preventDefault", |i, t, _a| {
        prevent(i, &t)?;
        Ok(Value::Undefined)
    });
    def(i, &event, "stopPropagation", |i, t, _a| {
        i.set(&t, "\0stop", Value::Bool(true))?;
        Ok(Value::Undefined)
    });
    // The legacy flags: returnValue (false cancels) and cancelBubble (true stops).
    let get = i.native(|i, t, _a| Ok(Value::Bool(!matches!(i.get(&t, "defaultPrevented"), Ok(Value::Bool(true))))));
    let set = i.native(|i, t, a| {
        if !Interp::truthy(&arg(&a, 0)) {
            prevent(i, &t)?;
        }
        Ok(Value::Undefined)
    });
    event.borrow_mut().set_slot("returnValue", Slot::accessor(Some(get), Some(set)));
    let get = i.native(|i, t, _a| Ok(Value::Bool(matches!(i.get(&t, "\0stop"), Ok(Value::Bool(true))))));
    let set = i.native(|i, t, a| {
        if Interp::truthy(&arg(&a, 0)) {
            i.set(&t, "\0stop", Value::Bool(true))?;
        }
        Ok(Value::Undefined)
    });
    event.borrow_mut().set_slot("cancelBubble", Slot::accessor(Some(get), Some(set)));
    def(i, &event, "stopImmediatePropagation", |i, t, _a| {
        i.set(&t, "\0stop", Value::Bool(true))?;
        i.set(&t, "\0stopNow", Value::Bool(true))?;
        Ok(Value::Undefined)
    });
    def(i, &event, "composedPath", |i, t, _a| {
        let p = i.get(&t, "\0path")?;
        if matches!(p, Value::Obj(_)) {
            let len = i.get(&p, "length")?;
            let n = i.to_number(&len)? as usize;
            let mut out = Vec::with_capacity(n);
            for k in 0..n {
                out.push(i.get(&p, &k.to_string())?);
            }
            return Ok(i.array(out));
        }
        Ok(i.array(Vec::new()))
    });
    let st2 = st.clone();
    let make = i.native(move |i, _t, a| {
        // __makeEvent(type, init): what the Event constructors in the prelude build on.
        let ty = i.to_str(&arg(&a, 0))?;
        let init = arg(&a, 1);
        let flag = |i: &mut Interp, k: &str| -> Res<bool> { Ok(matches!(init, Value::Obj(_)) && Interp::truthy(&i.get(&init, k)?)) };
        let (b, c) = (flag(i, "bubbles")?, flag(i, "cancelable")?);
        let e = make_event(i, &st2, &ty, b, c);
        i.set(&e, "isTrusted", Value::Bool(false))?;
        if let Value::Obj(io) = &init {
            let keys = io.borrow().own_keys();
            for k in keys {
                let v = i.get(&init, &k)?;
                i.set(&e, &k, v)?;
            }
        }
        Ok(e)
    });
    i.realms[0].0.borrow_mut().set_own("__makeEvent", make);
    // __cssAnimations(): [element, name, duration, delay, iterations, elapsed] of each CSS
    // animation running or holding a frame (for getAnimations()).
    let st2 = st.clone();
    let f = i.native(move |i, _t, _a| {
        flush(i, &st2);
        scan_animations(i, &st2);
        let keyframes = {
            let mut s = st2.borrow_mut();
            let c = cascade_of(&mut s, ROOT, &[]);
            c.keyframes.keys().cloned().collect::<std::collections::HashSet<String>>()
        };
        let mut out = Vec::new();
        let runs = css_animations(&st2, &keyframes);
        let fills: HashMap<(NodeId, String), bool> = with_styles(&st2, ROOT, |_dom, style| {
            let mut m = HashMap::new();
            for &(n, _) in &runs {
                if let Some(a) = &style(n).animations {
                    for one in a.each() {
                        m.insert((n, one.name.to_string()), matches!(one.fill, "forwards" | "both"));
                    }
                }
            }
            m
        })
        .unwrap_or_default();
        for (n, list) in runs {
            for (name, d, w, count, _) in list {
                let start = st2.borrow().anim_start.get(&(n, name.clone())).copied();
                let elapsed = start.map_or(0.0, |t| i.now - t);
                // (Over, and not holding its last frame: no longer one of the page's animations.)
                let end = (w as f64 + d as f64 * count as f64) * 1000.0;
                if count.is_finite() && elapsed >= end && !fills.get(&(n, name.clone())).copied().unwrap_or(false) {
                    continue;
                }
                let el = wrap(i, &st2, n);
                out.push(i.array(vec![el, str_val(&name), Value::Num(d as f64 * 1000.0), Value::Num(w as f64 * 1000.0), Value::Num(count as f64), Value::Num(elapsed)]));
            }
        }
        Ok(i.array(out))
    });
    i.realms[0].0.borrow_mut().set_own("__cssAnimations", f);

    // EventTarget methods on nodes (and on window, below).
    // Called without a `this` (`const on = document.addEventListener; on(...)`),
    // or on the window, these act on the window, as WebIDL says.
    fn target_method(i: &Interp, st: &S, o: &Obj, name: &str, f: impl Fn(&mut Interp, &S, NodeId, Vec<Value>) -> Res<Value> + 'static) {
        let st = st.clone();
        def(i, o, name, move |i, t, a| {
            let id = match &t {
                Value::Undefined | Value::Null => WINDOW,
                Value::Obj(o) if Rc::ptr_eq(o, &i.realms[0].0) => WINDOW,
                Value::Obj(o) if matches!(hidden(o, "\0windowNode"), Some(Value::Num(_))) => match hidden(o, "\0windowNode") {
                    Some(Value::Num(n)) => n as NodeId,
                    _ => WINDOW,
                },
                _ => this_node(i, &t)?,
            };
            f(i, &st, id, a)
        });
    }
    target_method(i, st, &node, "addEventListener", |i, st, id, a| add_listener(i, st, id, &a));
    target_method(i, st, &node, "removeEventListener", |i, st, id, a| remove_listener(i, st, id, &a));
    target_method(i, st, &node, "dispatchEvent", |i, st, id, a| {
        let ev = arg(&a, 0);
        if !matches!(ev, Value::Obj(_)) {
            return i.throw("TypeError", "Failed to execute 'dispatchEvent' on 'EventTarget': parameter 1 is not of type 'Event'.");
        }
        if matches!(i.get(&ev, "\0dispatching"), Ok(Value::Bool(true))) || matches!(i.get(&ev, "__uninit"), Ok(Value::Bool(true))) {
            return i.throw("InvalidStateError", "Failed to execute 'dispatchEvent' on 'EventTarget': The event is already being dispatched, or wasn't initialized.");
        }
        let _ = i.set(&ev, "isTrusted", Value::Bool(false));
        // A synthetic click (a MouseEvent) activates what it lands on, as a real one does.
        let click = matches!(i.get(&ev, "type"), Ok(Value::Str(t)) if &*t == "click") && is_a(i, &ev, "MouseEvent");
        Ok(Value::Bool(if click { dispatch_click(i, st, id, &ev) } else { dispatch(i, st, id, &ev) }))
    });
    let g = Value::Obj(i.realms[0].0.clone());
    let st2 = st.clone();
    let wadd = i.native(move |i, _t, a| add_listener(i, &st2, WINDOW, &a));
    let st2 = st.clone();
    let wrem = i.native(move |i, _t, a| remove_listener(i, &st2, WINDOW, &a));
    let st2 = st.clone();
    let wdispatch = i.native(move |i, _t, a| {
        let ev = arg(&a, 0);
        Ok(Value::Bool(dispatch(i, &st2, WINDOW, &ev)))
    });
    i.set(&g, "addEventListener", wadd).ok();
    i.set(&g, "removeEventListener", wrem).ok();
    i.set(&g, "dispatchEvent", wdispatch).ok();

    // ---------------------------------------------------------- Node
    getter(i, st, &node, "nodeType", |_i, st, id| {
        let s = st.borrow();
        Ok(Value::Num(match &s.dom.nodes[id as usize].data {
            Data::Document => 9.0,
            Data::Text(_) => 3.0,
            Data::Comment(_) => 8.0,
            Data::Doctype { .. } => 10.0,
            Data::Pi { .. } => 7.0,
            Data::CData(_) => 4.0,
            Data::Element { name, .. } if &**name == FRAGMENT => 11.0,
            Data::Element { .. } => 1.0,
        }))
    });
    getter(i, st, &node, "nodeName", |_i, st, id| {
        let s = st.borrow();
        Ok(str_val(&match &s.dom.nodes[id as usize].data {
            Data::Document => "#document".to_string(),
            Data::Text(_) => "#text".to_string(),
            Data::Comment(_) => "#comment".to_string(),
            Data::Doctype { name, .. } => name.to_string(),
            Data::Pi { target, .. } => target.to_string(),
            Data::CData(_) => "#cdata-section".to_string(),
            Data::Element { name, .. } if name.starts_with('#') => name.to_string(),
            Data::Element { .. } => tag_name(&s, id),
        }))
    });
    let parent_of = |st: &S, id: NodeId| -> Option<NodeId> {
        let s = st.borrow();
        let p = s.dom.nodes[id as usize].parent;
        (p != id).then_some(p)
    };
    getter(i, st, &node, "parentNode", move |i, st, id| Ok(wrap_opt(i, st, parent_of(st, id))));
    getter(i, st, &node, "parentElement", move |i, st, id| {
        let p = parent_of(st, id).filter(|&p| is_element(&st.borrow().dom, p));
        Ok(wrap_opt(i, st, p))
    });
    getter(i, st, &node, "childNodes", |i, st, id| Ok(wrap_live(i, st, id, Lively::ChildNodes)));
    getter(i, st, &node, "children", |i, st, id| Ok(wrap_live(i, st, id, Lively::Children)));
    getter(i, st, &node, "childElementCount", |_i, st, id| {
        let s = st.borrow();
        Ok(Value::Num(s.dom.children(id).iter().filter(|&&c| is_element(&s.dom, c)).count() as f64))
    });
    for (name, last, elements) in [("firstChild", false, false), ("lastChild", true, false), ("firstElementChild", false, true), ("lastElementChild", true, true)] {
        getter(i, st, &node, name, move |i, st, id| {
            let found = {
                let s = st.borrow();
                let kids = s.dom.children(id);
                let ok = |c: &&NodeId| !elements || is_element(&s.dom, **c);
                if last { kids.iter().rev().find(ok).copied() } else { kids.iter().find(ok).copied() }
            };
            Ok(wrap_opt(i, st, found))
        });
    }
    for (name, forward, elements) in [("nextSibling", true, false), ("previousSibling", false, false), ("nextElementSibling", true, true), ("previousElementSibling", false, true)] {
        getter(i, st, &node, name, move |i, st, id| {
            let found = {
                let s = st.borrow();
                let p = s.dom.nodes[id as usize].parent;
                if p == id {
                    None
                } else {
                    let kids = s.dom.children(p);
                    let at = kids.iter().position(|&k| k == id).unwrap_or(0);
                    let ok = |c: &NodeId| !elements || is_element(&s.dom, *c);
                    if forward { kids[at + 1..].iter().find(|c| ok(c)).copied() } else { kids[..at].iter().rev().find(|c| ok(c)).copied() }
                }
            };
            Ok(wrap_opt(i, st, found))
        });
    }
    accessor(
        i,
        st,
        &node,
        "textContent",
        |_i, st, id| {
            let s = st.borrow();
            Ok(match &s.dom.nodes[id as usize].data {
                Data::Document | Data::Doctype { .. } => Value::Null,
                Data::Comment(t) | Data::Pi { data: t, .. } | Data::CData(t) => str_val(t),
                _ => str_val(&s.dom.text(id)),
            })
        },
        |i, st, id, v| {
            let t = if matches!(v, Value::Null | Value::Undefined) { "".into() } else { i.to_str(&v)? };
            if matches!(st.borrow().dom.nodes[id as usize].data, Data::Document | Data::Doctype { .. }) {
                return Ok(());
            }
            set_text(&mut st.borrow_mut().dom, id, &t);
            changed(st);
            Ok(())
        },
    );
    for (name, proto) in [("nodeValue", &node), ("data", &character_data)] {
        accessor(
            i,
            st,
            proto,
            name,
            |_i, st, id| {
                let s = st.borrow();
                Ok(match &s.dom.nodes[id as usize].data {
                    Data::Text(t) | Data::Comment(t) | Data::Pi { data: t, .. } | Data::CData(t) => str_val(t),
                    _ => Value::Null,
                })
            },
            |i, st, id, v| {
                // Both are [LegacyNullToEmptyString].
                let t = if matches!(v, Value::Null) { "".into() } else { i.to_str(&v)? };
                set_text(&mut st.borrow_mut().dom, id, &t);
                changed(st);
                Ok(())
            },
        );
    }
    getter(i, st, &text, "wholeText", |_i, st, id| {
        // This text node's run of adjacent text nodes, joined.
        let s = st.borrow();
        let p = s.dom.parent(id);
        let run: Vec<NodeId> = if p == id { vec![id] } else { s.dom.children(p).to_vec() };
        let at = run.iter().position(|&k| k == id).unwrap_or(0);
        let is_text = |k: &NodeId| matches!(s.dom.nodes[*k as usize].data, Data::Text(_));
        let start = run[..at].iter().rposition(|k| !is_text(k)).map(|x| x + 1).unwrap_or(0);
        let end = run[at..].iter().position(|k| !is_text(k)).map(|x| x + at).unwrap_or(run.len());
        let mut out = String::new();
        for k in &run[start..end] {
            if let Data::Text(t) = &s.dom.nodes[*k as usize].data {
                out.push_str(t);
            }
        }
        Ok(str_val(&out))
    });
    getter(i, st, &character_data, "length", |_i, st, id| {
        let s = st.borrow();
        Ok(match &s.dom.nodes[id as usize].data {
            Data::Text(t) | Data::Comment(t) | Data::Pi { data: t, .. } | Data::CData(t) => Value::Num(t.encode_utf16().count() as f64),
            _ => Value::Undefined,
        })
    });
    getter(i, st, &pi, "target", |_i, st, id| {
        Ok(match &st.borrow().dom.nodes[id as usize].data {
            Data::Pi { target, .. } => str_val(target),
            _ => Value::Undefined,
        })
    });
    for (k, which) in [("name", 0), ("publicId", 1), ("systemId", 2)] {
        getter(i, st, &doctype, k, move |_i, st, id| {
            Ok(match &st.borrow().dom.nodes[id as usize].data {
                Data::Doctype { name, public_id, system_id } => str_val([&**name, public_id.as_str(), system_id.as_str()][which]),
                _ => Value::Undefined,
            })
        });
    }
    getter(i, st, &node, "ownerDocument", |i, st, id| {
        if matches!(st.borrow().dom.nodes[id as usize].data, Data::Document) {
            return Ok(Value::Null);
        }
        let d = owner_doc(&st.borrow(), id);
        Ok(wrap(i, st, d))
    });
    getter(i, st, &node, "isConnected", |_i, st, id| Ok(Value::Bool(connected(&st.borrow().dom, id))));
    method(i, st, &node, "getRootNode", |i, st, id, a| {
        let composed = match arg(&a, 0) {
            o @ Value::Obj(_) => Interp::truthy(&i.get(&o, "composed")?),
            _ => false,
        };
        let r = {
            let s = st.borrow();
            let mut r = tree_root(&s.dom, id);
            while composed {
                match s.dom.shadow.hosts.get(&r) {
                    Some(&h) => r = tree_root(&s.dom, h),
                    None => break,
                }
            }
            r
        };
        Ok(wrap(i, st, r))
    });
    method(i, st, &node, "hasChildNodes", |_i, st, id, _a| Ok(Value::Bool(!st.borrow().dom.children(id).is_empty())));
    method(i, st, &node, "contains", |_i, st, id, a| {
        Ok(Value::Bool(match node_of(&arg(&a, 0)) {
            Some(other) => is_inclusive_ancestor(&st.borrow().dom, id, other),
            None => false,
        }))
    });
    method(i, st, &node, "isSameNode", |_i, _st, id, a| Ok(Value::Bool(node_of(&arg(&a, 0)) == Some(id))));
    method(i, st, &node, "compareDocumentPosition", |_i, st, id, a| {
        let Some(other) = node_of(&arg(&a, 0)) else { return Ok(Value::Num(0.0)) };
        let s = st.borrow();
        if other == id {
            return Ok(Value::Num(0.0));
        }
        if is_inclusive_ancestor(&s.dom, id, other) {
            return Ok(Value::Num(16.0 + 4.0)); // contained by, following
        }
        if is_inclusive_ancestor(&s.dom, other, id) {
            return Ok(Value::Num(8.0 + 2.0)); // contains, preceding
        }
        // Each node's ancestors, from its root down.
        let chain = |mut n: NodeId| {
            let mut c = vec![n];
            loop {
                let p = s.dom.nodes[n as usize].parent;
                if p == n {
                    break;
                }
                c.push(p);
                n = p;
            }
            c.reverse();
            c
        };
        let (ca, cb) = (chain(id), chain(other));
        // In different trees: disconnected, in an order that is arbitrary but consistent.
        if ca[0] != cb[0] {
            return Ok(Value::Num(1.0 + 32.0 + if ca[0] < cb[0] { 4.0 } else { 2.0 }));
        }
        let k = ca.iter().zip(&cb).take_while(|(x, y)| x == y).count();
        let parent = ca[k - 1];
        let kids = s.dom.children(parent);
        let (pa, pb) = (kids.iter().position(|&n| n == ca[k]), kids.iter().position(|&n| n == cb[k]));
        Ok(Value::Num(if pb > pa { 4.0 } else { 2.0 }))
    });
    fn insert_js(i: &mut Interp, st: &S, parent: NodeId, child: &Value, before: Option<NodeId>, replacing: bool) -> Res<Value> {
        let Some(c) = node_of(child) else { return i.throw("TypeError", "the argument is not a Node") };
        if let Err((name, msg)) = check_insert(&st.borrow().dom, parent, c, before, replacing) {
            return i.throw(name, msg);
        }
        let is_frag = st.borrow().dom.tag(c) == Some(FRAGMENT);
        let moved: Vec<NodeId> = if is_frag { st.borrow().dom.children(c).to_vec() } else { vec![c] };
        let r = insert(&mut st.borrow_mut().dom, parent, c, before);
        if let Err(e) = r {
            return i.throw("HierarchyRequestError", e);
        }
        changed(st);
        // Into another document's tree: the nodes are that document's now.
        let other_docs = !st.borrow().owners.is_empty() || owner_doc(&st.borrow(), parent) != ROOT;
        if other_docs {
            for &n in &moved {
                adopt(st, parent, n);
            }
        }
        for n in moved {
            inserted(i, st, n);
        }
        Ok(child.clone())
    }
    method(i, st, &node, "appendChild", |i, st, id, a| insert_js(i, st, id, &arg(&a, 0), None, false));
    method(i, st, &node, "insertBefore", |i, st, id, a| {
        if a.len() < 2 {
            return i.throw("TypeError", "insertBefore needs 2 arguments");
        }
        let before = node_of(&arg(&a, 1));
        if before.is_none() && !matches!(arg(&a, 1), Value::Null | Value::Undefined) {
            return i.throw("TypeError", "the second argument is not a Node");
        }
        // Inserting a node before itself inserts it before its next sibling.
        let before = match (before, node_of(&arg(&a, 0))) {
            (Some(b), Some(n)) if b == n => {
                let d = &st.borrow().dom;
                let kids = d.children(id);
                kids.iter().position(|&k| k == b).and_then(|p| kids.get(p + 1).copied())
            }
            (b, _) => b,
        };
        insert_js(i, st, id, &arg(&a, 0), before, false)
    });
    method(i, st, &node, "removeChild", |i, st, id, a| {
        let child = arg(&a, 0);
        let Some(c) = node_of(&child) else { return i.throw("TypeError", "the argument is not a Node") };
        if st.borrow().dom.nodes[c as usize].parent != id || c == id {
            return i.throw("NotFoundError", "the node to remove isn't a child of this node");
        }
        detach(&mut st.borrow_mut().dom, c);
        changed(st);
        Ok(child)
    });
    method(i, st, &node, "replaceChild", |i, st, id, a| {
        let (new, old) = (arg(&a, 0), arg(&a, 1));
        let Some(o) = node_of(&old) else { return i.throw("TypeError", "the argument is not a Node") };
        let Some(n) = node_of(&new) else { return i.throw("TypeError", "the argument is not a Node") };
        if let Err((name, msg)) = check_insert(&st.borrow().dom, id, n, Some(o), true) {
            return i.throw(name, msg);
        }
        if n == o {
            return Ok(old);
        }
        insert_js(i, st, id, &new, Some(o), true)?;
        detach(&mut st.borrow_mut().dom, o);
        changed(st);
        Ok(old)
    });
    method(i, st, &node, "cloneNode", |i, st, id, a| {
        let deep = Interp::truthy(&arg(&a, 0));
        let c = clone_node(&mut st.borrow_mut().dom, id, deep);
        let is_doc = matches!(st.borrow().dom.nodes[id as usize].data, Data::Document);
        if is_doc {
            let ty = st.borrow().documents.get(&id).cloned().unwrap_or_else(|| "text/html".into());
            st.borrow_mut().documents.insert(c, ty);
        } else {
            let doc = owner_doc(&st.borrow(), id);
            adopt(st, doc, c);
        }
        Ok(wrap(i, st, c))
    });
    // Joins adjacent text nodes and drops empty ones, all the way down.
    method(i, st, &node, "normalize", |_i, st, id, _a| {
        fn norm(dom: &mut Dom, id: NodeId) {
            let kids = dom.children(id).to_vec();
            let mut prev_text: Option<NodeId> = None;
            for k in kids {
                let text = match &dom.nodes[k as usize].data {
                    Data::Text(t) => Some(t.clone()),
                    _ => None,
                };
                match (text, prev_text) {
                    (Some(t), _) if t.is_empty() => detach(dom, k),
                    (Some(t), Some(p)) => {
                        if let Data::Text(pt) = &mut dom.nodes[p as usize].data {
                            pt.push_str(&t);
                        }
                        detach(dom, k);
                    }
                    (Some(_), None) => prev_text = Some(k),
                    (None, _) => {
                        prev_text = None;
                        norm(dom, k);
                    }
                }
            }
        }
        norm(&mut st.borrow_mut().dom, id);
        changed(st);
        Ok(Value::Undefined)
    });
    // ChildNode / ParentNode conveniences (strings become text nodes).
    fn to_nodes(i: &mut Interp, st: &S, a: &[Value]) -> Res<Vec<NodeId>> {
        let mut out = Vec::new();
        for v in a {
            match node_of(v) {
                Some(n) => out.push(n),
                None => {
                    let t = i.to_str(v)?;
                    out.push(new_node(&mut st.borrow_mut().dom, Data::Text(t.to_string())));
                }
            }
        }
        Ok(out)
    }
    fn place(i: &mut Interp, st: &S, parent: NodeId, nodes: Vec<NodeId>, before: Option<NodeId>) -> Res<Value> {
        let mut moved = Vec::new();
        for n in nodes {
            if st.borrow().dom.tag(n) == Some(FRAGMENT) {
                moved.extend(st.borrow().dom.children(n).to_vec());
            } else {
                moved.push(n);
            }
            if let Err(e) = insert(&mut st.borrow_mut().dom, parent, n, before) {
                return i.throw("HierarchyRequestError", e);
            }
        }
        changed(st);
        for n in moved {
            inserted(i, st, n);
        }
        Ok(Value::Undefined)
    }
    method(i, st, &node, "append", |i, st, id, a| {
        let ns = to_nodes(i, st, &a)?;
        place(i, st, id, ns, None)
    });
    method(i, st, &node, "prepend", |i, st, id, a| {
        let ns = to_nodes(i, st, &a)?;
        let first = st.borrow().dom.children(id).first().copied();
        place(i, st, id, ns, first)
    });
    method(i, st, &node, "replaceChildren", |i, st, id, a| {
        let ns = to_nodes(i, st, &a)?;
        let old = st.borrow().dom.children(id).to_vec();
        for c in old {
            detach(&mut st.borrow_mut().dom, c);
        }
        place(i, st, id, ns, None)
    });
    method(i, st, &node, "remove", |_i, st, id, _a| {
        detach(&mut st.borrow_mut().dom, id);
        changed(st);
        Ok(Value::Undefined)
    });
    method(i, st, &node, "before", |i, st, id, a| {
        let ns = to_nodes(i, st, &a)?;
        let p = st.borrow().dom.nodes[id as usize].parent;
        if p == id {
            return Ok(Value::Undefined);
        }
        place(i, st, p, ns, Some(id))
    });
    method(i, st, &node, "after", |i, st, id, a| {
        let ns = to_nodes(i, st, &a)?;
        let (p, next) = {
            let s = st.borrow();
            let p = s.dom.nodes[id as usize].parent;
            let kids = s.dom.children(p);
            let at = kids.iter().position(|&k| k == id).unwrap_or(0);
            (p, kids.get(at + 1).copied())
        };
        if p == id {
            return Ok(Value::Undefined);
        }
        place(i, st, p, ns, next)
    });
    method(i, st, &node, "replaceWith", |i, st, id, a| {
        let ns = to_nodes(i, st, &a)?;
        let p = st.borrow().dom.nodes[id as usize].parent;
        if p == id {
            return Ok(Value::Undefined);
        }
        place(i, st, p, ns, Some(id))?;
        detach(&mut st.borrow_mut().dom, id);
        changed(st);
        Ok(Value::Undefined)
    });
    // Queries (on documents, fragments and elements).
    fn query(i: &mut Interp, st: &S, scope: NodeId, sel: &Value, all: bool) -> Res<Value> {
        let text = i.to_str(sel)?;
        let Some(sels) = parsed_selectors(st, &text) else {
            return i.throw("DOM:SyntaxError", &format!("'{text}' is not a valid selector"));
        };
        if sels.is_empty() {
            // A valid selector Canard can't match yet matches nothing.
            return Ok(if all { i.array(Vec::new()) } else { Value::Null });
        }
        flush(i, st);
        let found: Vec<NodeId> = {
            let s = st.borrow();
            // On a document (or fragment) `:scope` is the root element.
            let scope_el = Some(scope).filter(|&n| is_element(&s.dom, n));
            style::with_scope(scope_el, || {
                let mut d = Descendants::new(&s.dom, scope);
                if all {
                    d.filter(|&n| matches_any(&s.dom, n, &sels)).collect()
                } else {
                    d.find(|&n| matches_any(&s.dom, n, &sels)).into_iter().collect()
                }
            })
        };
        Ok(if all { wrap_list(i, st, found) } else { wrap_opt(i, st, found.first().copied()) })
    }
    method(i, st, &node, "querySelector", |i, st, id, a| {
        if a.is_empty() {
            return i.throw("TypeError", "querySelector: 1 argument required, but only 0 present.");
        }
        query(i, st, id, &arg(&a, 0), false)
    });
    method(i, st, &node, "querySelectorAll", |i, st, id, a| {
        if a.is_empty() {
            return i.throw("TypeError", "querySelectorAll: 1 argument required, but only 0 present.");
        }
        query(i, st, id, &arg(&a, 0), true)
    });
    method(i, st, &node, "getElementsByTagName", |i, st, id, a| {
        let t = i.to_str(&arg(&a, 0))?.to_string();
        let lower = t.to_ascii_lowercase();
        Ok(wrap_live(i, st, id, Lively::Tag(t, lower)))
    });
    method(i, st, &node, "getElementsByTagNameNS", |i, st, id, a| {
        let ns = match arg(&a, 0) {
            Value::Null | Value::Undefined => None,
            v => Some(i.to_str(&v)?.to_string()).filter(|n| !n.is_empty()),
        };
        let local = i.to_str(&arg(&a, 1))?.to_string();
        Ok(wrap_live(i, st, id, Lively::TagNs(ns, local)))
    });
    method(i, st, &node, "getElementsByClassName", |i, st, id, a| {
        let want: Vec<String> = i.to_str(&arg(&a, 0))?.split_whitespace().map(str::to_string).collect();
        Ok(wrap_live(i, st, id, Lively::Class(want)))
    });
    method(i, st, &node, "getElementsByName", |i, st, id, a| {
        let want = i.to_str(&arg(&a, 0))?.to_string();
        Ok(wrap_live(i, st, id, Lively::Name(want)))
    });
    method(i, st, &node, "getElementById", |i, st, id, a| {
        let want = i.to_str(&arg(&a, 0))?;
        let found = {
            let s = st.borrow();
            descendants(&s.dom, id).into_iter().find(|&n| s.dom.attr(n, "id") == Some(&*want))
        };
        Ok(wrap_opt(i, st, found))
    });

    // ---------------------------------------------------------- Element
    getter(i, st, &element, "tagName", |_i, st, id| Ok(str_val(&tag_name(&st.borrow(), id))));
    getter(i, st, &element, "localName", |_i, st, id| {
        let s = st.borrow();
        let name = tag_of(&s.dom, id);
        Ok(str_val(match ns_of(&s.dom, id).1 {
            Some(_) => name.split_once(':').map_or(name.as_str(), |(_, l)| l),
            None => &name,
        }))
    });
    getter(i, st, &element, "namespaceURI", |_i, st, id| Ok(ns_of(&st.borrow().dom, id).0.map(str_val).unwrap_or(Value::Null)));
    getter(i, st, &element, "prefix", |_i, st, id| Ok(ns_of(&st.borrow().dom, id).1.map(str_val).unwrap_or(Value::Null)));
    method(i, st, &element, "getAttribute", |i, st, id, a| {
        let k = i.to_str(&arg(&a, 0))?;
        let k = attr_key(&st.borrow(), id, k);
        if k == "style" {
            flush(i, st);
        }
        Ok(st.borrow().dom.attr(id, &k).map(str_val).unwrap_or(Value::Null))
    });
    method(i, st, &element, "setAttribute", |i, st, id, a| {
        let k = i.to_str(&arg(&a, 0))?;
        if k.is_empty() || !no_ws_or(&k, &['/', '=', '>']) {
            return i.throw("InvalidCharacterError", "not a valid attribute name");
        }
        let k = attr_key(&st.borrow(), id, k);
        let v = i.to_str(&arg(&a, 1))?;
        {
            let mut s = st.borrow_mut();
            set_attr(&mut s.dom, id, &k, &v);
            if k == "style" {
                s.styles.remove(&id);
            }
            if k.starts_with("data-") {
                s.datasets.remove(&id);
            }
        }
        changed(st);
        Ok(Value::Undefined)
    });
    method(i, st, &element, "removeAttribute", |i, st, id, a| {
        let k = i.to_str(&arg(&a, 0))?;
        let k = attr_key(&st.borrow(), id, k);
        {
            let mut s = st.borrow_mut();
            remove_attr(&mut s.dom, id, &k);
            if k == "style" {
                s.styles.remove(&id);
            }
        }
        changed(st);
        Ok(Value::Undefined)
    });
    method(i, st, &element, "hasAttribute", |i, st, id, a| {
        let k = i.to_str(&arg(&a, 0))?;
        let k = attr_key(&st.borrow(), id, k);
        Ok(Value::Bool(st.borrow().dom.attr(id, &k).is_some()))
    });
    method(i, st, &element, "toggleAttribute", |i, st, id, a| {
        let k = i.to_str(&arg(&a, 0))?;
        if k.is_empty() || !no_ws_or(&k, &['/', '=', '>']) {
            return i.throw("InvalidCharacterError", "not a valid attribute name");
        }
        let k = attr_key(&st.borrow(), id, k);
        let has = st.borrow().dom.attr(id, &k).is_some();
        let want = match arg(&a, 1) {
            Value::Undefined => !has,
            f => Interp::truthy(&f),
        };
        {
            let mut s = st.borrow_mut();
            if want {
                set_attr(&mut s.dom, id, &k, "");
            } else {
                remove_attr(&mut s.dom, id, &k);
            }
        }
        changed(st);
        Ok(Value::Bool(want))
    });
    method(i, st, &element, "getAttributeNames", |i, st, id, _a| {
        let names: Vec<Value> = match &st.borrow().dom.nodes[id as usize].data {
            Data::Element { attrs, .. } => attrs.iter().map(|(k, _)| str_val(k)).collect(),
            _ => Vec::new(),
        };
        Ok(i.array(names))
    });
    getter(i, st, &element, "attributes", |i, st, id| {
        type Parts = (String, String, Option<String>, Option<String>, String);
        let pairs: Vec<Parts> = {
            let s = st.borrow();
            match &s.dom.nodes[id as usize].data {
                Data::Element { attrs, .. } => attrs
                    .iter()
                    .map(|(k, v)| {
                        let (ns, p, l) = attr_name_parts(&s.dom, id, k);
                        (k.to_string(), v.clone(), ns.map(str::to_string), p.map(str::to_string), l.to_string())
                    })
                    .collect(),
                _ => Vec::new(),
            }
        };
        let mut list = Vec::new();
        for (k, v, ns, p, l) in pairs {
            let o = i.obj(Kind::Plain);
            i.set(&o, "name", str_val(&k))?;
            i.set(&o, "value", str_val(&v))?;
            i.set(&o, "namespaceURI", ns.as_deref().map(str_val).unwrap_or(Value::Null))?;
            i.set(&o, "prefix", p.as_deref().map(str_val).unwrap_or(Value::Null))?;
            i.set(&o, "localName", str_val(&l))?;
            list.push(o);
        }
        Ok(i.array(list))
    });
    // The namespace-aware attribute methods.
    fn ns_arg(i: &mut Interp, v: &Value) -> Result<Option<String>, Value> {
        Ok(match v {
            Value::Null | Value::Undefined => None,
            v => Some(i.to_str(v)?.to_string()).filter(|s| !s.is_empty()),
        })
    }
    method(i, st, &element, "setAttributeNS", |i, st, id, a| {
        let ns = ns_arg(i, &arg(&a, 0))?;
        let qname = i.to_str(&arg(&a, 1))?.to_string();
        let v = i.to_str(&arg(&a, 2))?;
        let (prefix, local) = match validate_and_extract(ns.as_deref(), &qname) {
            Ok(x) => x,
            Err((name, msg)) => return i.throw(name, msg),
        };
        {
            let mut s = st.borrow_mut();
            match attr_by_ns(&s.dom, id, ns.as_deref(), &local) {
                Some(k) => set_attr(&mut s.dom, id, &k, &v),
                None => {
                    set_attr(&mut s.dom, id, &qname, &v);
                    let list = s.dom.attr_ns.entry(id).or_default();
                    list.retain(|(a, _, _)| **a != *qname);
                    if let Some(ns) = &ns {
                        list.push((Box::from(qname.as_str()), Box::from(ns.as_str()), prefix.map(Into::into)));
                    }
                }
            }
            if qname == "style" {
                s.styles.remove(&id);
            }
            if qname.starts_with("data-") {
                s.datasets.remove(&id);
            }
        }
        changed(st);
        Ok(Value::Undefined)
    });
    method(i, st, &element, "getAttributeNS", |i, st, id, a| {
        let ns = ns_arg(i, &arg(&a, 0))?;
        let local = i.to_str(&arg(&a, 1))?;
        let s = st.borrow();
        Ok(attr_by_ns(&s.dom, id, ns.as_deref(), &local).and_then(|k| s.dom.attr(id, &k)).map(str_val).unwrap_or(Value::Null))
    });
    method(i, st, &element, "hasAttributeNS", |i, st, id, a| {
        let ns = ns_arg(i, &arg(&a, 0))?;
        let local = i.to_str(&arg(&a, 1))?;
        Ok(Value::Bool(attr_by_ns(&st.borrow().dom, id, ns.as_deref(), &local).is_some()))
    });
    method(i, st, &element, "removeAttributeNS", |i, st, id, a| {
        let ns = ns_arg(i, &arg(&a, 0))?;
        let local = i.to_str(&arg(&a, 1))?;
        let k = attr_by_ns(&st.borrow().dom, id, ns.as_deref(), &local);
        if let Some(k) = k {
            {
                let mut s = st.borrow_mut();
                remove_attr(&mut s.dom, id, &k);
                if k == "style" {
                    s.styles.remove(&id);
                }
            }
            changed(st);
        }
        Ok(Value::Undefined)
    });
    // Reflected string attributes: Element's own, then HTML's (not on SVG or MathML elements).
    for (proto, prop, attr) in [("id", "id"), ("className", "class"), ("role", "role"), ("slot", "slot")].map(|(p, a)| (&element, p, a)).into_iter().chain([
        ("title", "title"), ("lang", "lang"), ("dir", "dir"), ("name", "name"), ("type", "type"),
        ("placeholder", "placeholder"), ("alt", "alt"), ("rel", "rel"), ("target", "target"), ("method", "method"), ("htmlFor", "for"),
        ("download", "download"), ("accept", "accept"), ("autocomplete", "autocomplete"), ("pattern", "pattern"),
        ("min", "min"), ("max", "max"), ("step", "step"), ("charset", "charset"), ("content", "content"), ("media", "media"), ("sizes", "sizes"), ("srcset", "srcset"),
    ].map(|(p, a)| (&html_element, p, a))) {
        accessor(
            i,
            st,
            proto,
            prop,
            move |_i, st, id| Ok(str_val(st.borrow().dom.attr(id, attr).unwrap_or(""))),
            move |i, st, id, v| {
                let v = i.to_str(&v)?;
                set_attr(&mut st.borrow_mut().dom, id, attr, &v);
                changed(st);
                Ok(())
            },
        );
    }
    // Boolean attributes.
    for (prop, attr) in [
        ("hidden", "hidden"), ("disabled", "disabled"), ("required", "required"),
        ("readOnly", "readonly"), ("multiple", "multiple"), ("autofocus", "autofocus"), ("open", "open"), ("defer", "defer"), ("async", "async"),
        ("noValidate", "novalidate"), ("defaultChecked", "checked"), ("inert", "inert"), ("draggable", "draggable"),
    ] {
        accessor(
            i,
            st,
            &html_element,
            prop,
            move |_i, st, id| Ok(Value::Bool(st.borrow().dom.attr(id, attr).is_some())),
            move |_i, st, id, v| {
                {
                    let mut s = st.borrow_mut();
                    if Interp::truthy(&v) {
                        set_attr(&mut s.dom, id, attr, "");
                    } else {
                        remove_attr(&mut s.dom, id, attr);
                    }
                }
                changed(st);
                Ok(())
            },
        );
    }
    // URL attributes come back absolute.
    for (prop, attr) in [("href", "href"), ("src", "src"), ("action", "action"), ("poster", "poster"), ("cite", "cite")] {
        accessor(
            i,
            st,
            &element,
            prop,
            move |_i, st, id| {
                let s = st.borrow();
                Ok(str_val(&match s.dom.attr(id, attr) {
                    // A URL that doesn't parse comes back as written.
                    Some(v) => volant_core::url::resolve(&s.base(), v).unwrap_or_else(|| v.to_string()),
                    None if attr == "action" => s.url.clone(),
                    None => String::new(),
                }))
            },
            move |i, st, id, v| {
                let v = i.to_str(&v)?;
                set_attr(&mut st.borrow_mut().dom, id, attr, &v);
                changed(st);
                Ok(())
            },
        );
    }
    for (prop, attr, default) in [("tabIndex", "tabindex", -1.0), ("width", "width", 0.0), ("height", "height", 0.0), ("colSpan", "colspan", 1.0), ("rowSpan", "rowspan", 1.0), ("maxLength", "maxlength", -1.0)] {
        accessor(
            i,
            st,
            &element,
            prop,
            move |_i, st, id| {
                let s = st.borrow();
                // A canvas is 300 x 150 unless told otherwise.
                let default = match (s.dom.tag(id), attr) {
                    (Some("canvas"), "width") => 300.0,
                    (Some("canvas"), "height") => 150.0,
                    _ => default,
                };
                // HTML's rules for parsing integers; out of range is the default.
                let signed = attr == "tabindex";
                let n = s.dom.attr(id, attr).and_then(html_integer).filter(|&n| if signed { (-2147483648..=2147483647).contains(&n) } else { (0..=2147483647).contains(&n) });
                Ok(Value::Num(n.map_or(default, |n| n as f64)))
            },
            move |i, st, id, v| {
                let n = i.to_number(&v)?;
                // WebIDL's long or unsigned long; an unsigned value past 2^31 - 1 sets the default.
                let wrapped = if n.is_finite() { n.trunc().rem_euclid(4294967296.0) } else { 0.0 };
                let n = if attr == "tabindex" {
                    if wrapped >= 2147483648.0 { wrapped - 4294967296.0 } else { wrapped }
                } else if wrapped > 2147483647.0 {
                    match (st.borrow().dom.tag(id), attr) {
                        (Some("canvas"), "width") => 300.0,
                        (Some("canvas"), "height") => 150.0,
                        _ => default.max(0.0),
                    }
                } else {
                    wrapped
                };
                set_attr(&mut st.borrow_mut().dom, id, attr, &volant_js::interp::num_to_string(n));
                changed(st);
                // Resizing a canvas clears it.
                if matches!(attr, "width" | "height") && st.borrow().dom.tag(id) == Some("canvas") {
                    let w = wrap(i, st, id);
                    if let Ok(ctx @ Value::Obj(_)) = i.get(&w, "__ctx") {
                        let reset = i.get(&ctx, "_reset")?;
                        i.call(&reset, ctx, vec![])?;
                    }
                }
                Ok(())
            },
        );
    }
    accessor(
        i,
        st,
        &element,
        "innerHTML",
        |_i, st, id| Ok(str_val(&inner_html(&st.borrow().dom, id))),
        |i, st, id, v| {
            let h = if matches!(v, Value::Null) { "".into() } else { i.to_str(&v)? };
            // In a script, a style sheet, a textarea or a title the markup is text
            // (the fragment parser starts in that element's text state).
            let text_only = {
                let s = st.borrow();
                let html_ns = s.dom.ns.get(&id).is_none_or(|n| n.0.as_deref().is_none_or(|u| u == "http://www.w3.org/1999/xhtml"));
                match s.dom.tag(id) {
                    Some("script" | "style" | "xmp" | "iframe" | "noembed" | "noframes" | "plaintext") if html_ns => Some(h.to_string()),
                    Some("textarea" | "title") if html_ns => {
                        let mut out = String::new();
                        html::decode_into(&h, &mut out);
                        Some(out)
                    }
                    _ => None,
                }
            };
            if let Some(t) = text_only {
                let mut s = st.borrow_mut();
                for c in s.dom.children(id).to_vec() {
                    detach(&mut s.dom, c);
                }
                if !t.is_empty() {
                    let n = new_node(&mut s.dom, Data::Text(t.into()));
                    let _ = insert(&mut s.dom, id, n, None);
                }
                s.generation += 1;
                return Ok(());
            }
            let mut s = st.borrow_mut();
            let parsed = parse_in(&s.dom, id, &h);
            // A template's markup is its contents.
            let target = if is_template(&s.dom, id) { contents_of(&mut s.dom, id) } else { id };
            for c in s.dom.children(target).to_vec() {
                detach(&mut s.dom, c);
            }
            let frag = import(&mut s.dom, &parsed);
            mark_started(&mut s, frag);
            let _ = insert(&mut s.dom, target, frag, None);
            s.generation += 1;
            Ok(())
        },
    );
    accessor(
        i,
        st,
        &element,
        "outerHTML",
        |_i, st, id| {
            let mut out = String::new();
            serialize(&st.borrow().dom, id, &mut out);
            Ok(str_val(&out))
        },
        |i, st, id, v| {
            let h = i.to_str(&v)?;
            let mut s = st.borrow_mut();
            let p = s.dom.nodes[id as usize].parent;
            if matches!(s.dom.nodes[p as usize].data, Data::Document) && p != id {
                drop(s);
                return i.throw("NoModificationAllowedError", "outerHTML: the element's parent is a document");
            }
            if p != id {
                let parsed = parse_in(&s.dom, p, &h);
                let frag = import(&mut s.dom, &parsed);
                mark_started(&mut s, frag);
                let _ = insert(&mut s.dom, p, frag, Some(id));
                detach(&mut s.dom, id);
                s.generation += 1;
            }
            Ok(())
        },
    );
    accessor(
        i,
        st,
        &element,
        "innerText",
        |i, st, id| {
            flush(i, st);
            Ok(str_val(&with_styles(st, id, |dom, style| inner_text(dom, id, style)).unwrap_or_default()))
        },
        |i, st, id, v| {
            let t = i.to_str(&v)?;
            set_text(&mut st.borrow_mut().dom, id, &t);
            changed(st);
            Ok(())
        },
    );
    method(i, st, &element, "insertAdjacentHTML", |i, st, id, a| {
        let pos = i.to_str(&arg(&a, 0))?.to_ascii_lowercase();
        let h = i.to_str(&arg(&a, 1))?;
        let mut s = st.borrow_mut();
        // Markup beside the element is parsed as its parent's content.
        let ctx = match pos.as_str() {
            "beforebegin" | "afterend" => s.dom.nodes[id as usize].parent,
            _ => id,
        };
        let parsed = parse_in(&s.dom, ctx, &h);
        let frag = import(&mut s.dom, &parsed);
        mark_started(&mut s, frag);
        adjacent(&mut s.dom, id, &pos, frag);
        s.generation += 1;
        Ok(Value::Undefined)
    });
    method(i, st, &element, "insertAdjacentElement", |i, st, id, a| {
        let pos = i.to_str(&arg(&a, 0))?.to_ascii_lowercase();
        let el = arg(&a, 1);
        if let Some(n) = node_of(&el) {
            adjacent(&mut st.borrow_mut().dom, id, &pos, n);
            changed(st);
            inserted(i, st, n);
        }
        Ok(el)
    });
    method(i, st, &element, "insertAdjacentText", |i, st, id, a| {
        let pos = i.to_str(&arg(&a, 0))?.to_ascii_lowercase();
        let t = i.to_str(&arg(&a, 1))?;
        let mut s = st.borrow_mut();
        let n = new_node(&mut s.dom, Data::Text(t.to_string()));
        adjacent(&mut s.dom, id, &pos, n);
        s.generation += 1;
        Ok(Value::Undefined)
    });
    method(i, st, &element, "matches", |i, st, id, a| {
        if a.is_empty() {
            return i.throw("TypeError", "matches: 1 argument required, but only 0 present.");
        }
        let text = i.to_str(&arg(&a, 0))?;
        let Some(sels) = parsed_selectors(st, &text) else {
            return i.throw("DOM:SyntaxError", &format!("'{text}' is not a valid selector"));
        };
        flush(i, st);
        let s = st.borrow();
        Ok(Value::Bool(style::with_scope(Some(id), || matches_any(&s.dom, id, &sels))))
    });
    method(i, st, &element, "closest", |i, st, id, a| {
        if a.is_empty() {
            return i.throw("TypeError", "closest: 1 argument required, but only 0 present.");
        }
        let text = i.to_str(&arg(&a, 0))?;
        let Some(sels) = parsed_selectors(st, &text) else {
            return i.throw("DOM:SyntaxError", &format!("'{text}' is not a valid selector"));
        };
        flush(i, st);
        let found = {
            let s = st.borrow();
            style::with_scope(Some(id), || closest(&s.dom, id, |d, n| matches_any(d, n, &sels)))
        };
        Ok(wrap_opt(i, st, found))
    });
    // classList, and the DOMTokenList behind every token-list attribute (relList, sandbox, …).
    fn token_list(i: &Interp, st: &S, el: &Value, id: NodeId, attr: &str) -> Value {
        let slot = format!("\0tl:{attr}");
        if let Value::Obj(w) = el {
            if let Some(v) = hidden(w, &slot) {
                sync_indices(st, &v, id, attr);
                return v;
            }
        }
        let proto = st.borrow().protos.as_ref().map(|p| p.class_list.clone());
        let o = i.obj(Kind::Plain);
        if let Value::Obj(oo) = &o {
            oo.borrow_mut().set_proto(proto);
            oo.borrow_mut().set_own("\0node", Value::Num(id as f64));
            oo.borrow_mut().set_own("\0attr", str_val(attr));
        }
        if let Value::Obj(w) = el {
            w.borrow_mut().set_own(&slot, o.clone());
        }
        sync_indices(st, &o, id, attr);
        o
    }
    /// `list[0]`, `list[1]`, …: the tokens as numbered properties, kept up to
    /// date as the list is read and changed.
    fn sync_indices(st: &S, list: &Value, id: NodeId, attr: &str) {
        let Value::Obj(o) = list else { return };
        let toks = tokens(st, id, attr);
        let mut o = o.borrow_mut();
        let had = match o.get_own("\0count") {
            Some(Slot::Data(Value::Num(n))) => *n as usize,
            _ => 0,
        };
        for k in toks.len()..had {
            o.delete(&k.to_string());
        }
        for (k, t) in toks.iter().enumerate() {
            o.set_own(&k.to_string(), str_val(t));
        }
        o.set_own("\0count", Value::Num(toks.len() as f64));
    }
    getter(i, st, &element, "classList", |i, st, id| {
        let el = wrap(i, st, id);
        Ok(token_list(i, st, &el, id, "class"))
    });
    {
        let st2 = st.clone();
        let f = i.native(move |i, _t, a| {
            let el = arg(&a, 0);
            let Some(id) = node_of(&el) else { return i.throw("TypeError", "not a node") };
            let attr = i.to_str(&arg(&a, 1))?.to_string();
            Ok(token_list(i, &st2, &el, id, &attr))
        });
        i.realms[0].0.borrow_mut().set_own("__tokenList", f);
    }
    {
        // URL Standard natives behind URL and URLSearchParams.
        fn parts(i: &mut Interp, u: &volant_core::url::Url) -> Value {
            let opt = |p: &str, v: &Option<String>| match v.as_deref() {
                None | Some("") => String::new(),
                Some(x) => format!("{p}{x}"),
            };
            let items = [
                u.href(),
                u.origin(),
                format!("{}:", u.scheme),
                u.username.clone(),
                u.password.clone(),
                u.host_port(),
                u.host.clone().unwrap_or_default(),
                u.port.map(|p| p.to_string()).unwrap_or_default(),
                u.pathname(),
                opt("?", &u.query),
                opt("#", &u.fragment),
                u.query.clone().unwrap_or_default(),
            ];
            let v = items.iter().map(|x| str_val(x)).collect();
            i.array(v)
        }
        let f = i.native(|i, _t, a| {
            let input = i.to_str(&arg(&a, 0))?.to_string();
            let base = match arg(&a, 1) {
                Value::Undefined => None,
                b => match volant_core::url::parse(&i.to_str(&b)?, None) {
                    Some(u) => Some(u),
                    None => return Ok(Value::Null),
                },
            };
            Ok(match volant_core::url::parse(&input, base.as_ref()) {
                Some(u) => parts(i, &u),
                None => Value::Null,
            })
        });
        i.realms[0].0.borrow_mut().set_own("__urlParse", f);
        let f = i.native(|i, _t, a| {
            let href = i.to_str(&arg(&a, 0))?.to_string();
            let which = i.to_str(&arg(&a, 1))?.to_string();
            let value = i.to_str(&arg(&a, 2))?.to_string();
            let Some(mut u) = volant_core::url::parse(&href, None) else { return Ok(Value::Null) };
            u.set(&which, &value);
            Ok(parts(i, &u))
        });
        i.realms[0].0.borrow_mut().set_own("__urlSet", f);
        let f = i.native(|i, _t, a| {
            let input = i.to_str(&arg(&a, 0))?.to_string();
            let pairs = volant_core::url::form_parse(&input).into_iter().map(|(k, v)| i.array(vec![str_val(&k), str_val(&v)])).collect();
            Ok(i.array(pairs))
        });
        i.realms[0].0.borrow_mut().set_own("__formParse", f);
        let f = i.native(|i, _t, a| {
            let input = i.to_str(&arg(&a, 0))?.to_string();
            Ok(str_val(&volant_core::url::form_encode(&input)))
        });
        i.realms[0].0.borrow_mut().set_own("__formEncode", f);
    }
    {
        // Encoding Standard natives behind TextDecoder and TextEncoder.
        let f = i.native(|i, _t, a| {
            let l = i.to_str(&arg(&a, 0))?;
            Ok(volant_core::encoding::for_label(&l).map(str_val).unwrap_or(Value::Null))
        });
        i.realms[0].0.borrow_mut().set_own("__encodingFor", f);
        let f = i.native(|i, _t, a| {
            let enc = i.to_str(&arg(&a, 0))?;
            let bytes = volant_js::typed::bytes_of(&arg(&a, 1)).unwrap_or_default();
            match volant_core::encoding::decode(&enc, &bytes, Interp::truthy(&arg(&a, 2)), Interp::truthy(&arg(&a, 3))) {
                Ok((text, used)) => Ok(i.array(vec![str_val(&text), Value::Num(used as f64)])),
                Err(()) => i.throw("TypeError", "The encoded data was not valid"),
            }
        });
        i.realms[0].0.borrow_mut().set_own("__decode", f);
        let f = i.native(|i, _t, a| {
            let t = i.to_str(&arg(&a, 0))?;
            Ok(volant_js::typed::new_bytes(i, t.as_bytes().to_vec()))
        });
        i.realms[0].0.borrow_mut().set_own("__encode", f);
        // __pack / __unpack(format, bytes): gzip, deflate (zlib's) or deflate-raw
        let f = i.native(|i, _t, a| {
            let bytes = volant_js::typed::bytes_of(&arg(&a, 1)).unwrap_or_default();
            let out = match &*i.to_str(&arg(&a, 0))? {
                "gzip" => volant_core::deflate::gzip(&bytes),
                "deflate" => volant_core::deflate::zlib(&bytes),
                _ => volant_core::deflate::deflate(&bytes),
            };
            Ok(volant_js::typed::new_bytes(i, out))
        });
        i.realms[0].0.borrow_mut().set_own("__pack", f);
        let f = i.native(|i, _t, a| {
            const LIMIT: usize = 1 << 30;
            let bytes = volant_js::typed::bytes_of(&arg(&a, 1)).unwrap_or_default();
            let out = match &*i.to_str(&arg(&a, 0))? {
                "gzip" => volant_core::deflate::gunzip(&bytes, LIMIT),
                "deflate" => volant_core::deflate::unzlib(&bytes, LIMIT),
                _ => volant_core::deflate::inflate_counted(&bytes, LIMIT).and_then(|(out, used)| if used == bytes.len() { Ok(out) } else { Err(volant_core::deflate::Error::Corrupt) }),
            };
            match out {
                Ok(out) => Ok(volant_js::typed::new_bytes(i, out)),
                Err(_) => i.throw("TypeError", "The compressed data was not valid"),
            }
        });
        i.realms[0].0.borrow_mut().set_own("__unpack", f);
    }
    {
        // Web Crypto natives: the system's randomness and the SHA digests.
        let f = i.native(|_i, _t, a| {
            let Some(view) = volant_js::typed::view_of(&arg(&a, 0)) else { return Ok(Value::Bool(false)) };
            let mut buf = view.buffer.borrow_mut();
            let Kind::Buffer(bytes) = &mut buf.kind else { return Ok(Value::Bool(false)) };
            let end = (view.offset + view.byte_len()).min(bytes.len());
            Ok(Value::Bool(view.offset <= end && volant_core::hash::os_random(&mut bytes[view.offset..end])))
        });
        i.realms[0].0.borrow_mut().set_own("__randomFill", f);
        let f = i.native(|i, _t, a| {
            let alg = i.to_str(&arg(&a, 0))?;
            let data = volant_js::typed::bytes_of(&arg(&a, 1)).unwrap_or_default();
            use volant_core::hash;
            let out = match &*alg {
                "SHA-1" => hash::sha1(&data).to_vec(),
                "SHA-256" => hash::sha256(&data).to_vec(),
                "SHA-384" => hash::sha384(&data).to_vec(),
                "SHA-512" => hash::sha512(&data).to_vec(),
                _ => return Ok(Value::Null),
            };
            Ok(volant_js::typed::new_buffer(i, out))
        });
        i.realms[0].0.borrow_mut().set_own("__digest", f);
        // CSS.supports(property, value) and CSS.supports(condition).
        let f = i.native(|i, _t, a| {
            let first = i.to_str(&arg(&a, 0))?;
            if a.len() >= 2 {
                let value = i.to_str(&arg(&a, 1))?;
                let name = first.trim();
                let name = if name.starts_with("--") { name.to_string() } else { name.to_ascii_lowercase() };
                return Ok(Value::Bool(!value.trim().is_empty() && crate::style::supports_declaration(&name, value.trim())));
            }
            // A bare declaration counts as if in parentheses.
            Ok(Value::Bool(css::supports_applies(&first) || css::supports_applies(&format!("({first})"))))
        });
        i.realms[0].0.borrow_mut().set_own("__cssSupports", f);
    }
    /// The element and attribute a DOMTokenList stands for.
    fn list_of(i: &Interp, this: &Value) -> Res<(NodeId, String)> {
        let id = this_node(i, this)?;
        let attr = match this {
            Value::Obj(o) => match hidden(o, "\0attr") {
                Some(Value::Str(s)) => s.to_string(),
                _ => "class".into(),
            },
            _ => "class".into(),
        };
        Ok((id, attr))
    }
    /// The token set: the attribute split on ASCII whitespace, duplicates dropped.
    fn tokens(st: &S, id: NodeId, attr: &str) -> Vec<String> {
        let s = st.borrow();
        let mut out: Vec<String> = Vec::new();
        for t in s.dom.attr(id, attr).unwrap_or("").split(|c: char| matches!(c, ' ' | '\t' | '\n' | '\x0c' | '\r')).filter(|t| !t.is_empty()) {
            if !out.iter().any(|x| x == t) {
                out.push(t.to_string());
            }
        }
        out
    }
    /// DOMTokenList's update steps.
    fn set_tokens(st: &S, id: NodeId, attr: &str, c: Vec<String>) {
        if c.is_empty() && st.borrow().dom.attr(id, attr).is_none() {
            return;
        }
        set_attr(&mut st.borrow_mut().dom, id, attr, &c.join(" "));
        changed(st);
    }
    fn token(i: &mut Interp, v: &Value) -> Res<String> {
        let t = i.to_str(v)?.to_string();
        if t.is_empty() {
            return i.throw("DOM:SyntaxError", "a token can't be empty");
        }
        if t.contains([' ', '\t', '\n', '\x0c', '\r']) {
            return i.throw("InvalidCharacterError", "a token can't contain whitespace");
        }
        Ok(t)
    }
    let st_tl = st.clone();
    let tl_proto = class_list.clone();
    let tl_method = move |i: &Interp, name: &str, f: fn(&mut Interp, &S, NodeId, &str, Vec<Value>) -> Res<Value>| {
        let st = st_tl.clone();
        def(i, &tl_proto, name, move |i, t, a| {
            let (id, attr) = list_of(i, &t)?;
            let r = f(i, &st, id, &attr, a);
            sync_indices(&st, &t, id, &attr);
            deliver_changes(i, &st)?;
            r
        });
    };
    tl_method(i, "add", |i, st, id, attr, a| {
        let mut want = Vec::new();
        for v in &a {
            want.push(token(i, v)?);
        }
        let mut c = tokens(st, id, attr);
        for t in want {
            if !c.contains(&t) {
                c.push(t);
            }
        }
        set_tokens(st, id, attr, c);
        Ok(Value::Undefined)
    });
    tl_method(i, "remove", |i, st, id, attr, a| {
        let mut gone = Vec::new();
        for v in &a {
            gone.push(token(i, v)?);
        }
        let mut c = tokens(st, id, attr);
        c.retain(|x| !gone.contains(x));
        set_tokens(st, id, attr, c);
        Ok(Value::Undefined)
    });
    tl_method(i, "toggle", |i, st, id, attr, a| {
        let t = token(i, &arg(&a, 0))?;
        let mut c = tokens(st, id, attr);
        let has = c.contains(&t);
        let force = match arg(&a, 1) {
            Value::Undefined => None,
            f => Some(Interp::truthy(&f)),
        };
        let want = force.unwrap_or(!has);
        if has == want {
            return Ok(Value::Bool(want));
        }
        if want {
            c.push(t);
        } else {
            c.retain(|x| *x != t);
        }
        set_tokens(st, id, attr, c);
        Ok(Value::Bool(want))
    });
    tl_method(i, "contains", |i, st, id, attr, a| {
        let t = i.to_str(&arg(&a, 0))?.to_string();
        Ok(Value::Bool(tokens(st, id, attr).contains(&t)))
    });
    tl_method(i, "replace", |i, st, id, attr, a| {
        // Either one empty is a SyntaxError before either's whitespace is looked at.
        let (o, n) = (i.to_str(&arg(&a, 0))?, i.to_str(&arg(&a, 1))?);
        if o.is_empty() || n.is_empty() {
            return i.throw("DOM:SyntaxError", "a token can't be empty");
        }
        let old = token(i, &arg(&a, 0))?;
        let new = token(i, &arg(&a, 1))?;
        let mut c = tokens(st, id, attr);
        let Some(p) = c.iter().position(|x| *x == old) else { return Ok(Value::Bool(false)) };
        if old == new {
            // Nothing moves, but the attribute is still written (and observers told).
        } else if c.contains(&new) {
            c.remove(p);
            let q = c.iter().position(|x| *x == new).unwrap_or(0);
            // The new token takes the earlier of the two places.
            if q > p {
                let n = c.remove(q);
                c.insert(p, n);
            }
        } else {
            c[p] = new;
        }
        set_tokens(st, id, attr, c);
        Ok(Value::Bool(true))
    });
    tl_method(i, "supports", |i, _st, _id, attr, a| {
        let t = i.to_str(&arg(&a, 0))?.to_ascii_lowercase();
        let supported: &[&str] = match attr {
            "rel" => &["alternate", "stylesheet", "icon", "preload", "prefetch", "preconnect", "dns-prefetch", "modulepreload", "noopener", "noreferrer", "opener", "manifest", "next", "search", "author", "help", "license", "bookmark", "external", "nofollow", "tag"],
            "sandbox" => &["allow-downloads", "allow-forms", "allow-modals", "allow-orientation-lock", "allow-pointer-lock", "allow-popups", "allow-popups-to-escape-sandbox", "allow-presentation", "allow-same-origin", "allow-scripts", "allow-top-navigation", "allow-top-navigation-by-user-activation", "allow-top-navigation-to-custom-protocols"],
            _ => return i.throw("TypeError", &format!("{attr} has no supported tokens")),
        };
        Ok(Value::Bool(supported.contains(&t.as_str())))
    });
    tl_method(i, "item", |i, st, id, attr, a| {
        let k = i.to_number(&arg(&a, 0))?;
        let k = if k.is_finite() { (k.trunc() as i64).rem_euclid(1 << 32) as usize } else { 0 };
        Ok(tokens(st, id, attr).get(k).map(|s| str_val(s)).unwrap_or(Value::Null))
    });
    tl_method(i, "forEach", |i, st, id, attr, a| {
        let f = arg(&a, 0);
        let this = arg(&a, 1);
        for (k, c) in tokens(st, id, attr).into_iter().enumerate() {
            i.call(&f, this.clone(), vec![str_val(&c), Value::Num(k as f64)])?;
        }
        Ok(Value::Undefined)
    });
    tl_method(i, "toString", |_i, st, id, attr, _a| Ok(str_val(st.borrow().dom.attr(id, attr).unwrap_or(""))));
    for name in ["\0@iterator", "values", "keys", "entries"] {
        let st = st.clone();
        def(i, &class_list, name, move |i, t, _a| {
            let (id, attr) = list_of(i, &t)?;
            let list: Vec<Value> = tokens(&st, id, &attr).iter().map(|c| str_val(c)).collect();
            let arr = i.array(list);
            let f = i.get(&arr, if name == "\0@iterator" { "values" } else { name })?;
            i.call(&f, arr, vec![])
        });
    }
    {
        let st1 = st.clone();
        let len = i.native(move |i, t, _a| {
            let (id, attr) = list_of(i, &t)?;
            Ok(Value::Num(tokens(&st1, id, &attr).len() as f64))
        });
        class_list.borrow_mut().set_slot("length", Slot::accessor(Some(len), None));
        let st2 = st.clone();
        let get = i.native(move |i, t, _a| {
            let (id, attr) = list_of(i, &t)?;
            Ok(str_val(st2.borrow().dom.attr(id, &attr).unwrap_or("")))
        });
        let st3 = st.clone();
        let set = i.native(move |i, t, a| {
            let (id, attr) = list_of(i, &t)?;
            let v = i.to_str(&arg(&a, 0))?;
            set_attr(&mut st3.borrow_mut().dom, id, &attr, &v);
            changed(&st3);
            Ok(Value::Undefined)
        });
        class_list.borrow_mut().set_slot("value", Slot::accessor(Some(get), Some(set)));
    }
    // style
    getter(i, st, &element, "style", |i, st, id| {
        if let Some(v) = st.borrow().styles.get(&id) {
            return Ok(v.clone());
        }
        let decls = st.borrow().dom.attr(id, "style").map(css::parse_declarations).unwrap_or_default();
        let proto = st.borrow().protos.as_ref().map(|p| p.style.clone());
        let o = i.obj(Kind::Plain);
        if let Value::Obj(oo) = &o {
            oo.borrow_mut().set_proto(proto);
            for d in decls {
                if d.important {
                    set_important(oo, &d.name, true);
                }
                oo.borrow_mut().set_own(&style_slot(&camel(&d.name)), str_val(&d.value));
            }
        }
        {
            let mut s = st.borrow_mut();
            watch(&mut s, id, false, &o);
            s.styles.insert(id, o.clone());
        }
        Ok(o)
    });
    def(i, &style_p, "setProperty", |i, t, a| {
        let name = i.to_str(&arg(&a, 0))?;
        let k = camel(&name);
        let v = arg(&a, 1);
        let important = match arg(&a, 2) {
            Value::Undefined | Value::Null => false,
            p => {
                let p = i.to_str(&p)?;
                if !p.is_empty() && !p.eq_ignore_ascii_case("important") {
                    return Ok(Value::Undefined); // an unknown priority: no change
                }
                !p.is_empty()
            }
        };
        if let Value::Obj(o) = &t {
            set_important(o, &kebab(&k), important);
        }
        i.set(&t, &k, if matches!(v, Value::Null) { str_val("") } else { v })?;
        Ok(Value::Undefined)
    });
    def(i, &style_p, "getPropertyPriority", |i, t, a| {
        let name = kebab(&camel(&i.to_str(&arg(&a, 0))?));
        let set = matches!(i.get(&t, &camel(&name))?, Value::Str(s) if !s.is_empty());
        Ok(str_val(match &t {
            Value::Obj(o) if set && is_important(o, &name) => "important",
            _ => "",
        }))
    });
    def(i, &style_p, "getPropertyValue", |i, t, a| {
        let k = camel(&i.to_str(&arg(&a, 0))?);
        match i.get(&t, &k)? {
            Value::Undefined => Ok(str_val("")),
            v => Ok(v),
        }
    });
    def(i, &style_p, "removeProperty", |i, t, a| {
        let k = camel(&i.to_str(&arg(&a, 0))?);
        let old = i.get(&t, &k)?;
        if let Value::Obj(o) = &t {
            set_important(o, &kebab(&k), false);
            o.borrow_mut().delete(&style_slot(&k));
        }
        Ok(old)
    });
    let css_text_get = i.native(|i, t, _a| {
        let Value::Obj(o) = &t else { return Ok(str_val("")) };
        let keys = style_keys(o);
        let mut parts = Vec::new();
        for k in keys {
            let v = i.get(&t, &k)?;
            let v = i.to_str(&v)?;
            if !v.is_empty() {
                let name = kebab(&k);
                parts.push(format!("{name}: {v}{};", if is_important(o, &name) { " !important" } else { "" }));
            }
        }
        Ok(str_val(&parts.join(" ")))
    });
    let css_text_set = i.native(|i, t, a| {
        let text = i.to_str(&arg(&a, 0))?;
        if let Value::Obj(o) = &t {
            for k in style_keys(o) {
                o.borrow_mut().delete(&style_slot(&k));
            }
            o.borrow_mut().set_own("\0important", str_val(""));
            for d in css::parse_declarations(&text) {
                if d.important {
                    set_important(o, &d.name, true);
                }
                o.borrow_mut().set_own(&style_slot(&camel(&d.name)), str_val(&d.value));
            }
        }
        Ok(Value::Undefined)
    });
    style_p.borrow_mut().set_slot("cssText", Slot::accessor(Some(css_text_get), Some(css_text_set)));
    // Each property the engine takes, camel-cased and dashed: "" until set, and kept as the
    // object's own (camel-cased) property once it is, as the inline style is read back.
    for name in crate::style::property_names() {
        let key: Rc<str> = camel(&name).into();
        let slot: Rc<str> = style_slot(&key).into();
        let k = slot.clone();
        let get = i.native(move |_i, t, _a| {
            let Value::Obj(o) = &t else { return Ok(str_val("")) };
            Ok(match o.borrow().get_own(&k) {
                Some(Slot::Data(v)) => v.clone(),
                _ => str_val(""),
            })
        });
        let k = slot.clone();
        let dashed: Rc<str> = name.as_str().into();
        let set = i.native(move |i, t, a| {
            let v = match arg(&a, 0) {
                Value::Null => Rc::from(""),
                v => i.to_str(&v)?,
            };
            // Math functions of the wrong type (or badly written) leave the property as it was;
            // ones that are fine are kept simplified.
            if !crate::cssmath::valid(&dashed, &v) {
                return Ok(Value::Undefined);
            }
            let v: Rc<str> = crate::cssmath::specified(&dashed, &v).map(Rc::from).unwrap_or(v);
            if let Value::Obj(o) = &t {
                o.borrow_mut().set_own(&k, str_val(&v));
            }
            Ok(Value::Undefined)
        });
        let names: Vec<String> = if name == "float" { vec!["float".into(), "cssFloat".into()] } else { vec![key.to_string(), name.clone()] };
        for n in names {
            if style_p.borrow().get_own(&n).is_none() {
                style_p.borrow_mut().set_slot(&n, Slot::accessor(Some(get.clone()), Some(set.clone())));
            }
        }
    }
    // dataset
    getter(i, st, &element, "dataset", |i, st, id| {
        if let Some(v) = st.borrow().datasets.get(&id) {
            return Ok(v.clone());
        }
        let pairs: Vec<(String, String)> = match &st.borrow().dom.nodes[id as usize].data {
            Data::Element { attrs, .. } => attrs.iter().filter_map(|(k, v)| k.strip_prefix("data-").map(|k| (camel(k), v.clone()))).collect(),
            _ => Vec::new(),
        };
        let o = i.obj(Kind::Plain);
        for (k, v) in pairs {
            i.set(&o, &k, str_val(&v))?;
        }
        {
            let mut s = st.borrow_mut();
            watch(&mut s, id, true, &o);
            s.datasets.insert(id, o.clone());
        }
        Ok(o)
    });
    // Form controls.
    accessor(
        i,
        st,
        &element,
        "value",
        |i, st, id| {
            flush(i, st);
            Ok(str_val(&field_value(&st.borrow().dom, id)))
        },
        |i, st, id, v| {
            let v = if matches!(v, Value::Null) { "".into() } else { i.to_str(&v)? };
            set_field_value(&mut st.borrow_mut().dom, id, &v);
            changed(st);
            Ok(())
        },
    );
    accessor(
        i,
        st,
        &element,
        "defaultValue",
        |_i, st, id| {
            let s = st.borrow();
            // A textarea's default value is its text.
            Ok(str_val(&if s.dom.tag(id) == Some("textarea") { s.dom.text(id) } else { s.dom.attr(id, "value").unwrap_or("").to_string() }))
        },
        |i, st, id, v| {
            let v = i.to_str(&v)?; // null is "null" here (unlike for value)
            {
                let mut s = st.borrow_mut();
                if s.dom.tag(id) == Some("textarea") {
                    set_text(&mut s.dom, id, &v);
                } else {
                    set_attr(&mut s.dom, id, "value", &v);
                }
            }
            changed(st);
            Ok(())
        },
    );
    // checked and selected: the control's own state, apart from the attributes
    // (defaultChecked and defaultSelected).
    accessor(
        i,
        st,
        &html_element,
        "checked",
        |_i, st, id| Ok(Value::Bool(st.borrow().dom.checked(id))),
        |_i, st, id, v| {
            set_checked(&mut st.borrow_mut().dom, id, Interp::truthy(&v));
            changed(st);
            Ok(())
        },
    );
    accessor(
        i,
        st,
        &html_element,
        "selected",
        |_i, st, id| {
            let s = st.borrow();
            // A single-choice select with nothing chosen shows (and so has chosen) its first option.
            let shown = select_of(&s.dom, id).filter(|&sel| s.dom.attr(sel, "multiple").is_none()).and_then(|sel| crate::forms::selected_option(&s.dom, sel));
            Ok(Value::Bool(s.dom.selected(id) || shown == Some(id)))
        },
        |_i, st, id, v| {
            set_selected(&mut st.borrow_mut().dom, id, Interp::truthy(&v));
            changed(st);
            Ok(())
        },
    );
    getter(i, st, &element, "valueAsNumber", |_i, st, id| Ok(Value::Num(field_value(&st.borrow().dom, id).trim().parse().unwrap_or(f64::NAN))));
    getter(i, st, &element, "options", |i, st, id| {
        let found: Vec<NodeId> = {
            let s = st.borrow();
            descendants(&s.dom, id).into_iter().filter(|&o| s.dom.tag(o) == Some("option")).collect()
        };
        Ok(wrap_list(i, st, found))
    });
    accessor(
        i,
        st,
        &element,
        "selectedIndex",
        |_i, st, id| {
            let s = st.borrow();
            let options: Vec<NodeId> = descendants(&s.dom, id).into_iter().filter(|&o| s.dom.tag(o) == Some("option")).collect();
            let sel = crate::forms::selected_option(&s.dom, id);
            Ok(Value::Num(sel.and_then(|x| options.iter().position(|&o| o == x)).map(|p| p as f64).unwrap_or(-1.0)))
        },
        |i, st, id, v| {
            let k = i.to_number(&v)? as i64;
            let mut s = st.borrow_mut();
            let options: Vec<NodeId> = descendants(&s.dom, id).into_iter().filter(|&o| s.dom.tag(o) == Some("option")).collect();
            for (n, &o) in options.iter().enumerate() {
                s.dom.live.entry(o).or_default().selected = Some(n as i64 == k);
            }
            s.generation += 1;
            Ok(())
        },
    );
    getter(i, st, &element, "text", |_i, st, id| Ok(str_val(st.borrow().dom.text(id).trim())));
    getter(i, st, &element, "form", |i, st, id| {
        let f = closest(&st.borrow().dom, id, |d, n| d.tag(n) == Some("form"));
        Ok(wrap_opt(i, st, f))
    });
    getter(i, st, &element, "elements", |i, st, id| {
        let found: Vec<NodeId> = {
            let s = st.borrow();
            descendants(&s.dom, id).into_iter().filter(|&n| matches!(s.dom.tag(n), Some("input" | "select" | "textarea" | "button"))).collect()
        };
        Ok(wrap_list(i, st, found))
    });
    method(i, st, &element, "submit", |i, st, id, _a| {
        submit(i, st, id, None);
        Ok(Value::Undefined)
    });
    method(i, st, &element, "requestSubmit", |i, st, id, _a| {
        submit(i, st, id, None);
        Ok(Value::Undefined)
    });
    method(i, st, &element, "reset", |i, st, id, _a| {
        if st.borrow().dom.tag(id) == Some("form") {
            reset(i, st, id);
        }
        Ok(Value::Undefined)
    });
    method(i, st, &element, "checkValidity", |_i, _st, _id, _a| Ok(Value::Bool(true)));
    method(i, st, &element, "reportValidity", |_i, _st, _id, _a| Ok(Value::Bool(true)));
    method(i, st, &element, "setCustomValidity", |_i, _st, _id, _a| Ok(Value::Undefined));
    method(i, st, &element, "select", |_i, _st, _id, _a| Ok(Value::Undefined));
    method(i, st, &element, "setSelectionRange", |i, st, id, a| {
        let end = i.to_number(&arg(&a, 1))?;
        let mut s = st.borrow_mut();
        if s.focus == Some(id) && end.is_finite() {
            let len = field_value(&s.dom, id).chars().count();
            s.caret = (end.max(0.0) as usize).min(len);
            s.generation += 1;
        }
        Ok(Value::Undefined)
    });
    for name in ["selectionStart", "selectionEnd"] {
        accessor(
            i,
            st,
            &element,
            name,
            |_i, st, id| {
                let s = st.borrow();
                let len = field_value(&s.dom, id).chars().count();
                Ok(Value::Num(if s.focus == Some(id) { s.caret.min(len) } else { len } as f64))
            },
            |i, st, id, v| {
                let n = i.to_number(&v)?;
                let mut s = st.borrow_mut();
                if s.focus == Some(id) && n.is_finite() {
                    let len = field_value(&s.dom, id).chars().count();
                    s.caret = (n.max(0.0) as usize).min(len);
                    s.generation += 1;
                }
                Ok(())
            },
        );
    }
    method(i, st, &element, "click", |i, st, id, _a| {
        // A disabled form control ignores click().
        let disabled = {
            let s = st.borrow();
            matches!(s.dom.tag(id), Some("button" | "input" | "select" | "textarea")) && s.dom.attr(id, "disabled").is_some()
        };
        if !disabled {
            let ev = make_event(i, st, "click", true, true);
            let _ = i.set(&ev, "isTrusted", Value::Bool(false));
            dispatch_click(i, st, id, &ev);
        }
        Ok(Value::Undefined)
    });
    method(i, st, &element, "focus", |i, st, id, _a| {
        focus(i, st, Some(id));
        Ok(Value::Undefined)
    });
    method(i, st, &element, "blur", |i, st, id, _a| {
        if st.borrow().focus == Some(id) {
            focus(i, st, None);
        }
        Ok(Value::Undefined)
    });
    method(i, st, &element, "showModal", |_i, st, id, _a| {
        set_attr(&mut st.borrow_mut().dom, id, "open", "");
        changed(st);
        Ok(Value::Undefined)
    });
    method(i, st, &element, "show", |_i, st, id, _a| {
        set_attr(&mut st.borrow_mut().dom, id, "open", "");
        changed(st);
        Ok(Value::Undefined)
    });
    method(i, st, &element, "close", |_i, st, id, _a| {
        remove_attr(&mut st.borrow_mut().dom, id, "open");
        changed(st);
        Ok(Value::Undefined)
    });
    // Geometry, from a layout of the document as it is now (made when asked, and kept until it changes).
    let rect = |i: &mut Interp, st: &S, id: NodeId| -> Res<Value> {
        flush(i, st);
        let g = geometry(st);
        let (at, view_h) = page_view(st);
        let [x, y, w, h] = g.on_screen(id, at, view_h).unwrap_or_default().map(|v| v as f64);
        let proto = {
            let c = i.realms[0].0.borrow().get_own("DOMRect").cloned();
            match c {
                Some(Slot::Data(c)) => match i.get(&c, "prototype")? {
                    Value::Obj(p) => Some(p),
                    _ => None,
                },
                _ => None,
            }
        };
        let o = i.obj(Kind::Plain);
        if let (Value::Obj(oo), Some(p)) = (&o, proto) {
            oo.borrow_mut().set_proto(Some(p));
        }
        for (k, v) in [("x", x), ("y", y), ("left", x), ("top", y), ("width", w), ("height", h), ("right", x + w), ("bottom", y + h)] {
            if let Value::Obj(oo) = &o {
                oo.borrow_mut().set_own(k, Value::Num(v));
            }
        }
        Ok(o)
    };
    method(i, st, &element, "getBoundingClientRect", move |i, st, id, _a| rect(i, st, id));
    method(i, st, &element, "getClientRects", move |i, st, id, _a| {
        let r = rect(i, st, id)?;
        Ok(i.array(vec![r]))
    });
    // SVG geometry, in the element's own user units.
    method(i, st, &svg_graphics, "getBBox", move |i, st, id, _a| {
        let [x, y, w, h] = crate::vector::bbox(&st.borrow().dom, id).unwrap_or_default();
        let o = i.obj(Kind::Plain);
        if let Value::Obj(oo) = &o {
            for (k, v) in [("x", x), ("y", y), ("width", w), ("height", h)] {
                oo.borrow_mut().set_own(k, Value::Num(v as f64));
            }
        }
        Ok(o)
    });
    method(i, st, &svg_graphics, "getTotalLength", move |_i, st, id, _a| Ok(Value::Num(crate::vector::total_length(&st.borrow().dom, id) as f64)));
    // A point argument: anything with x and y (an SVGPoint or DOMPoint, or a dictionary).
    fn point_arg(i: &mut Interp, a: &[Value]) -> Res<(f32, f32)> {
        let Some(p) = a.first() else { return Ok((0.0, 0.0)) };
        let x = i.get(p, "x")?;
        let y = i.get(p, "y")?;
        Ok((i.to_number(&x)? as f32, i.to_number(&y)? as f32))
    }
    method(i, st, &svg_graphics, "isPointInFill", move |i, st, id, a| {
        let (x, y) = point_arg(i, &a)?;
        Ok(Value::Bool(crate::vector::point_in_fill(&st.borrow().dom, id, x, y)))
    });
    method(i, st, &svg_graphics, "getPointAtLength", move |i, st, id, a| {
        let len = match a.first() {
            Some(v) => i.to_number(v)? as f32,
            None => 0.0,
        };
        let (x, y) = crate::vector::point_at_length(&st.borrow().dom, id, len);
        let make = i.get(&Value::Obj(i.global_obj.clone()), "DOMPoint")?;
        i.construct(&make, vec![Value::Num(x as f64), Value::Num(y as f64)])
    });
    // An <svg>'s factories for its geometry types (DOMPoint and DOMMatrix stand in for them).
    method(i, st, &svg_graphics, "createSVGPoint", move |i, _st, _id, _a| {
        let make = i.get(&Value::Obj(i.global_obj.clone()), "DOMPoint")?;
        i.construct(&make, vec![])
    });
    method(i, st, &svg_graphics, "createSVGMatrix", move |i, _st, _id, _a| {
        let make = i.get(&Value::Obj(i.global_obj.clone()), "DOMMatrix")?;
        i.construct(&make, vec![])
    });
    for (prop, which) in [("offsetWidth", 0), ("clientWidth", 2), ("scrollWidth", 4), ("offsetHeight", 1), ("clientHeight", 3), ("scrollHeight", 5)] {
        getter(i, st, &element, prop, move |i, st, id| Ok(Value::Num(box_sizes(i, st, id)[which].round() as f64)));
    }
    for (prop, which) in [("offsetTop", 1), ("offsetLeft", 0)] {
        getter(i, st, &element, prop, move |i, st, id| {
            flush(i, st);
            let g = geometry(st);
            let Some(b) = g.boxes.get(&id).copied() else { return Ok(Value::Num(0.0)) };
            let parent = offset_parent(st, id);
            let base = parent.filter(|&p| st.borrow().dom.tag(p) != Some("body")).and_then(|p| g.boxes.get(&p).copied()).unwrap_or_default();
            Ok(Value::Num((b[which] - base[which]).round() as f64))
        });
    }
    for (prop, side) in [("clientTop", "border-top-width"), ("clientLeft", "border-left-width")] {
        getter(i, st, &element, prop, move |_i, st, id| Ok(Value::Num(computed(st, id, side).trim_end_matches("px").parse::<f64>().unwrap_or(0.0).round())));
    }
    fn top_of(st: &S, id: NodeId) -> f32 {
        if scrolls_page(st, id) { st.borrow().page_y } else { st.borrow().dom.scroll.get(&id).map_or(0.0, |o| o.1) }
    }
    accessor(i, st, &element, "scrollTop", |_i, st, id| Ok(Value::Num(top_of(st, id) as f64)), |i, st, id, v| {
        let v = i.to_number(&v)?;
        set_scroll(i, st, id, None, Some(v));
        Ok(())
    });
    accessor(i, st, &element, "scrollLeft", |_i, st, id| Ok(Value::Num(st.borrow().dom.scroll.get(&id).map_or(0.0, |o| o.0) as f64)), |i, st, id, v| {
        let v = i.to_number(&v)?;
        set_scroll(i, st, id, Some(v), None);
        Ok(())
    });
    // scroll(x, y) / scroll({left, top}) and scrollBy, relative to where it is.
    for (name, by) in [("scroll", false), ("scrollTo", false), ("scrollBy", true)] {
        method(i, st, &element, name, move |i, st, id, a| {
            let (mut left, mut top) = (None, None);
            match a.first() {
                Some(Value::Obj(o)) if a.len() == 1 => {
                    let o = Value::Obj(o.clone());
                    for (k, slot) in [("left", &mut left), ("top", &mut top)] {
                        let v = i.get(&o, k)?;
                        if !matches!(v, Value::Undefined) {
                            *slot = Some(i.to_number(&v)?);
                        }
                    }
                }
                Some(x) if a.len() >= 2 => {
                    left = Some(i.to_number(x)?);
                    top = Some(i.to_number(&a[1])?);
                }
                _ => {}
            }
            if by {
                let cur = (st.borrow().dom.scroll.get(&id).map_or(0.0, |o| o.0), top_of(st, id));
                left = left.map(|l| cur.0 as f64 + if l.is_finite() { l } else { 0.0 });
                top = top.map(|t| cur.1 as f64 + if t.is_finite() { t } else { 0.0 });
            }
            set_scroll(i, st, id, left, top);
            Ok(Value::Undefined)
        });
    }
    // scrollIntoView: each box it's in that scrolls brings it into view (`block` start by
    // default, `inline` nearest).
    method(i, st, &element, "scrollIntoView", |i, st, id, a| {
        let (mut block, mut inline) = ("start".to_string(), "nearest".to_string());
        match a.first() {
            Some(Value::Bool(false)) => block = "end".into(),
            Some(o @ Value::Obj(_)) => {
                for (k, slot) in [("block", &mut block), ("inline", &mut inline)] {
                    let v = i.get(o, k)?;
                    if !matches!(v, Value::Undefined) {
                        *slot = i.to_str(&v)?.to_string();
                    }
                }
            }
            _ => {}
        }
        flush(i, st);
        let mut p = st.borrow().dom.parent(id);
        while p != ROOT && (p as usize) < st.borrow().dom.nodes.len() {
            if st.borrow().dom.tag(p).is_some() && scroller(st, p) {
                let g = geometry(st);
                let (Some(e), Some(c)) = (g.boxes.get(&id).copied(), g.boxes.get(&p).copied()) else { break };
                let z = box_sizes(i, st, p);
                let side = |k: &str| computed(st, p, k).trim_end_matches("px").parse::<f32>().unwrap_or(0.0);
                let (cx, cy) = (c[0] + side("border-left-width"), c[1] + side("border-top-width"));
                let cur = st.borrow().dom.scroll.get(&p).copied().unwrap_or((0.0, 0.0));
                let to = |how: &str, at: f32, len: f32, view: f32, now: f32| -> f32 {
                    match how {
                        "end" => now + at + len - view,
                        "center" => now + at + len / 2.0 - view / 2.0,
                        "nearest" if at >= 0.0 && at + len <= view => now,
                        "nearest" if at < 0.0 || len > view => now + at,
                        "nearest" => now + at + len - view,
                        _ => now + at,
                    }
                };
                let top = to(&block, e[1] - cy, e[3], z[3], cur.1);
                let left = to(&inline, e[0] - cx, e[2], z[2], cur.0);
                set_scroll(i, st, p, Some(left as f64), Some(top as f64));
            }
            let q = st.borrow().dom.parent(p);
            if q == p {
                break;
            }
            p = q;
        }
        // Then the window itself.
        flush(i, st);
        let g = geometry(st);
        let (at, view_h) = page_view(st);
        if let Some([_, y, _, h]) = g.on_screen(id, at, view_h) {
            let to = match block.as_str() {
                "end" => y + h - view_h,
                "center" => y + h / 2.0 - view_h / 2.0,
                "nearest" if y >= 0.0 && y + h <= view_h => 0.0,
                "nearest" if y > 0.0 && h <= view_h => y + h - view_h,
                _ => y,
            };
            if to != 0.0 {
                scroll_page(i, st, (at + to) as f64);
            }
        }
        Ok(Value::Undefined)
    });
    getter(i, st, &element, "offsetParent", |i, st, id| {
        flush(i, st);
        let p = offset_parent(st, id);
        Ok(wrap_opt(i, st, p))
    });
    for name in ["setPointerCapture", "releasePointerCapture", "requestFullscreen"] {
        method(i, st, &element, name, |_i, _st, _id, _a| Ok(Value::Undefined));
    }
    // (The prelude checks attachShadow's options and hides closed roots.)
    method(i, st, &element, "attachShadow", |i, st, id, _a| {
        // A declarative shadow root is the script's to fill, emptied.
        let declared = {
            let s = st.borrow();
            s.dom.shadow.roots.get(&id).copied().filter(|&r| s.dom.attr(r, "declarative").is_some())
        };
        if let Some(r) = declared {
            let kids = st.borrow().dom.children(r).to_vec();
            for k in kids {
                detach(&mut st.borrow_mut().dom, k);
            }
            let mut s = st.borrow_mut();
            if let Data::Element { attrs, .. } = &mut s.dom.nodes[r as usize].data {
                attrs.retain(|(k, _)| &**k != "declarative");
            }
            s.generation += 1;
            drop(s);
            return Ok(wrap(i, st, r));
        }
        if st.borrow().dom.shadow.roots.contains_key(&id) {
            return i.throw("NotSupportedError", "Failed to execute 'attachShadow' on 'Element': Shadow root cannot be created on a host which already hosts a shadow tree.");
        }
        // (mode, delegatesFocus, clonable, serializable: kept as the root's attributes.)
        let mut attrs: Vec<(Box<str>, String)> = Vec::new();
        if let Some(m) = _a.first().filter(|v| !matches!(v, Value::Undefined)) {
            attrs.push(("mode".into(), i.to_str(m)?.to_string()));
        }
        for (k, n) in [("delegatesfocus", 1), ("clonable", 2), ("serializable", 3)] {
            if _a.get(n).is_some_and(Interp::truthy) {
                attrs.push((k.into(), String::new()));
            }
        }
        if _a.get(4).is_some_and(Interp::truthy) {
            attrs.push(("slotassignment".into(), "manual".into()));
        }
        let r = {
            let mut s = st.borrow_mut();
            let r = new_node(&mut s.dom, Data::Element { name: SHADOW_ROOT.into(), attrs });
            s.dom.shadow.roots.insert(id, r);
            s.dom.shadow.hosts.insert(r, id);
            s.generation += 1;
            r
        };
        Ok(wrap(i, st, r))
    });
    // setHTMLUnsafe(html): innerHTML that attaches declarative shadow roots.
    for o in [&element, &shadow_root] {
        method(i, st, o, "setHTMLUnsafe", |i, st, id, a| {
            let h = match a.first() {
                Some(v) => i.to_str(v)?.to_string(),
                None => "undefined".into(),
            };
            let mut s = st.borrow_mut();
            let parsed = parse_in(&s.dom, id, &h);
            let target = if is_template(&s.dom, id) { contents_of(&mut s.dom, id) } else { id };
            for c in s.dom.children(target).to_vec() {
                detach(&mut s.dom, c);
            }
            let start = s.dom.nodes.len() as NodeId;
            let frag = import(&mut s.dom, &parsed);
            html::attach_declared_shadows_from(&mut s.dom, start);
            mark_started(&mut s, frag);
            let _ = insert(&mut s.dom, target, frag, None);
            s.generation += 1;
            Ok(Value::Undefined)
        });
        // (The prelude turns getHTML's options into these arguments.)
        method(i, st, o, "__getHTML", |_i, st, id, a| {
            let serializable = a.first().is_some_and(Interp::truthy);
            let roots: Vec<NodeId> = a.iter().skip(1).filter_map(node_of).collect();
            let s = st.borrow();
            let sh = Shadows { serializable, roots: &roots };
            let mut out = String::new();
            shadow_template(&s.dom, id, &mut out, &sh);
            for &c in s.dom.children(s.dom.contents.get(&id).copied().unwrap_or(id)) {
                serialize_in(&s.dom, c, &mut out, Some(&sh));
            }
            Ok(str_val(&out))
        });
    }
    getter(i, st, &element, "shadowRoot", |i, st, id| {
        let r = st.borrow().dom.shadow.roots.get(&id).copied();
        Ok(wrap_opt(i, st, r))
    });
    getter(i, st, &shadow_root, "host", |i, st, id| {
        let h = st.borrow().dom.shadow.hosts.get(&id).copied();
        Ok(wrap_opt(i, st, h))
    });
    getter(i, st, &element, "content", |i, st, id| {
        let is_template = { let s = st.borrow(); is_template(&s.dom, id) };
        if !is_template {
            return Ok(Value::Undefined);
        }
        let f = contents_of(&mut st.borrow_mut().dom, id);
        Ok(wrap(i, st, f))
    });
    getter(i, st, &element, "isContentEditable", |_i, _st, _id| Ok(Value::Bool(false)));
    getter(i, st, &element, "complete", |_i, _st, _id| Ok(Value::Bool(true)));
    for prop in ["naturalWidth", "naturalHeight"] {
        getter(i, st, &element, prop, |_i, _st, _id| Ok(Value::Num(0.0)));
    }
    for name in ["play", "load"] {
        method(i, st, &element, name, |i, _st, _id, _a| Ok(i.promise_resolve(Value::Undefined)));
    }
    method(i, st, &element, "pause", |_i, _st, _id, _a| Ok(Value::Undefined));

    // ---------------------------------------------------------- Document
    getter(i, st, &document, "documentElement", |i, st, id| {
        let found = document_element(&st.borrow().dom, id);
        Ok(wrap_opt(i, st, found))
    });
    getter(i, st, &document, "head", |i, st, id| {
        let found = html_child(&st.borrow().dom, id, &["head"]);
        Ok(wrap_opt(i, st, found))
    });
    getter(i, st, &document, "body", |i, st, id| {
        let found = html_child(&st.borrow().dom, id, &["body", "frameset"]);
        Ok(wrap_opt(i, st, found))
    });
    getter(i, st, &document, "scrollingElement", |i, st, id| {
        let found = document_element(&st.borrow().dom, id);
        Ok(wrap_opt(i, st, found))
    });
    accessor(
        i,
        st,
        &document,
        "title",
        |_i, st, id| {
            let s = st.borrow();
            let title = descendants(&s.dom, id).into_iter().find(|&n| s.dom.tag(n) == Some("title"));
            Ok(str_val(&title.map(|t| s.dom.text(t).split_ascii_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default()))
        },
        |i, st, id, v| {
            let t = i.to_str(&v)?;
            let mut s = st.borrow_mut();
            let found = descendants(&s.dom, id).into_iter().find(|&n| s.dom.tag(n) == Some("title"));
            let title = match found {
                Some(t) => t,
                None => {
                    let Some(head) = html_child(&s.dom, id, &["head"]) else { return Ok(()) };
                    let t = new_node(&mut s.dom, Data::Element { name: "title".into(), attrs: Vec::new() });
                    let _ = insert(&mut s.dom, head, t, None);
                    t
                }
            };
            set_text(&mut s.dom, title, &t);
            s.generation += 1;
            Ok(())
        },
    );
    getter(i, st, &document, "URL", |_i, st, id| Ok(str_val(&doc_url(&st.borrow(), id))));
    getter(i, st, &document, "documentURI", |_i, st, id| Ok(str_val(&doc_url(&st.borrow(), id))));
    getter(i, st, &document, "baseURI", |_i, st, id| {
        let s = st.borrow();
        Ok(str_val(&if id == ROOT { s.base() } else { base_url_in(&s.dom, id, &doc_url(&s, id)) }))
    });
    getter(i, st, &document, "referrer", |_i, _st, _id| Ok(str_val("")));
    for name in ["characterSet", "charset", "inputEncoding"] {
        getter(i, st, &document, name, |_i, st, id| Ok(str_val(if id == ROOT { st.borrow().charset } else { "UTF-8" })));
    }
    getter(i, st, &document, "compatMode", |_i, _st, _id| Ok(str_val("CSS1Compat")));
    getter(i, st, &document, "contentType", |_i, st, id| Ok(str_val(st.borrow().documents.get(&id).map(String::as_str).unwrap_or("text/html"))));
    {
        // __newDocument(contentType): an empty document; __parseDocument(html): one parsed from markup.
        let st2 = st.clone();
        let f = i.native(move |i, _t, a| {
            let ty = i.to_str(&arg(&a, 0))?.to_string();
            let d = new_node(&mut st2.borrow_mut().dom, Data::Document);
            st2.borrow_mut().documents.insert(d, ty);
            Ok(wrap(i, &st2, d))
        });
        i.realms[0].0.borrow_mut().set_own("__newDocument", f);
        let st3 = st.clone();
        let f = i.native(move |i, _t, a| {
            let markup = i.to_str(&arg(&a, 0))?;
            let ty = match arg(&a, 1) {
                Value::Undefined => "text/html".to_string(),
                v => i.to_str(&v)?.to_string(),
            };
            let url = match arg(&a, 2) {
                Value::Undefined => None,
                v => Some(i.to_str(&v)?.to_string()),
            };
            let xml = ty != "text/html" && (ty.ends_with("/xml") || ty.ends_with("+xml"));
            let mut parsed = if xml {
                volant_core::xml::parse(&markup).unwrap_or_else(|e| {
                    // Not well-formed: the document says so, as browsers do.
                    let msg = format!("<parsererror xmlns=\"http://www.mozilla.org/newlayout/xml/parsererror.xml\">XML Parsing Error: {}</parsererror>", e.replace('<', "&lt;"));
                    volant_core::xml::parse(&msg).expect("parsererror")
                })
            } else {
                html::parse_with_scripts(&markup)
            };
            if ty == "text/html" {
                ensure_structure(&mut parsed);
            }
            let mut s = st3.borrow_mut();
            let d = new_node(&mut s.dom, Data::Document);
            s.documents.insert(d, ty);
            if let Some(u) = url {
                s.doc_urls.insert(d, u);
            }
            let start = s.dom.nodes.len() as NodeId;
            let frag = import(&mut s.dom, &parsed);
            // (A frame's document and parseHTMLUnsafe's attach declarative shadow roots.)
            if !xml && Interp::truthy(&arg(&a, 3)) {
                html::attach_declared_shadows_from(&mut s.dom, start);
            }
            for c in s.dom.children(frag).to_vec() {
                let _ = insert(&mut s.dom, d, c, None);
            }
            drop(s);
            Ok(wrap(i, &st3, d))
        });
        i.realms[0].0.borrow_mut().set_own("__parseDocument", f);
    }
    getter(i, st, &document, "visibilityState", |_i, _st, _id| Ok(str_val("visible")));
    getter(i, st, &document, "hidden", |_i, _st, _id| Ok(Value::Bool(false)));
    getter(i, st, &document, "defaultView", |i, st, id| {
        if id == ROOT {
            return Ok(Value::Obj(i.realms[0].0.clone()));
        }
        let s = st.borrow();
        Ok(s.frame_windows.get(&id).and_then(|w| s.wrappers.get(&w.0).cloned()).unwrap_or(Value::Null))
    });
    {
        // __frameWindow(win, doc): `win` becomes the window of `doc` (a frame's
        // document), with a realm of its own; its realm id.
        let st2 = st.clone();
        let f = i.native(move |i, _t, a| {
            let (Value::Obj(win), Some(doc)) = (arg(&a, 0), node_of(&arg(&a, 1))) else { return Ok(Value::Undefined) };
            let known = match hidden(&win, "\0windowNode") {
                Some(Value::Num(n)) => Some(n as NodeId),
                _ => None,
            };
            let (wn, realm) = match known {
                Some(wn) => {
                    let realm = st2.borrow().frame_windows.values().find(|w| w.0 == wn).map_or(0, |w| w.1);
                    (wn, realm)
                }
                None => {
                    let realm = i.new_realm(win.clone());
                    let wn = new_node(&mut st2.borrow_mut().dom, Data::Comment(String::new()));
                    win.borrow_mut().set_hidden("\0windowNode", Value::Num(wn as f64));
                    st2.borrow_mut().wrappers.insert(wn, Value::Obj(win.clone()));
                    for (name, which) in [("addEventListener", 0), ("removeEventListener", 1), ("dispatchEvent", 2)] {
                        let st3 = st2.clone();
                        def(i, &win, name, move |i, _t, a| match which {
                            0 => add_listener(i, &st3, wn, &a),
                            1 => remove_listener(i, &st3, wn, &a),
                            _ => {
                                let ev = arg(&a, 0);
                                let _ = i.set(&ev, "isTrusted", Value::Bool(false));
                                Ok(Value::Bool(dispatch(i, &st3, wn, &ev)))
                            }
                        });
                    }
                    // Its own eval, which runs code with the frame's globals.
                    def(i, &win, "eval", move |i, _t, a| match arg(&a, 0) {
                        Value::Str(code) => i.eval_in_realm(realm, &code, None),
                        other => Ok(other),
                    });
                    (wn, realm)
                }
            };
            let mut s = st2.borrow_mut();
            s.frame_windows.retain(|_, w| w.0 != wn);
            s.frame_windows.insert(doc, (wn, realm));
            s.window_docs.insert(wn, doc);
            if let Some(el) = node_of(&arg(&a, 2)) {
                s.realm_frames.insert(realm, (el, doc));
                s.frame_docs.insert(el, doc);
            }
            Ok(Value::Num(realm as f64))
        });
        i.realms[0].0.borrow_mut().set_own("__frameWindow", f);
        // __runFrameScript(realm, script): runs a frame's script element in its realm.
        let st2 = st.clone();
        let f = i.native(move |i, _t, a| {
            let realm = i.to_number(&arg(&a, 0))? as u32;
            if let Some(n) = node_of(&arg(&a, 1)) {
                if st2.borrow_mut().ran.insert(n) {
                    execute_in(i, &st2, n, realm);
                    deliver_changes(i, &st2)?;
                }
            }
            Ok(Value::Undefined)
        });
        i.realms[0].0.borrow_mut().set_own("__runFrameScript", f);
        // __workerRealm(scope): a realm whose global object is a worker's scope.
        let f = i.native(move |i, _t, a| match arg(&a, 0) {
            Value::Obj(scope) => Ok(Value::Num(i.new_realm(scope) as f64)),
            _ => Ok(Value::Undefined),
        });
        i.realms[0].0.borrow_mut().set_own("__workerRealm", f);
        // __runInRealm(realm, code, url): runs a worker's script (or importScripts') with its globals.
        let f = i.native(move |i, _t, a| {
            let realm = i.to_number(&arg(&a, 0))? as u32;
            let code = i.to_str(&arg(&a, 1))?.to_string();
            let url = match arg(&a, 2) {
                Value::Str(u) => Some(u.to_string()),
                _ => None,
            };
            if realm == 0 || realm as usize >= i.realms.len() {
                return i.throw("TypeError", "no such realm");
            }
            i.eval_in_realm(realm, &code, url.as_deref())
        });
        i.realms[0].0.borrow_mut().set_own("__runInRealm", f);
        // __fullyActive(f): whether a callback's frame is still in the page.
        let st2 = st.clone();
        let f = i.native(move |_i, _t, a| Ok(Value::Bool(st2.borrow().fully_active(Interp::realm_of(&arg(&a, 0))))));
        i.realms[0].0.borrow_mut().set_own("__fullyActive", f);
        // __markScripts(node, started): whether the scripts in it count as
        // already started (DOMParser's never run; createContextualFragment's may).
        let st4 = st.clone();
        let f = i.native(move |_i, _t, a| {
            if let Some(n) = node_of(&arg(&a, 0)) {
                let started = Interp::truthy(&arg(&a, 1));
                let mut s = st4.borrow_mut();
                for d in descendants(&s.dom, n) {
                    if started {
                        if s.dom.tag(d) == Some("script") {
                            s.ran.insert(d);
                        }
                    } else {
                        s.ran.remove(&d);
                    }
                }
            }
            Ok(Value::Undefined)
        });
        i.realms[0].0.borrow_mut().set_own("__markScripts", f);
        // __nativeTarget(x): a node or a window, whose listeners the engine keeps.
        let f = i.native(move |i, _t, a| {
            Ok(Value::Bool(match &arg(&a, 0) {
                Value::Obj(o) => node_of(&arg(&a, 0)).is_some() || Rc::ptr_eq(o, &i.realms[0].0) || hidden(o, "\0windowNode").is_some(),
                _ => false,
            }))
        });
        i.realms[0].0.borrow_mut().set_own("__nativeTarget", f);
        // Bumped by every change to the document (live collections compare it).
        let st3 = st.clone();
        let f = i.native(move |_i, _t, _a| Ok(Value::Num(st3.borrow().generation as f64)));
        i.realms[0].0.borrow_mut().set_own("__generation", f);
    }
    getter(i, st, &document, "activeElement", |i, st, _id| {
        let f = st.borrow().focus;
        let body = st.borrow().dom.find("body");
        Ok(wrap_opt(i, st, f.or(body)))
    });
    getter(i, st, &document, "currentScript", |i, st, _id| {
        let c = st.borrow().current_script;
        Ok(wrap_opt(i, st, c))
    });
    getter(i, st, &document, "domain", |_i, st, _id| {
        let u = st.borrow().url.clone();
        Ok(str_val(u.split("://").nth(1).and_then(|r| r.split(['/', ':', '?']).next()).unwrap_or("")))
    });
    accessor(
        i,
        st,
        &document,
        "cookie",
        |_i, st, _id| {
            let (host, url) = {
                let s = st.borrow();
                (s.host.clone(), s.url.clone())
            };
            let c = match host.cookie(&url) {
                Some(c) => c,
                None => match volant_core::http::Url::parse(&url) {
                    Some(u) => st.borrow_mut().cookies.header(&u, volant_core::cookies::now(), true),
                    None => String::new(),
                },
            };
            Ok(str_val(&c))
        },
        |i, st, _id, v| {
            let c = i.to_str(&v)?.to_string();
            let (host, url) = {
                let s = st.borrow();
                (s.host.clone(), s.url.clone())
            };
            if !host.set_cookie(&url, &c) {
                if let Some(u) = volant_core::http::Url::parse(&url) {
                    st.borrow_mut().cookies.set(&u, &c, volant_core::cookies::now(), true);
                }
            }
            Ok(())
        },
    );
    for (name, tag) in [("forms", "form"), ("images", "img"), ("scripts", "script"), ("links", "a"), ("embeds", "embed"), ("anchors", "a")] {
        getter(i, st, &document, name, move |i, st, id| {
            let found: Vec<NodeId> = {
                let s = st.borrow();
                // (links: <a> and <area> with an href; anchors: <a> with a name.)
                descendants(&s.dom, id)
                    .into_iter()
                    .filter(|&n| match name {
                        "links" => matches!(s.dom.tag(n), Some("a" | "area")) && s.dom.attr(n, "href").is_some(),
                        "anchors" => s.dom.tag(n) == Some("a") && s.dom.attr(n, "name").is_some(),
                        _ => s.dom.tag(n) == Some(tag),
                    })
                    .collect()
            };
            Ok(wrap_list(i, st, found))
        });
    }
    method(i, st, &document, "createElement", |i, st, doc, a| {
        let t = i.to_str(&arg(&a, 0))?;
        if !is_element_local_name(&t) {
            return i.throw("InvalidCharacterError", "not a valid element name");
        }
        // HTML documents lower-case the name; XML ones keep it.
        let ty = st.borrow().documents.get(&owner_doc(&st.borrow(), doc)).cloned();
        let html = ty.as_deref().is_none_or(|t| t == "text/html");
        let t = if html { t.to_ascii_lowercase() } else { t.to_string() };
        let n = new_node(&mut st.borrow_mut().dom, Data::Element { name: t.into(), attrs: Vec::new() });
        // Elements of XML documents (other than XHTML) are in no namespace.
        if !html && ty.as_deref() != Some("application/xhtml+xml") {
            st.borrow_mut().dom.ns.insert(n, (None, None));
        }
        made_by(st, doc, n);
        Ok(wrap(i, st, n))
    });
    method(i, st, &document, "createElementNS", |i, st, doc, a| {
        let namespace = match arg(&a, 0) {
            Value::Null | Value::Undefined => None,
            v => Some(i.to_str(&v)?.to_string()).filter(|n| !n.is_empty()),
        };
        let qname = i.to_str(&arg(&a, 1))?.to_string();
        let (prefix, _local) = match validate_and_extract(namespace.as_deref(), &qname) {
            Ok(x) => x,
            Err((name, msg)) => return i.throw(name, msg),
        };
        let n = new_node(&mut st.borrow_mut().dom, Data::Element { name: qname.into(), attrs: Vec::new() });
        st.borrow_mut().dom.ns.insert(n, (namespace.map(Into::into), prefix.map(Into::into)));
        made_by(st, doc, n);
        Ok(wrap(i, st, n))
    });
    method(i, st, &document, "createTextNode", |i, st, doc, a| {
        let t = i.to_str(&arg(&a, 0))?;
        let n = new_node(&mut st.borrow_mut().dom, Data::Text(t.to_string()));
        made_by(st, doc, n);
        Ok(wrap(i, st, n))
    });
    method(i, st, &document, "createComment", |i, st, doc, a| {
        let t = i.to_str(&arg(&a, 0))?;
        let n = new_node(&mut st.borrow_mut().dom, Data::Comment(t.to_string()));
        made_by(st, doc, n);
        Ok(wrap(i, st, n))
    });
    method(i, st, &document, "createCDATASection", |i, st, doc, a| {
        if a.is_empty() {
            return i.throw("TypeError", "createCDATASection: 1 argument required, but only 0 present.");
        }
        let data = i.to_str(&arg(&a, 0))?;
        if in_html_doc(&st.borrow(), doc) {
            return i.throw("NotSupportedError", "HTML documents can't have CDATA sections");
        }
        if data.contains("]]>") {
            return i.throw("InvalidCharacterError", "a CDATA section can't contain ]]>");
        }
        let n = new_node(&mut st.borrow_mut().dom, Data::CData(data.to_string()));
        made_by(st, doc, n);
        Ok(wrap(i, st, n))
    });
    method(i, st, &document, "createProcessingInstruction", |i, st, doc, a| {
        let target = i.to_str(&arg(&a, 0))?;
        let data = i.to_str(&arg(&a, 1))?;
        if !is_xml_name(&target) || data.contains("?>") {
            return i.throw("InvalidCharacterError", "not a valid processing instruction");
        }
        let n = new_node(&mut st.borrow_mut().dom, Data::Pi { target: target.to_string().into(), data: data.to_string() });
        made_by(st, doc, n);
        Ok(wrap(i, st, n))
    });
    getter(i, st, &document, "doctype", |i, st, id| {
        let found = st.borrow().dom.children(id).iter().copied().find(|&c| matches!(st.borrow().dom.nodes[c as usize].data, Data::Doctype { .. }));
        Ok(wrap_opt(i, st, found))
    });
    {
        let st2 = st.clone();
        let f = i.native(move |i, _t, a| {
            let name = i.to_str(&arg(&a, 0))?;
            if !is_doctype_name(&name) {
                return i.throw("InvalidCharacterError", "not a valid doctype name");
            }
            let public_id = i.to_str(&arg(&a, 1))?.to_string();
            let system_id = i.to_str(&arg(&a, 2))?.to_string();
            let n = new_node(&mut st2.borrow_mut().dom, Data::Doctype { name: name.to_string().into(), public_id, system_id });
            // Made by the document whose DOMImplementation was asked.
            if let Some(doc) = node_of(&arg(&a, 3)) {
                made_by(&st2, doc, n);
            }
            Ok(wrap(i, &st2, n))
        });
        i.realms[0].0.borrow_mut().set_own("__createDocumentType", f);
    }
    method(i, st, &document, "createDocumentFragment", |i, st, doc, _a| {
        let n = new_node(&mut st.borrow_mut().dom, Data::Element { name: FRAGMENT.into(), attrs: Vec::new() });
        made_by(st, doc, n);
        Ok(wrap(i, st, n))
    });
    method(i, st, &document, "createEvent", |i, st, _id, a| {
        if a.is_empty() {
            return i.throw("TypeError", "createEvent: 1 argument required, but only 0 present.");
        }
        let f = i.realms[0].0.borrow().get_own("__createEvent").cloned();
        match f {
            Some(Slot::Data(f)) if Interp::is_callable(&f) => i.call(&f, Value::Undefined, vec![arg(&a, 0)]),
            _ => Ok(make_event(i, st, "", false, false)),
        }
    });
    method(i, st, &document, "importNode", |i, st, doc, a| {
        let Some(n) = node_of(&arg(&a, 0)) else { return i.throw("TypeError", "the argument is not a Node") };
        if matches!(st.borrow().dom.nodes[n as usize].data, Data::Document) {
            return i.throw("NotSupportedError", "a document can't be imported");
        }
        let c = clone_node(&mut st.borrow_mut().dom, n, Interp::truthy(&arg(&a, 1)));
        adopt(st, doc, c);
        Ok(wrap(i, st, c))
    });
    method(i, st, &document, "adoptNode", |i, st, doc, a| {
        let Some(n) = node_of(&arg(&a, 0)) else { return i.throw("TypeError", "the argument is not a Node") };
        if matches!(st.borrow().dom.nodes[n as usize].data, Data::Document) {
            return i.throw("NotSupportedError", "a document can't be adopted");
        }
        detach(&mut st.borrow_mut().dom, n);
        adopt(st, doc, n);
        Ok(arg(&a, 0))
    });
    method(i, st, &document, "hasFocus", |_i, _st, _id, _a| Ok(Value::Bool(true)));
    method(i, st, &document, "write", |i, st, _id, a| {
        let mut h = String::new();
        for v in &a {
            h.push_str(&i.to_str(v)?);
        }
        let parsed = html::parse_fragment(&h, "body", None);
        let mut s = st.borrow_mut();
        let frag = import(&mut s.dom, &parsed);
        // After the running script, or at the end of the body.
        match s.current_script {
            Some(sc) => adjacent(&mut s.dom, sc, "afterend", frag),
            None => {
                let body = s.dom.find("body").unwrap_or(ROOT);
                let _ = insert(&mut s.dom, body, frag, None);
            }
        }
        s.generation += 1;
        Ok(Value::Undefined)
    });
    method(i, st, &document, "writeln", |i, _st, _id, a| {
        let doc = i.get(&Value::Obj(i.realms[0].0.clone()), "document")?;
        let w = i.get(&doc, "write")?;
        let mut a = a;
        a.push(str_val("\n"));
        i.call(&w, doc, a)
    });
    method(i, st, &document, "open", |_i, _st, _id, _a| Ok(Value::Undefined));
    method(i, st, &document, "close", |_i, _st, _id, _a| Ok(Value::Undefined));
    method(i, st, &document, "getSelection", |i, _st, _id, _a| {
        let g = Value::Obj(i.realms[0].0.clone());
        let f = i.get(&g, "getSelection")?;
        i.call(&f, g, vec![])
    });
    accessor(i, st, &document, "readyState", |_i, st, _id| {
        let s = st.borrow();
        Ok(str_val(match s.ready {
            0 => "loading",
            1 => "interactive",
            2 => "complete",
            _ if s.current_script.is_some() => "loading",
            _ => "complete",
        }))
    }, |_i, _st, _id, _v| Ok(()));

    // ---------------------------------------------------------- window
    let doc = wrap(i, st, ROOT);
    let g = Value::Obj(i.realms[0].0.clone());
    i.set(&g, "document", doc).ok();
    let hook = |i: &mut Interp, name: &str, f: Value| {
        i.realms[0].0.borrow_mut().set_slot(name, Slot::Data(f));
    };
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __fetch(method, url, body, headers, credentials, mode), waiting for the whole answer:
        // [status, content type, text, final URL, headers, bytes] or null
        let w = net::wanted(i, &st2, &a)?;
        let (host, page) = {
            let s = st2.borrow();
            (s.host.clone(), s.url.clone())
        };
        let r = match i.waiting(|| cors_fetch(&*host, &page, &w.method, &w.url, w.headers, w.body.as_deref(), &w.credentials, &w.mode)) {
            Ok(r) => r,
            Err(why) => {
                i.output.push(why);
                return Ok(Value::Null);
            }
        };
        let text = String::from_utf8_lossy(&r.body).into_owned();
        let head = net::raw_headers(&r);
        let final_url = if r.url.is_empty() { w.url } else { r.url };
        // Pictures, fonts and other binary bodies keep their bytes too (for blob() and arrayBuffer()).
        let ct = r.content_type.to_ascii_lowercase();
        let textual = ct.starts_with("text/") || ["json", "xml", "javascript", "ecmascript", "x-www-form-urlencoded"].iter().any(|t| ct.contains(t));
        let bytes = if !textual || std::str::from_utf8(&r.body).is_err() { volant_js::typed::new_buffer(i, r.body) } else { Value::Null };
        Ok(i.array(vec![Value::Num(r.status as f64), str_val(&r.content_type), str_val(&text), str_val(&final_url), str_val(&head), bytes]))
    });
    hook(i, "__fetch", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        let q = i.to_str(&arg(&a, 0))?;
        let env = st2.borrow().env;
        Ok(Value::Bool(css::media_applies(&q, &env)))
    });
    hook(i, "__media", f);
    let f = i.native(move |i, _t, a| {
        // __measure(text, font): a canvas's measureText as [width, ascent, descent, size]
        let text = i.to_str(&arg(&a, 0))?.to_string();
        let spec = i.to_str(&arg(&a, 1))?.to_string();
        let font = crate::canvas::parse_font(&spec).unwrap_or(crate::Font { family: style::Family::Sans, size: 10.0, weight: 400, italic: false });
        let (w, asc, desc) = crate::canvas::text_metrics(&text, &font);
        let v = [w, asc, desc, font.size];
        Ok(i.array(v.iter().map(|n| Value::Num(*n as f64)).collect()))
    });
    hook(i, "__measure", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __cv(canvas, queue): runs a 2D context's queued commands; returns what the last asked for
        let Some(node) = node_of(&arg(&a, 0)) else { return Ok(Value::Undefined) };
        let q = match arg(&a, 1) {
            Value::Obj(o) => match &o.borrow().kind {
                Kind::Array(v) => v.clone(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        canvas_run::run(i, &st2, node, &q)
    });
    hook(i, "__cv", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __cvcolor(css, canvas): the colour as canvases give it back, or null if it isn't one
        // (currentcolor is the canvas element's colour, black when it has none)
        let s = i.to_str(&arg(&a, 0))?.to_string();
        if s.trim().eq_ignore_ascii_case("currentcolor") {
            let c = node_of(&arg(&a, 1)).filter(|&n| connected(&st2.borrow().dom, n)).and_then(|n| style::parse_color(&computed(&st2, n, "color")));
            return Ok(str_val(&crate::canvas::serialize_color(c.unwrap_or(style::Color::BLACK))));
        }
        Ok(style::parse_color(&s).map(|c| str_val(&crate::canvas::serialize_color(c))).unwrap_or(Value::Null))
    });
    hook(i, "__cvcolor", f);
    let f = i.native(move |i, _t, a| {
        // __cvfont(css): whether a canvas can use this font shorthand
        let s = i.to_str(&arg(&a, 0))?.to_string();
        Ok(Value::Bool(crate::canvas::parse_font(&s).is_some()))
    });
    hook(i, "__cvfont", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, _a| {
        // __fontfaces(): loads the document's @font-face files Canard can read; how many it has
        let (sheets, url) = {
            let s = st2.borrow();
            (crate::style_sheets(&s.dom), s.url.clone())
        };
        let mut n = 0;
        for f in sheets.iter().flat_map(|css| css::font_faces(css)) {
            n += i.waiting(|| load_font(&st2, &f.family, f.weight, f.italic, &f.sources, &url)) as u32;
        }
        Ok(Value::Num(n as f64))
    });
    hook(i, "__fontfaces", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __fontload(family, src, weightLo, weightHi, italic): a FontFace's `src` (url()s), or its bytes
        let family = i.to_str(&arg(&a, 0))?.to_string();
        let weight = (i.to_number(&arg(&a, 2))? as u16, i.to_number(&arg(&a, 3))? as u16);
        let italic = Interp::truthy(&arg(&a, 4));
        let src = arg(&a, 1);
        if let Some(bytes) = volant_js::typed::bytes_of(&src) {
            return Ok(Value::Bool(crate::fonts::add_file(&family, weight, italic, &bytes)));
        }
        let src = i.to_str(&src)?.to_string();
        let sources = css::font_faces(&format!("@font-face {{ font-family: x; src: {src} }}")).into_iter().next().map(|f| f.sources).unwrap_or_default();
        let url = st2.borrow().url.clone();
        Ok(Value::Bool(i.waiting(|| load_font(&st2, &family, weight, italic, &sources, &url))))
    });
    hook(i, "__fontload", f);
    // A blob: URL's text, for scripts and modules at it; without one, it's gone.
    let s = st.clone();
    let f = i.native(move |i, _t, a| {
        let url = i.to_str(&arg(&a, 0))?.to_string();
        let text = match arg(&a, 1) {
            Value::Str(t) => Some(t.to_string()),
            _ => None,
        };
        let loader = s.borrow().loader.clone();
        match text {
            Some(t) => loader.blobs.borrow_mut().insert(url, t),
            None => loader.blobs.borrow_mut().remove(&url),
        };
        Ok(Value::Undefined)
    });
    hook(i, "__blobscript", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __picture(bytes, type): decodes a picture's bytes to [width, height, straight RGBA], or null
        let Some(bytes) = volant_js::typed::bytes_of(&arg(&a, 0)) else { return Ok(Value::Null) };
        let mime = i.to_str(&arg(&a, 1))?.to_string();
        Ok(match canvas_run::decode_picture(&st2, &bytes, &mime) {
            Some(img) => {
                let (w, h) = (img.width, img.height);
                let straight = img.straight();
                let data = volant_js::typed::new_clamped(i, straight);
                i.array(vec![Value::Num(w as f64), Value::Num(h as f64), data])
            }
            None => Value::Null,
        })
    });
    hook(i, "__picture", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __img(img): fetches and decodes an image's picture: [width, height], or null if it can't be shown
        let Some(node) = node_of(&arg(&a, 0)) else { return Ok(Value::Null) };
        let src = st2.borrow().dom.attr(node, "src").map(|s| s.to_string());
        let Some(src) = src.filter(|s| !s.trim().is_empty()) else { return Ok(Value::Null) };
        Ok(match i.waiting(|| canvas_run::picture(&st2, &src)) {
            Some(img) => i.array(vec![Value::Num(img.width as f64), Value::Num(img.height as f64)]),
            None => Value::Null,
        })
    });
    hook(i, "__img", f);
    let st2 = st.clone();
    let f = i.native(move |_i, _t, a| {
        // __watchDom(): the page has live ranges; __watchDom(node, ±1): an
        // observer starts or stops watching node. Tree changes are recorded
        // only while something listens.
        let mut s = st2.borrow_mut();
        match node_of(&arg(&a, 0)) {
            None => s.ranges_live = true,
            Some(n) => {
                let d = match arg(&a, 1) {
                    Value::Num(d) => d as i64,
                    _ => 1,
                };
                let e = s.watched.entry(n).or_insert(0);
                *e = (*e as i64 + d).max(0) as u32;
                if *e == 0 {
                    s.watched.remove(&n);
                }
            }
        }
        if s.ranges_live || s.ce_active || !s.watched.is_empty() {
            if s.dom.log.is_none() {
                s.dom.log = Some(Vec::new());
            }
        } else {
            s.dom.log = None;
        }
        Ok(Value::Undefined)
    });
    hook(i, "__watchDom", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __hyphened(node): node and the elements under it (and in shadow trees)
        // whose names have a hyphen (custom element candidates), in tree order.
        let Some(n) = node_of(&arg(&a, 0)) else { return Ok(i.array(Vec::new())) };
        let found: Vec<NodeId> = {
            // (In shadow-including order: an element, its shadow tree, its children.)
            let s = st2.borrow();
            let mut out = Vec::new();
            let mut stack = vec![n];
            while let Some(m) = stack.pop() {
                if s.dom.tag(m).is_some_and(|t| t.contains('-')) {
                    out.push(m);
                }
                stack.extend(s.dom.children(m).iter().rev());
                if let Some(&r) = s.dom.shadow.roots.get(&m) {
                    stack.extend(s.dom.children(r).iter().rev());
                }
            }
            out
        };
        let list = found.into_iter().map(|m| wrap(i, &st2, m)).collect();
        Ok(i.array(list))
    });
    hook(i, "__hyphened", f);
    let st2 = st.clone();
    let f = i.native(move |_i, _t, _a| {
        // __ceWatch(): custom elements are defined; start recording tree changes.
        let mut s = st2.borrow_mut();
        s.ce_active = true;
        if s.dom.log.is_none() {
            s.dom.log = Some(Vec::new());
        }
        Ok(Value::Undefined)
    });
    hook(i, "__ceWatch", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __setAdopted(shadowRoot, texts): its adopted sheets, as they stand.
        let Some(n) = node_of(&arg(&a, 0)) else { return Ok(Value::Undefined) };
        let list = arg(&a, 1);
        let len = i.get(&list, "length")?;
        let len = i.to_number(&len)? as usize;
        let mut texts = Vec::with_capacity(len);
        for k in 0..len {
            let v = i.get(&list, &k.to_string())?;
            texts.push(i.to_str(&v)?.to_string());
        }
        let mut s = st2.borrow_mut();
        s.adopted.insert(n, texts);
        s.generation += 1;
        Ok(Value::Undefined)
    });
    hook(i, "__setAdopted", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __prefetch(...urls): starts the page's files on their way, side by side
        let mut urls = Vec::new();
        let (base, page, host) = {
            let s = st2.borrow();
            (s.base(), s.url.clone(), s.host.clone())
        };
        for v in &a {
            let u = resolve_url(&base, i.to_str(v)?.trim());
            if (u.starts_with("http://") || u.starts_with("https://")) && !st2.borrow().pictures.contains_key(&u) {
                urls.push(u);
            }
        }
        if !urls.is_empty() {
            host.prefetch(urls, &page, Dest::Image);
        }
        Ok(Value::Undefined)
    });
    hook(i, "__prefetch", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        let u = i.to_str(&arg(&a, 0))?;
        let base = match arg(&a, 1) {
            Value::Undefined => st2.borrow().base(),
            b => i.to_str(&b)?.to_string(),
        };
        Ok(str_val(&resolve_url(&base, &u)))
    });
    hook(i, "__resolve", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __pageScroll(): how far down the page is; __pageScroll(y): scrolls it there
        if let Some(y) = a.first() {
            let y = i.to_number(y)?;
            scroll_page(i, &st2, y);
        }
        Ok(Value::Num(st2.borrow().page_y as f64))
    });
    hook(i, "__pageScroll", f);
    let st2 = st.clone();
    let f = i.native(move |_i, _t, _a| Ok(Value::Num(st2.borrow().env.height as f64)));
    hook(i, "__height", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __box(element): [x, y, width, height] on the screen, then its content box's place in it
        // and size [left, top, width, height]; null if it isn't laid out
        let Some(id) = node_of(&arg(&a, 0)) else { return Ok(Value::Null) };
        flush(i, &st2);
        let g = geometry(&st2);
        let (at, view_h) = page_view(&st2);
        let Some([x, y, w, h]) = g.on_screen(id, at, view_h) else { return Ok(Value::Null) };
        let side = |p: &str| computed(&st2, id, p).trim_end_matches("px").parse::<f32>().unwrap_or(0.0);
        let edge = |s: &str| side(&format!("border-{s}-width")) + side(&format!("padding-{s}"));
        let (l, t) = (edge("left"), edge("top"));
        let (cw, ch) = ((w - l - edge("right")).max(0.0), (h - t - edge("bottom")).max(0.0));
        Ok(i.array([x, y, w, h, side("padding-left"), side("padding-top"), cw, ch].iter().map(|v| Value::Num(*v as f64)).collect()))
    });
    hook(i, "__box", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __at(x, y): the innermost element at a point of the window, or null
        let (x, y) = (i.to_number(&arg(&a, 0))? as f32, i.to_number(&arg(&a, 1))? as f32);
        flush(i, &st2);
        let g = geometry(&st2);
        let (at, view_h) = page_view(&st2);
        let hit = g.page.hit_scrolled(x, y + at, at, view_h).and_then(|n| g.map.get(n as usize).copied());
        let mut n = match hit {
            Some(n) => n,
            None => return Ok(Value::Null),
        };
        // (Text belongs to the element it's in.)
        while !is_element(&st2.borrow().dom, n) {
            let p = st2.borrow().dom.parent(n);
            if p == n {
                return Ok(Value::Null);
            }
            n = p;
        }
        Ok(wrap(i, &st2, n))
    });
    hook(i, "__at", f);
    let f = i.native(move |i, _t, a| {
        let u = i.to_str(&arg(&a, 0))?;
        Ok(str_val(&origin_of(&u)))
    });
    hook(i, "__origin", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        let u = i.to_str(&arg(&a, 0))?;
        let mut s = st2.borrow_mut();
        let abs = resolve_url(&s.url, &u);
        let same_doc = abs.split('#').next() == s.url.split('#').next() && abs.contains('#');
        if same_doc {
            s.url = abs;
            s.generation += 1;
            s.scroll_to_anchor = true;
        } else {
            s.navigate = Some(Navigation::get(abs));
        }
        Ok(Value::Undefined)
    });
    hook(i, "__navigate", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __setURL(url): history.pushState / replaceState
        if let Value::Str(u) = arg(&a, 0) {
            let mut s = st2.borrow_mut();
            s.url = resolve_url(&s.url, &u);
        }
        let _ = i;
        Ok(str_val(&st2.borrow().url))
    });
    hook(i, "__setURL", f);
    let st2 = st.clone();
    let f = i.native(move |_i, _t, _a| Ok(str_val(&st2.borrow().url)));
    hook(i, "__url", f);
    let st2 = st.clone();
    let f = i.native(move |_i, _t, _a| Ok(Value::Num(st2.borrow().env.width as f64)));
    hook(i, "__width", f);
    let st2 = st.clone();
    let f = i.native(move |_i, _t, _a| Ok(Value::Bool(st2.borrow().env.dark)));
    hook(i, "__dark", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __computed(el, prop): a computed value, from the engine's own cascade.
        let Some(id) = node_of(&arg(&a, 0)) else { return Ok(str_val("")) };
        let prop = i.to_str(&arg(&a, 1))?.to_string();
        flush(i, &st2);
        Ok(str_val(&computed(&st2, id, &prop)))
    });
    hook(i, "__computed", f);
    let f = i.native(move |i, _t, _a| {
        let names: Vec<Value> = COMPUTED_PROPS.iter().map(|p| str_val(p)).collect();
        Ok(i.array(names))
    });
    hook(i, "__computedNames", f);

    // Members are defined once, on Element's and Node's prototypes; each
    // interface's prototype also holds its own (the same functions), so code that
    // reads or wraps `HTMLScriptElement.prototype.src` and the like finds them.
    let own = |from: &[&Obj], to: &Obj, names: &[&str]| {
        for n in names {
            let slot = from.iter().find_map(|o| o.borrow().get_own(n).cloned());
            if let Some(slot) = slot {
                to.borrow_mut().set_slot(n, slot);
            }
        }
    };
    own(&[&element], &html_element, HTML_ELEMENT_MEMBERS);
    for (name, members) in INTERFACE_MEMBERS {
        let proto = ifaces.iter().find(|(n, _)| n == name).map(|(_, p)| p.clone());
        if let Some(p) = proto {
            // HTMLElement's members shadow Element's, except template's own `content`.
            if *name == "HTMLTemplateElement" {
                own(&[&element, &html_element], &p, members);
            } else {
                own(&[&html_element, &element], &p, members);
            }
        }
    }
    own(&[&node, &element], &document, DOCUMENT_MEMBERS);
    own(&[&node], &element, ELEMENT_MIXIN_MEMBERS);
}

/// What Element's prototype holds itself (the ParentNode and ChildNode members) rather than inheriting from Node.
const ELEMENT_MIXIN_MEMBERS: &[&str] = &[
    "after", "before", "remove", "replaceWith", "append", "prepend", "replaceChildren", "querySelector", "querySelectorAll", "children", "firstElementChild",
    "lastElementChild", "childElementCount", "nextElementSibling", "previousElementSibling", "getElementsByTagName", "getElementsByClassName", "closest", "matches",
];

/// Element interfaces: (name, tags, what it extends: "html", "media", "svg", "svg-graphics").
const ELEMENT_INTERFACES: &[(&str, &[&str], &str)] = &[
    ("HTMLDivElement", &["div"], "html"), ("HTMLSpanElement", &["span"], "html"), ("HTMLAnchorElement", &["a"], "html"), ("HTMLImageElement", &["img"], "html"),
    ("HTMLInputElement", &["input"], "html"), ("HTMLButtonElement", &["button"], "html"), ("HTMLFormElement", &["form"], "html"), ("HTMLSelectElement", &["select"], "html"),
    ("HTMLOptionElement", &["option"], "html"), ("HTMLOptGroupElement", &["optgroup"], "html"), ("HTMLTextAreaElement", &["textarea"], "html"), ("HTMLCanvasElement", &["canvas"], "html"),
    ("HTMLIFrameElement", &["iframe"], "html"), ("HTMLScriptElement", &["script"], "html"), ("HTMLStyleElement", &["style"], "html"), ("HTMLLinkElement", &["link"], "html"),
    ("HTMLMetaElement", &["meta"], "html"), ("HTMLBodyElement", &["body"], "html"), ("HTMLHeadElement", &["head"], "html"), ("HTMLHtmlElement", &["html"], "html"),
    ("HTMLParagraphElement", &["p"], "html"), ("HTMLHeadingElement", &["h1", "h2", "h3", "h4", "h5", "h6"], "html"), ("HTMLUListElement", &["ul"], "html"),
    ("HTMLOListElement", &["ol"], "html"), ("HTMLLIElement", &["li"], "html"), ("HTMLDListElement", &["dl"], "html"), ("HTMLTableElement", &["table"], "html"),
    ("HTMLTableSectionElement", &["thead", "tbody", "tfoot"], "html"), ("HTMLTableRowElement", &["tr"], "html"), ("HTMLTableCellElement", &["td", "th"], "html"),
    ("HTMLTableCaptionElement", &["caption"], "html"), ("HTMLTableColElement", &["col", "colgroup"], "html"), ("HTMLVideoElement", &["video"], "media"),
    ("HTMLAudioElement", &["audio"], "media"), ("HTMLTemplateElement", &["template"], "html"), ("HTMLLabelElement", &["label"], "html"),
    ("HTMLDetailsElement", &["details"], "html"), ("HTMLDialogElement", &["dialog"], "html"), ("HTMLPictureElement", &["picture"], "html"),
    ("HTMLSourceElement", &["source"], "html"), ("HTMLTrackElement", &["track"], "html"), ("HTMLBRElement", &["br"], "html"), ("HTMLHRElement", &["hr"], "html"),
    ("HTMLPreElement", &["pre", "listing", "xmp"], "html"), ("HTMLSlotElement", &["slot"], "html"), ("HTMLObjectElement", &["object"], "html"),
    ("HTMLEmbedElement", &["embed"], "html"), ("HTMLFieldSetElement", &["fieldset"], "html"), ("HTMLLegendElement", &["legend"], "html"),
    ("HTMLProgressElement", &["progress"], "html"), ("HTMLMeterElement", &["meter"], "html"), ("HTMLOutputElement", &["output"], "html"),
    ("HTMLTimeElement", &["time"], "html"), ("HTMLDataElement", &["data"], "html"), ("HTMLDataListElement", &["datalist"], "html"), ("HTMLMapElement", &["map"], "html"),
    ("HTMLAreaElement", &["area"], "html"), ("HTMLBaseElement", &["base"], "html"), ("HTMLTitleElement", &["title"], "html"),
    ("HTMLQuoteElement", &["blockquote", "q"], "html"), ("HTMLModElement", &["ins", "del"], "html"), ("HTMLMenuElement", &["menu"], "html"),
    ("HTMLFontElement", &["font"], "html"), ("HTMLParamElement", &["param"], "html"), ("HTMLDirectoryElement", &["dir"], "html"),
    ("HTMLFrameElement", &["frame"], "html"), ("HTMLFrameSetElement", &["frameset"], "html"), ("HTMLMarqueeElement", &["marquee"], "html"),
    ("HTMLFormControlsCollection-unused", &[], "html"), ("HTMLNoScriptElement-unused", &[], "html"),
    ("SVGSVGElement", &["svg"], "svg-graphics"), ("SVGPathElement", &["path"], "svg-graphics"), ("SVGGElement", &["g"], "svg-graphics"),
    ("SVGCircleElement", &["circle"], "svg-graphics"), ("SVGRectElement", &["rect"], "svg-graphics"), ("SVGUseElement", &["use"], "svg-graphics"),
    ("SVGLineElement", &["line"], "svg-graphics"), ("SVGPolygonElement", &["polygon"], "svg-graphics"), ("SVGPolylineElement", &["polyline"], "svg-graphics"),
    ("SVGEllipseElement", &["ellipse"], "svg-graphics"), ("SVGTextElement", &["text"], "svg-graphics"), ("SVGImageElement", &["image"], "svg-graphics"),
    ("SVGSymbolElement", &["symbol"], "svg"), ("SVGDefsElement", &["defs"], "svg-graphics"), ("SVGStopElement", &["stop"], "svg"),
    ("SVGLinearGradientElement", &["lineargradient", "linearGradient"], "svg"), ("SVGRadialGradientElement", &["radialgradient", "radialGradient"], "svg"),
    ("SVGClipPathElement", &["clippath", "clipPath"], "svg"), ("SVGMaskElement", &["mask"], "svg"), ("SVGTitleElement", &["title-svg-unused"], "svg"),
    ("SVGAElement", &["a"], "svg-graphics"), ("SVGTSpanElement", &["tspan"], "svg-graphics"), ("SVGTextPathElement", &["textpath", "textPath"], "svg-graphics"),
    ("SVGForeignObjectElement", &["foreignobject", "foreignObject"], "svg-graphics"), ("SVGSwitchElement", &["switch"], "svg-graphics"),
    ("SVGFilterElement", &["filter"], "svg"), ("SVGMarkerElement", &["marker"], "svg"), ("SVGPatternElement", &["pattern"], "svg"),
    ("SVGAnimateElement", &["animate"], "svg"), ("SVGAnimateMotionElement", &["animatemotion", "animateMotion"], "svg"),
    ("SVGAnimateTransformElement", &["animatetransform", "animateTransform"], "svg"), ("SVGSetElement", &["set"], "svg"), ("SVGMPathElement", &["mpath"], "svg"),
    ("SVGStyleElement", &["style"], "svg"), ("SVGScriptElement", &["script"], "svg"), ("SVGDescElement", &["desc"], "svg"),
    ("SVGMetadataElement", &["metadata"], "svg"), ("SVGViewElement", &["view"], "svg"),
];

/// HTML elements whose interface is HTMLElement itself.
const HTML_PLAIN: &[&str] = &[
    "abbr", "acronym", "address", "article", "aside", "b", "basefont", "bdi", "bdo", "big", "center", "cite", "code", "dd", "dfn", "dt", "em", "figcaption",
    "figure", "footer", "header", "hgroup", "i", "kbd", "main", "mark", "nav", "nobr", "noembed", "noframes", "noscript", "plaintext", "rb", "rp", "rt", "rtc",
    "ruby", "s", "samp", "search", "section", "small", "strike", "sub", "summary", "sup", "tt", "u", "var", "wbr",
];

/// Events with an `on…` property on HTMLElement's prototype.
const EVENT_HANDLERS: &[&str] = &[
    "abort", "blur", "cancel", "change", "click", "close", "contextmenu", "dblclick", "drag", "dragend", "dragenter", "dragleave", "dragover", "dragstart", "drop",
    "error", "focus", "focusin", "focusout", "input", "invalid", "keydown", "keypress", "keyup", "load", "mousedown", "mouseenter", "mouseleave", "mousemove",
    "mouseout", "mouseover", "mouseup", "pointerdown", "pointermove", "pointerup", "pointercancel", "pointerover", "pointerout", "pointerenter", "pointerleave",
    "reset", "resize", "scroll", "select", "submit", "toggle", "wheel", "animationend", "transitionend",
    "loadstart", "loadeddata", "loadedmetadata", "canplay", "play", "pause", "ended", "timeupdate", "volumechange", "beforeinput", "copy", "cut", "paste",
    "animationcancel", "animationiteration", "animationstart", "transitioncancel", "transitionrun", "transitionstart", "webkitanimationend",
    "webkitanimationiteration", "webkitanimationstart", "webkittransitionend", "auxclick", "beforematch", "beforetoggle", "canplaythrough", "command", "cuechange",
    "durationchange", "emptied", "formdata", "fullscreenchange", "fullscreenerror", "gotpointercapture", "lostpointercapture", "mousewheel", "playing", "progress",
    "ratechange", "scrollend", "securitypolicyviolation", "seeked", "seeking", "selectionchange", "selectstart", "slotchange", "stalled", "suspend", "waiting",
];

/// Events with an `on…` property on Document's prototype alone.
const DOCUMENT_HANDLERS: &[&str] = &["readystatechange", "visibilitychange", "pointerlockchange", "pointerlockerror", "freeze", "resume"];

/// Whether `v` inherits from the window's `iface`.prototype.
fn is_a(i: &Interp, v: &Value, iface: &str) -> bool {
    let proto = match i.realms[0].0.borrow().get_own(iface) {
        Some(Slot::Data(Value::Obj(c))) => match c.borrow().get_own("prototype") {
            Some(Slot::Data(Value::Obj(p))) => p.clone(),
            _ => return false,
        },
        _ => return false,
    };
    let Value::Obj(o) = v else { return false };
    let mut at = o.borrow().proto().clone();
    while let Some(p) = at {
        if Rc::ptr_eq(&p, &proto) {
            return true;
        }
        at = p.borrow().proto().clone();
    }
    false
}

/// HTML's rules for parsing integers: leading ASCII whitespace, a sign, then
/// digits (anything after them is ignored); None without digits.
fn html_integer(v: &str) -> Option<i64> {
    let v = v.trim_start_matches(['\t', '\n', '\x0c', '\r', ' ']);
    let (neg, v) = match v.as_bytes().first() {
        Some(b'-') => (true, &v[1..]),
        Some(b'+') => (false, &v[1..]),
        _ => (false, v),
    };
    let digits = v.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    // Saturates: anything that long is out of every range asked about.
    let n = v[..digits].parse::<i64>().unwrap_or(i64::MAX);
    Some(if neg { -n } else { n })
}

/// What HTMLElement's prototype holds itself.
const HTML_ELEMENT_MEMBERS: &[&str] = &[
    "title", "lang", "dir", "hidden", "inert", "accessKey", "draggable", "spellcheck", "autocapitalize", "innerText", "outerText", "translate", "click", "focus",
    "blur", "style", "dataset", "tabIndex", "offsetParent", "offsetTop", "offsetLeft", "offsetWidth", "offsetHeight", "contentEditable", "isContentEditable",
    "enterKeyHint", "inputMode", "nonce", "popover", "showPopover", "hidePopover", "togglePopover", "attachInternals",
];

/// What each interface's prototype holds itself (those Volant has).
const INTERFACE_MEMBERS: &[(&str, &[&str])] = &[
    ("HTMLScriptElement", &["src", "type", "noModule", "async", "defer", "crossOrigin", "text", "integrity", "charset", "referrerPolicy"]),
    ("HTMLImageElement", &["alt", "src", "srcset", "sizes", "crossOrigin", "useMap", "isMap", "width", "height", "naturalWidth", "naturalHeight", "complete", "currentSrc", "referrerPolicy", "decoding", "loading", "decode"]),
    ("HTMLIFrameElement", &["src", "srcdoc", "name", "sandbox", "allow", "allowFullscreen", "width", "height", "referrerPolicy", "loading", "contentDocument", "contentWindow"]),
    ("HTMLAnchorElement", &["target", "download", "ping", "rel", "relList", "hreflang", "type", "text", "referrerPolicy", "href", "origin", "protocol", "username", "password", "host", "hostname", "port", "pathname", "search", "hash"]),
    ("HTMLAreaElement", &["alt", "coords", "shape", "target", "download", "rel", "href"]),
    ("HTMLLinkElement", &["href", "crossOrigin", "rel", "as", "relList", "media", "integrity", "hreflang", "type", "sizes", "referrerPolicy", "disabled", "sheet"]),
    ("HTMLInputElement", &["accept", "alt", "autocomplete", "defaultChecked", "checked", "dirName", "disabled", "form", "files", "formAction", "height", "indeterminate", "list", "max", "maxLength", "min", "minLength", "multiple", "name", "pattern", "placeholder", "readOnly", "required", "size", "src", "step", "type", "defaultValue", "value", "valueAsDate", "valueAsNumber", "width", "select", "setSelectionRange", "selectionStart", "selectionEnd", "setRangeText", "checkValidity", "reportValidity", "setCustomValidity", "validity", "validationMessage", "willValidate", "labels", "stepUp", "stepDown", "showPicker"]),
    ("HTMLTextAreaElement", &["autocomplete", "cols", "rows", "defaultValue", "value", "name", "placeholder", "readOnly", "required", "disabled", "maxLength", "minLength", "wrap", "form", "select", "selectionStart", "selectionEnd", "setSelectionRange", "setRangeText", "textLength", "checkValidity", "reportValidity", "setCustomValidity", "validity", "labels"]),
    ("HTMLSelectElement", &["autocomplete", "disabled", "form", "multiple", "name", "required", "size", "type", "options", "length", "item", "namedItem", "add", "remove", "selectedOptions", "selectedIndex", "value", "checkValidity", "reportValidity", "setCustomValidity", "validity", "labels"]),
    ("HTMLOptionElement", &["disabled", "form", "label", "defaultSelected", "selected", "value", "text", "index"]),
    ("HTMLButtonElement", &["disabled", "form", "formAction", "name", "type", "value", "checkValidity", "reportValidity", "setCustomValidity", "validity", "labels"]),
    ("HTMLFormElement", &["acceptCharset", "action", "autocomplete", "enctype", "encoding", "method", "name", "noValidate", "target", "rel", "elements", "length", "submit", "requestSubmit", "reset", "checkValidity", "reportValidity"]),
    ("HTMLCanvasElement", &["width", "height", "getContext", "toDataURL", "toBlob"]),
    ("HTMLMediaElement", &["src", "currentSrc", "crossOrigin", "preload", "autoplay", "loop", "controls", "muted", "defaultMuted", "volume", "paused", "play", "pause", "load", "currentTime", "duration", "ended", "readyState", "networkState", "canPlayType"]),
    ("HTMLVideoElement", &["width", "height", "poster", "videoWidth", "videoHeight", "playsInline"]),
    ("HTMLStyleElement", &["media", "type", "disabled", "sheet"]),
    ("HTMLMetaElement", &["name", "content", "httpEquiv", "media"]),
    ("HTMLTemplateElement", &["content"]),
    ("HTMLDetailsElement", &["open", "name"]),
    ("HTMLDialogElement", &["open", "returnValue", "show", "showModal", "close"]),
    ("HTMLLabelElement", &["htmlFor", "control", "form"]),
    ("HTMLBaseElement", &["href", "target"]),
    ("HTMLSourceElement", &["src", "srcset", "sizes", "media", "type"]),
    ("HTMLTableCellElement", &["colSpan", "rowSpan", "headers", "cellIndex"]),
    ("HTMLTableRowElement", &["cells", "rowIndex", "insertCell", "deleteCell"]),
    ("HTMLTableElement", &["caption", "tHead", "tFoot", "tBodies", "rows", "insertRow", "deleteRow", "createTHead"]),
    ("HTMLOListElement", &["start", "reversed", "type"]),
    ("HTMLLIElement", &["value"]),
    ("HTMLProgressElement", &["value", "max", "position", "labels"]),
    ("HTMLOutputElement", &["value", "name", "form"]),
    ("HTMLTimeElement", &["dateTime"]),
    ("HTMLSlotElement", &["name", "assignedNodes", "assignedElements"]),
    ("HTMLObjectElement", &["data", "type", "name", "width", "height"]),
    ("HTMLEmbedElement", &["src", "type", "width", "height"]),
    ("HTMLTitleElement", &["text"]),
    ("HTMLQuoteElement", &["cite"]),
];

/// What Document's prototype holds itself rather than inheriting from Node.
const DOCUMENT_MEMBERS: &[&str] = &[
    "append", "prepend", "replaceChildren", "querySelector", "querySelectorAll", "getElementsByTagName", "getElementsByTagNameNS", "getElementsByClassName",
    "getElementsByName", "getElementById", "children", "firstElementChild", "lastElementChild", "childElementCount", "createElement", "createElementNS", "createTextNode",
    "createComment", "createDocumentFragment", "createEvent", "importNode", "adoptNode",
];

/// An element's sizes for scripts: offsetWidth, offsetHeight, clientWidth,
/// clientHeight, scrollWidth, scrollHeight.
fn box_sizes(i: &mut Interp, st: &S, id: NodeId) -> [f32; 6] {
    flush(i, st);
    let g = geometry(st);
    let root = st.borrow().dom.tag(id) == Some("html");
    let [_, _, w, h] = g.boxes.get(&id).copied().unwrap_or_default();
    let side = |p: &str| computed(st, id, p).trim_end_matches("px").parse::<f32>().unwrap_or(0.0);
    let (bx, by) = (side("border-left-width") + side("border-right-width"), side("border-top-width") + side("border-bottom-width"));
    // The root element's client box is the viewport.
    let (cw, ch) = if root {
        let s = st.borrow();
        (s.env.width, s.env.height)
    } else {
        ((w - bx).max(0.0), (h - by).max(0.0))
    };
    // The scroll area: the padding box and what overflows it (plus the end padding),
    // measured from the padding box's corner.
    let (sw, sh) = match (g.areas.get(&id), g.extents.get(&id)) {
        (Some(a), _) if !root => (a[0].max(cw), a[1].max(ch)),
        (_, Some(e)) if !root => ((e[0] - side("border-left-width") + side("padding-right")).max(cw), (e[1] - side("border-top-width") + side("padding-bottom")).max(ch)),
        (_, Some(e)) => (e[0].max(w), e[1].max(h)),
        _ => (cw.max(w - bx), ch.max(h - by)),
    };
    [w, h, cw, ch, sw, sh]
}

/// How far down the page is scrolled, and how tall the window is.
fn page_view(st: &S) -> (f32, f32) {
    let s = st.borrow();
    (s.page_y, s.env.height)
}

/// Whether an element's scroll position is the window's: the root element's
/// (`<body>`'s, in a page without a doctype).
fn scrolls_page(st: &S, id: NodeId) -> bool {
    let s = st.borrow();
    match s.dom.tag(id) {
        Some("html") => s.dom.parent(id) == ROOT,
        Some("body") => !s.dom.children(ROOT).iter().any(|&c| matches!(s.dom.nodes[c as usize].data, Data::Doctype { .. })),
        _ => false,
    }
}

/// A script scrolls the page: kept within its height, and the app hears of it.
fn scroll_page(i: &mut Interp, st: &S, top: f64) {
    flush(i, st);
    let tall = geometry(st).page.height;
    let y = {
        let s = st.borrow();
        let y = if top.is_finite() { top as f32 } else { 0.0 };
        y.min(tall - s.env.height).max(0.0)
    };
    if y != st.borrow().page_y {
        let mut s = st.borrow_mut();
        s.page_y = y;
        s.scrolled_to = Some(y);
        drop(s);
        page_scrolled(i, st);
    }
}

/// The page was scrolled: a `scroll` event at the document, once for as many
/// scrolls as come before it goes out.
fn page_scrolled(i: &mut Interp, st: &S) {
    if std::mem::replace(&mut st.borrow_mut().page_scroll_event, true) {
        return;
    }
    let st2 = st.clone();
    let f = i.native(move |i, _t, _a| {
        st2.borrow_mut().page_scroll_event = false;
        fire(i, &st2, ROOT, "scroll", true);
        Ok(Value::Undefined)
    });
    i.add_timer(f, 0.0, Vec::new(), false);
}

/// Whether scripts can scroll an element: it's rendered and clips its overflow
/// (not with `overflow: clip`).
fn scroller(st: &S, id: NodeId) -> bool {
    with_styles(st, id, |dom, style| {
        (id as usize) < dom.nodes.len() && {
            let s = style(id);
            s.display != style::Display::None && s.overflow_clip && s.overflow_xy != [2, 2]
        }
    })
    .unwrap_or(false)
}

/// Scrolls an element to (left, top), each kept within how far it can go (unchanged
/// when not given); if it moved, a `scroll` event follows (one per element at a time).
fn set_scroll(i: &mut Interp, st: &S, id: NodeId, left: Option<f64>, top: Option<f64>) {
    if scrolls_page(st, id) {
        if let Some(t) = top {
            scroll_page(i, st, t);
        }
        return;
    }
    if !scroller(st, id) {
        return;
    }
    let z = box_sizes(i, st, id);
    let (mx, my) = ((z[4] - z[2]).max(0.0), (z[5] - z[3]).max(0.0));
    let cur = st.borrow().dom.scroll.get(&id).copied().unwrap_or((0.0, 0.0));
    let fit = |v: Option<f64>, now: f32, max: f32| v.map_or(now, |v| if v.is_finite() { (v as f32).clamp(0.0, max) } else { 0.0 });
    let to = (fit(left, cur.0, mx), fit(top, cur.1, my));
    if to == cur {
        return;
    }
    let queue = {
        let mut s = st.borrow_mut();
        if to == (0.0, 0.0) {
            s.dom.scroll.remove(&id);
        } else {
            s.dom.scroll.insert(id, to);
        }
        s.generation += 1;
        s.scroll_events.insert(id)
    };
    if queue {
        let st2 = st.clone();
        let f = i.native(move |i, _t, _a| {
            st2.borrow_mut().scroll_events.remove(&id);
            if connected(&st2.borrow().dom, id) {
                let ev = make_event(i, &st2, "scroll", false, false);
                dispatch(i, &st2, id, &ev);
            }
            Ok(Value::Undefined)
        });
        i.add_timer(f, 0.0, Vec::new(), false);
    }
}

/// Where everything was laid out, for scripts: each node's border box (x, y,
/// width, height; an inline element's spans its pieces) and how far its
/// content reaches (scrollWidth and scrollHeight).
struct Geometry {
    generation: u64,
    boxes: HashMap<NodeId, [f32; 4]>,
    extents: HashMap<NodeId, [f32; 2]>,
    /// For boxes that clip their overflow, the area scripts can scroll them through.
    areas: HashMap<NodeId, [f32; 2]>,
    /// The page as laid out, for hit testing and for where fixed and sticky boxes are
    /// (without its items), and the document's nodes its nodes stand for.
    page: crate::Page,
    map: Vec<NodeId>,
    /// The fixed or sticky layer each box is in.
    layers: HashMap<NodeId, usize>,
}

impl Geometry {
    /// A node's border box as the window shows it, with the page scrolled to `y` in a window `view_h` tall.
    fn on_screen(&self, id: NodeId, y: f32, view_h: f32) -> Option<[f32; 4]> {
        let [x, top, w, h] = self.boxes.get(&id).copied()?;
        let moved = self.layers.get(&id).map_or(0.0, |&l| self.page.layer_offset(&self.page.layers[l], y, view_h));
        Some([x, top + moved - y, w, h])
    }
}

/// The layout scripts see: made again when the document has changed since,
/// unless the page has spent too long relaying out this second.
fn geometry(st: &S) -> Rc<Geometry> {
    let now = std::time::Instant::now();
    {
        let mut s = st.borrow_mut();
        if let Some(g) = &s.geometry {
            if g.generation == s.generation {
                return g.clone();
            }
        }
        if now.duration_since(s.layout_spent.0) > std::time::Duration::from_secs(1) {
            s.layout_spent = (now, std::time::Duration::ZERO);
        }
        if s.layout_spent.1 > std::time::Duration::from_millis(250) {
            if let Some(g) = &s.geometry {
                return g.clone();
            }
        }
    }
    let (snap, _) = snapshot_of(&st.borrow());
    let cascade = cascade_of(&mut st.borrow_mut(), ROOT, &snap.scoped);
    let s = st.borrow();
    let styled = cascade.compute(&snap.dom);
    let fonts = s.fonts.clone();
    let page = match &fonts {
        Some(f) => crate::layout::measure(&snap.dom, &styled, s.env.width, s.env.height, &**f, &crate::NoImages),
        None => crate::layout::measure(&snap.dom, &styled, s.env.width, s.env.height, &crate::ApproxFonts, &crate::NoImages),
    };
    let mut own: HashMap<NodeId, [f32; 4]> = HashMap::new();
    let mut inner: HashMap<NodeId, [f32; 4]> = HashMap::new();
    let union = |m: &mut HashMap<NodeId, [f32; 4]>, n: NodeId, h: &crate::layout::Hit| {
        let e = m.entry(n).or_insert([h.x, h.y, h.x + h.w, h.y + h.h]);
        *e = [e[0].min(h.x), e[1].min(h.y), e[2].max(h.x + h.w), e[3].max(h.y + h.h)];
    };
    for h in &page.hits {
        let Some(&n) = snap.map.get(h.node as usize) else { continue };
        union(&mut own, n, h);
        // Ancestors: what their content covers.
        let mut p = s.dom.parent(n);
        let mut guard = 0;
        while p != ROOT && guard < 10_000 {
            union(&mut inner, p, h);
            let q = s.dom.parent(p);
            if q == p {
                break;
            }
            p = q;
            guard += 1;
        }
    }
    let mut page = page;
    page.items = Vec::new();
    page.pictures = HashMap::new();
    let (mut boxes, mut extents, mut areas, mut layers) = (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
    for (&n, &(w, h)) in &page.scroll_areas {
        if let Some(&n) = snap.map.get(n as usize) {
            areas.insert(n, [w, h]);
        }
    }
    for (&n, b) in &inner {
        if !own.contains_key(&n) {
            boxes.insert(n, [b[0], b[1], b[2] - b[0], b[3] - b[1]]);
        }
    }
    for (&n, b) in &own {
        boxes.insert(n, [b[0], b[1], b[2] - b[0], b[3] - b[1]]);
        if let Some(c) = inner.get(&n) {
            extents.insert(n, [c[2] - b[0], c[3] - b[1]]);
        }
    }
    // (A scrolled box's content was drawn moved up and left: how far it reaches doesn't change.)
    for (n, (sx, sy)) in &s.dom.scroll {
        if let Some(e) = extents.get_mut(n) {
            e[0] += sx;
            e[1] += sy;
        }
    }
    for (l, layer) in page.layers.iter().enumerate() {
        for h in &page.hits[layer.hits.0..layer.hits.1] {
            if let Some(&n) = snap.map.get(h.node as usize) {
                layers.insert(n, l);
            }
        }
    }
    let g = Geometry { generation: s.generation, boxes, extents, areas, page, map: snap.map, layers };
    drop(s);
    let g = Rc::new(g);
    let mut s = st.borrow_mut();
    s.layout_spent.1 += now.elapsed();
    s.geometry = Some(g.clone());
    g
}

/// An element's offsetParent: its nearest positioned ancestor (or a table
/// cell or table), else `<body>`; none for the root, `<body>`, fixed boxes
/// and elements that aren't rendered.
fn offset_parent(st: &S, id: NodeId) -> Option<NodeId> {
    let (connected_, tag) = {
        let s = st.borrow();
        (connected(&s.dom, id), s.dom.tag(id).map(str::to_string))
    };
    if !connected_ || matches!(tag.as_deref(), Some("html" | "body")) {
        return None;
    }
    with_styles(st, id, |dom, style| {
        let own = style(id);
        if own.display == style::Display::None || own.position == style::Position::Fixed {
            return None;
        }
        let mut p = dom.parent(id);
        while p != ROOT {
            if dom.tag(p).is_some() {
                let ps = style(p);
                if ps.display == style::Display::None {
                    return None;
                }
                if ps.position != style::Position::Static || matches!(dom.tag(p), Some("td" | "th" | "table" | "body")) {
                    return Some(p);
                }
            }
            let q = dom.parent(p);
            if q == p {
                break;
            }
            p = q;
        }
        None
    })
    .flatten()
}

/// `innerText`: the text as rendered, from the engine's cascade. Elements
/// that don't render are skipped (display: none) or silent (visibility:
/// hidden), white space collapses unless `white-space` keeps it, block-level
/// boxes and table rows break lines, cells are tab-separated, replaced
/// elements count as content, and `text-transform` applies. An element that
/// isn't rendered itself gives its `textContent`.
fn inner_text(dom: &Dom, id: NodeId, style: &mut dyn FnMut(NodeId) -> Rc<style::Style>) -> String {
    use style::{Display, Float, Position, Space, Transform};
    // A frame's or a <noscript>'s content (raw text to the parser) is never rendered.
    if matches!(dom.tag(id), Some("iframe" | "noscript")) {
        return String::new();
    }
    // Not being rendered (detached, or display: none on it or an ancestor): textContent.
    let mut at = id;
    loop {
        if dom.tag(at).is_some() && style(at).display == Display::None {
            return dom.text(id);
        }
        let p = dom.parent(at);
        if p == at {
            if at != ROOT {
                return dom.text(id);
            }
            break;
        }
        at = p;
    }
    enum Piece {
        /// Collapsible text.
        Text(String),
        /// Preserved text (pre, pre-wrap, a `<br>`'s newline).
        Raw(String),
        /// A required line break count (the largest wins).
        Break(u8),
        /// A replaced element: content of its own that keeps the spaces beside it.
        Atom,
        /// The edges of an inline-block: spaces just inside them go.
        Open,
        Close,
        /// A `<br>`: the spaces before it go.
        Br,
    }
    const REPLACED: &[&str] = &["img", "canvas", "video", "audio", "iframe", "embed", "object", "input", "textarea", "meter", "progress"];
    struct Walk<'a> {
        dom: &'a Dom,
        style: &'a mut dyn FnMut(NodeId) -> Rc<style::Style>,
        out: Vec<Piece>,
    }
    impl Walk<'_> {
        fn text(&mut self, t: &str, ps: &style::Style) {
            if ps.hidden {
                return;
            }
            // White space directly in a table, row group or row isn't rendered.
            if matches!(ps.display, Display::Table | Display::TableRowGroup | Display::TableRow) && t.bytes().all(|b| b.is_ascii_whitespace()) {
                return;
            }
            let t = match ps.transform {
                Transform::None => t.to_string(),
                Transform::Upper => t.to_uppercase(),
                Transform::Lower => t.to_lowercase(),
                Transform::Capitalize => {
                    let mut s = String::with_capacity(t.len());
                    let mut start = true;
                    for c in t.chars() {
                        if start && c.is_alphanumeric() {
                            s.extend(c.to_uppercase());
                        } else {
                            s.push(c);
                        }
                        start = c.is_whitespace();
                    }
                    s
                }
            };
            if matches!(ps.space, Space::Pre | Space::PreWrap) {
                self.out.push(Piece::Raw(t.replace("\r\n", "\n").replace('\r', "\n")));
                return;
            }
            let mut s = String::with_capacity(t.len());
            let mut space = false;
            for c in t.chars() {
                if matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c') {
                    space = true;
                } else {
                    if space {
                        s.push(' ');
                    }
                    space = false;
                    s.push(c);
                }
            }
            if space {
                s.push(' ');
            }
            self.out.push(Piece::Text(s));
        }

        fn element(&mut self, n: NodeId, ps: &style::Style, blockify: bool) {
            let mut s = (self.style)(n);
            let dom = self.dom;
            let tag = dom.tag(n).unwrap_or("").to_ascii_lowercase();
            // Options render as blocks (the engine draws <select> natively, so hides them).
            if matches!(tag.as_str(), "option" | "optgroup") && s.display == Display::None {
                Rc::make_mut(&mut s).display = Display::Block;
            }
            // <rp> doesn't render unless made a block; <noscript> holds raw text.
            if (tag == "rp" && s.display == Display::Inline) || tag == "noscript" {
                return;
            }
            // In SVG only text content elements (and foreignObject's HTML) draw text.
            let svg = dom.ns.get(&n).and_then(|v| v.0.as_deref()) == Some(volant_core::html5::SVG_NS);
            if svg && !matches!(tag.as_str(), "text" | "foreignobject") {
                const UNDRAWN: &[&str] = &["defs", "symbol", "clippath", "mask", "pattern", "marker", "lineargradient", "radialgradient", "stop", "filter", "title", "desc", "metadata", "style", "script"];
                if UNDRAWN.contains(&tag.as_str()) {
                    return;
                }
                for &c in dom.children(n) {
                    if dom.tag(c).is_some() {
                        self.element(c, &s, false);
                    }
                }
                return;
            }
            if s.display == Display::None {
                return;
            }
            let block = !s.inline_level && matches!(s.display, Display::Block | Display::ListItem | Display::Flex | Display::Grid | Display::Table | Display::TableCaption);
            let block = block || s.float != Float::None || matches!(s.position, Position::Absolute | Position::Fixed) || (blockify && !matches!(s.display, Display::TableCell | Display::TableRow));
            let visible = !s.hidden;
            if tag == "br" {
                if visible {
                    self.out.push(Piece::Br);
                }
                return;
            }
            if REPLACED.contains(&tag.as_str()) && dom.nodes[n as usize].parent != n {
                let b = if block && visible { 1 } else { 0 };
                self.out.push(Piece::Break(b));
                self.out.push(Piece::Atom);
                self.out.push(Piece::Break(b));
                return;
            }
            let lines = if !visible { 0 } else if tag == "p" { 2 } else if block || s.display == Display::TableRow && !s.inline_level { 1 } else { 0 };
            let atomic = matches!(s.display, Display::InlineBlock) || (s.inline_level && matches!(s.display, Display::Flex | Display::Grid | Display::Table));
            if lines > 0 {
                self.out.push(Piece::Break(lines));
            }
            // Cells in a row are tab-separated.
            if s.display == Display::TableCell && visible {
                let p = dom.parent(n);
                let earlier = dom.children(p).iter().take_while(|&&c| c != n).any(|&c| dom.tag(c).is_some() && (self.style)(c).display == Display::TableCell);
                if earlier {
                    self.out.push(Piece::Raw("\t".into()));
                }
            }
            if atomic {
                self.out.push(Piece::Atom);
                self.out.push(Piece::Open);
            }
            let flexy = matches!(s.display, Display::Flex | Display::Grid);
            // An unopened <details> shows only its first summary.
            let closed_details = tag == "details" && dom.attr(n, "open").is_none();
            let summary = if closed_details { dom.children(n).iter().copied().find(|&c| dom.tag(c).is_some_and(|t| t.eq_ignore_ascii_case("summary"))) } else { None };
            for &c in dom.children(n) {
                if closed_details && Some(c) != summary {
                    continue;
                }
                self.node(c, &s, flexy);
            }
            if atomic {
                self.out.push(Piece::Close);
                self.out.push(Piece::Atom);
            }
            if lines > 0 {
                self.out.push(Piece::Break(lines));
            }
            let _ = ps;
        }

        fn node(&mut self, n: NodeId, ps: &style::Style, blockify: bool) {
            match &self.dom.nodes[n as usize].data {
                html::Data::Text(t) => self.text(t, ps),
                html::Data::Element { .. } => self.element(n, ps, blockify),
                _ => {}
            }
        }
    }
    let top = style(id);
    let flexy = matches!(top.display, Display::Flex | Display::Grid);
    let mut w = Walk { dom, style, out: Vec::new() };
    let tag = dom.tag(id).unwrap_or("").to_ascii_lowercase();
    if !REPLACED.contains(&tag.as_str()) || tag == "textarea" && false {
        for &c in dom.children(id) {
            w.node(c, &top, flexy);
        }
    }
    // Join the pieces.
    let mut out = String::new();
    let mut pending: u8 = 0;
    let mut keep = 0usize; // spaces before this are not collapsible
    let mut line_start = true;
    let mut after_atom = false;
    let mut marks: Vec<usize> = Vec::new();
    let trim = |out: &mut String, floor: usize| {
        while out.len() > floor && out.ends_with(' ') {
            out.pop();
        }
    };
    let flush = |out: &mut String, pending: &mut u8, keep: &mut usize, line_start: &mut bool| {
        if *pending > 0 {
            let k = *keep;
            trim(out, k);
            if !out.is_empty() {
                for _ in 0..*pending {
                    out.push('\n');
                }
                *keep = out.len();
            }
            *pending = 0;
            *line_start = true;
        }
    };
    for p in w.out {
        match p {
            Piece::Break(n) => {
                pending = pending.max(n);
                if n > 0 {
                    after_atom = false;
                }
            }
            Piece::Text(t) => {
                if t.is_empty() {
                    continue;
                }
                let had_pending = pending > 0;
                // Collapsible space where a line starts is nothing.
                if t == " " && !after_atom && (had_pending || line_start || out.is_empty() || (out.len() > keep && out.ends_with(' '))) {
                    continue;
                }
                flush(&mut out, &mut pending, &mut keep, &mut line_start);
                let strip = !after_atom && (had_pending || line_start || out.is_empty() || (out.len() > keep && out.ends_with(' ')));
                let t = if strip { t.strip_prefix(' ').unwrap_or(&t) } else { t.as_str() };
                if t.is_empty() {
                    continue;
                }
                out.push_str(t);
                line_start = false;
                after_atom = false;
            }
            Piece::Raw(t) => {
                if t.is_empty() {
                    continue;
                }
                flush(&mut out, &mut pending, &mut keep, &mut line_start);
                out.push_str(&t);
                keep = out.len();
                line_start = false;
                after_atom = false;
            }
            Piece::Br => {
                flush(&mut out, &mut pending, &mut keep, &mut line_start);
                trim(&mut out, keep);
                out.push('\n');
                keep = out.len();
                line_start = true;
                after_atom = false;
            }
            Piece::Atom => {
                if pending > 0 {
                    trim(&mut out, keep);
                }
                keep = out.len();
                after_atom = true;
                line_start = false;
            }
            Piece::Open => {
                marks.push(out.len());
                line_start = true;
                after_atom = false;
            }
            Piece::Close => {
                let m = marks.pop().unwrap_or(0);
                trim(&mut out, m.max(keep));
            }
        }
    }
    trim(&mut out, keep);
    out
}

/// insertAdjacent*: beforebegin, afterbegin, beforeend, afterend.
fn adjacent(dom: &mut Dom, id: NodeId, pos: &str, n: NodeId) {
    let parent = dom.nodes[id as usize].parent;
    match pos {
        "beforebegin" if parent != id => {
            let _ = insert(dom, parent, n, Some(id));
        }
        "afterend" if parent != id => {
            let next = {
                let kids = dom.children(parent);
                let at = kids.iter().position(|&k| k == id).unwrap_or(0);
                kids.get(at + 1).copied()
            };
            let _ = insert(dom, parent, n, next);
        }
        "afterbegin" => {
            let first = dom.children(id).first().copied();
            let _ = insert(dom, id, n, first);
        }
        _ => {
            let _ = insert(dom, id, n, None);
        }
    }
}

/// The properties a transition watches (longhands; what `getComputedStyle` gives).
const TRANSITIONABLE: &[&str] = &[
    "opacity", "transform", "translate", "rotate", "scale", "width", "height", "min-width", "min-height", "max-width", "max-height", "top", "right", "bottom", "left", "margin-top",
    "margin-right", "margin-bottom", "margin-left", "padding-top", "padding-right", "padding-bottom", "padding-left", "color", "background-color", "border-top-color", "border-right-color",
    "border-bottom-color", "border-left-color", "border-top-width", "border-right-width", "border-bottom-width", "border-left-width", "visibility", "font-size", "line-height",
    "letter-spacing", "z-index", "flex-basis", "flex-grow", "flex-shrink", "outline-color", "column-gap", "row-gap",
];

/// Looks for transitions to run: on elements that transition a property, a change in its
/// computed value since the last look. Each gets `transitionrun` now, `transitionstart`
/// after its delay and `transitionend` once it's over (values change at once; a change
/// while one is under way cancels it, with `transitioncancel`).
fn scan_transitions(i: &mut Interp, st: &S) {
    {
        let s = st.borrow();
        if s.trans_gen == s.generation {
            return;
        }
    }
    // Each look works out every element's style: no more than a fifth of the time goes on that
    // (a change missed now is seen at the next look).
    let started = std::time::Instant::now();
    {
        let mut s = st.borrow_mut();
        if started.duration_since(s.trans_spent.0) > std::time::Duration::from_secs(1) {
            s.trans_spent = (started, std::time::Duration::ZERO);
        }
        if s.trans_spent.1 > std::time::Duration::from_millis(200) {
            return;
        }
    }
    look_for_transitions(i, st);
    st.borrow_mut().trans_spent.1 += started.elapsed();
}

fn look_for_transitions(i: &mut Interp, st: &S) {
    let gen = st.borrow().generation;
    st.borrow_mut().trans_gen = gen;
    let mut now: Vec<(NodeId, Vec<(&'static str, String)>, Rc<style::Transitions>)> = Vec::new();
    for (n, s) in moving(st).iter() {
        if let Some(t) = s.transitions.clone().filter(|t| t.durations.iter().chain(&t.delays).any(|d| *d > 0.0)) {
            let vals = TRANSITIONABLE.iter().filter(|p| t.of(p).is_some()).filter_map(|p| computed_value(s, p).map(|v| (*p, v))).collect();
            now.push((*n, vals, t));
        }
    }
    let prev = std::mem::take(&mut st.borrow_mut().trans_seen);
    let mut changes = Vec::new();
    for (n, vals, t) in &now {
        let Some(old) = prev.get(n) else { continue };
        for (p, v) in vals {
            if old.iter().any(|(q, ov)| q == p && ov != v) {
                if let Some((d, w)) = t.of(p) {
                    changes.push((*n, *p, d, w));
                }
            }
        }
    }
    st.borrow_mut().trans_seen = now.into_iter().map(|(n, v, _)| (n, v)).collect();
    for (n, p, d, w) in changes {
        // One under way for the property: cancelled.
        let running = st.borrow_mut().trans_running.remove(&(n, p));
        if let Some(ids) = running {
            let before = i.timers.len();
            i.timers.retain(|t| !ids.contains(&t.id));
            if i.timers.len() < before {
                transition_event(i, st, n, "transitioncancel", p, 0.0);
            }
        }
        let mut ids = Vec::new();
        for (ty, at, elapsed) in [("transitionrun", 0.0, (-w).max(0.0)), ("transitionstart", w.max(0.0), (-w).max(0.0)), ("transitionend", (w.max(0.0) + d.max(0.0)).max(0.0), d.max(0.0))] {
            let st2 = st.clone();
            let f = i.native(move |i, _t, _a| {
                transition_event(i, &st2, n, ty, p, elapsed);
                Ok(Value::Undefined)
            });
            ids.push(i.add_timer(f, at as f64 * 1000.0, Vec::new(), false));
        }
        st.borrow_mut().trans_running.insert((n, p), ids);
    }
}

/// Looks for CSS animations starting or stopping: an element that comes to run
/// an animation (one whose keyframes exist, not paused) gets `animationstart`
/// after its delay, `animationiteration` between iterations (the first few) and
/// `animationend` when it's over; one whose animation is taken away before that
/// gets `animationcancel`.
fn scan_animations(i: &mut Interp, st: &S) {
    {
        let s = st.borrow();
        if s.anim_gen == s.generation {
            return;
        }
    }
    let gen = st.borrow().generation;
    st.borrow_mut().anim_gen = gen;
    let keyframes = {
        let mut s = st.borrow_mut();
        let c = cascade_of(&mut s, ROOT, &[]);
        c.keyframes.keys().cloned().collect::<std::collections::HashSet<String>>()
    };
    if keyframes.is_empty() && st.borrow().anim_seen.is_empty() {
        return;
    }
    let now = css_animations(st, &keyframes);
    let prev = std::mem::take(&mut st.borrow_mut().anim_seen);
    // Gone: cancelled, if not over.
    for (n, names) in &prev {
        for name in names {
            if now.iter().any(|(m, runs)| m == n && runs.iter().any(|r| &r.0 == name)) {
                continue;
            }
            st.borrow_mut().anim_start.remove(&(*n, name.clone()));
            let running = st.borrow_mut().anim_running.remove(&(*n, name.clone()));
            if let Some(ids) = running {
                let before = i.timers.len();
                i.timers.retain(|t| !ids.contains(&t.id));
                if i.timers.len() < before {
                    animation_event(i, st, *n, "animationcancel", name, 0.0);
                }
            }
        }
    }
    for (n, runs) in &now {
        for (name, d, w, count, paused) in runs {
            // (One paused before it ever ran starts when it's let run; pausing one under way
            // doesn't restart it.)
            if *paused || prev.get(n).is_some_and(|p| p.contains(name)) {
                continue;
            }
            let mut events = vec![("animationstart", w.max(0.0), (-w).max(0.0))];
            if *d > 0.0 {
                let whole = if count.is_finite() { count.ceil() as u32 } else { 3 };
                for k in 1..whole.min(4) {
                    events.push(("animationiteration", w + d * k as f32, d * k as f32));
                }
            }
            if count.is_finite() {
                events.push(("animationend", (w + d * count).max(0.0), d * count));
            }
            let mut ids = Vec::new();
            for (ty, at, elapsed) in events {
                let (st2, name2, n2) = (st.clone(), name.clone(), *n);
                let f = i.native(move |i, _t, _a| {
                    animation_event(i, &st2, n2, ty, &name2, elapsed);
                    Ok(Value::Undefined)
                });
                ids.push(i.add_timer(f, at as f64 * 1000.0, Vec::new(), false));
            }
            st.borrow_mut().anim_running.insert((*n, name.clone()), ids);
            st.borrow_mut().anim_start.insert((*n, name.clone()), i.now);
        }
    }
    st.borrow_mut().anim_seen = now
        .into_iter()
        .map(|(n, runs)| {
            let names = runs.into_iter().filter(|r| !r.4 || prev.get(&n).is_some_and(|p| p.contains(&r.0))).map(|r| r.0).collect();
            (n, names)
        })
        .collect();
}

/// Dispatches an animation event on an element (if it's still in the document).
/// (name, duration, delay, iterations, paused) of each CSS animation, by element.
type Runs = Vec<(NodeId, Vec<(String, f32, f32, f32, bool)>)>;

/// The CSS animations (of those named in `keyframes`), running or paused, in document order.
fn css_animations(st: &S, keyframes: &std::collections::HashSet<String>) -> Runs {
    if keyframes.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (n, s) in moving(st).iter() {
        if let Some(a) = &s.animations {
            let runs: Vec<_> = a.each().into_iter().filter(|a| keyframes.contains(a.name)).map(|a| (a.name.to_string(), a.duration, a.delay, a.count, a.paused)).collect();
            if !runs.is_empty() {
                out.push((*n, runs));
            }
        }
    }
    out
}

fn animation_event(i: &mut Interp, st: &S, n: NodeId, ty: &str, name: &str, elapsed: f32) {
    if !connected(&st.borrow().dom, n) {
        return;
    }
    let ev = make_event(i, st, ty, true, false);
    let _ = i.set(&ev, "animationName", str_val(name));
    let _ = i.set(&ev, "elapsedTime", Value::Num((elapsed as f64 * 1e6).round() / 1e6));
    let _ = i.set(&ev, "pseudoElement", str_val(""));
    dispatch(i, st, n, &ev);
}

/// Dispatches a transition event on an element (if it's still in the document).
fn transition_event(i: &mut Interp, st: &S, n: NodeId, ty: &str, prop: &str, elapsed: f32) {
    if !connected(&st.borrow().dom, n) {
        return;
    }
    let ev = make_event(i, st, ty, true, ty == "transitionrun" || ty == "transitionstart");
    let _ = i.set(&ev, "propertyName", str_val(prop));
    let _ = i.set(&ev, "elapsedTime", Value::Num((elapsed as f64 * 1e6).round() / 1e6));
    let _ = i.set(&ev, "pseudoElement", str_val(""));
    dispatch(i, st, n, &ev);
}

fn computed(st: &S, id: NodeId, prop: &str) -> String {
    with_styles(st, id, |dom, style| if (id as usize) < dom.nodes.len() { computed_value(&style(id), prop).unwrap_or_default() } else { String::new() }).unwrap_or_default()
}

/// The document's elements that may have a transition or an animation, with their styles,
/// less those in `display: none`.
fn moving(st: &S) -> Rc<Vec<(NodeId, Rc<style::Style>)>> {
    with_computed(st, ROOT, |dom, c| {
        if let Some(m) = &c.moving {
            return m.clone();
        }
        let (cascade, memo) = (c.cascade.clone(), &mut c.memo);
        let mut out = Vec::new();
        let mut stack = vec![ROOT];
        while let Some(n) = stack.pop() {
            if n != ROOT && cascade.may_move(dom, n, memo) {
                let s = cascade.style_of(dom, n, memo);
                let (mut at, mut hidden) = (n, s.display == style::Display::None);
                while !hidden && dom.parent(at) != at {
                    at = dom.parent(at);
                    hidden = dom.tag(at).is_some() && cascade.style_of(dom, at, memo).display == style::Display::None;
                }
                if !hidden {
                    out.push((n, s));
                }
            }
            stack.extend(dom.children(n).iter().rev().copied().filter(|&c| matches!(dom.nodes[c as usize].data, Data::Element { .. })));
        }
        let out = Rc::new(out);
        c.moving = Some(out.clone());
        out
    })
    .unwrap_or_default()
}

/// Runs `f` with the document and a function from element to computed style
/// (cached until the document or its style sheets change).
/// The page's style sheets, parsed (kept until their text changes).
fn cascade_of(s: &mut State, root: NodeId, scoped: &[(String, u32)]) -> Rc<style::Cascade> {
    use std::hash::{Hash, Hasher};
    // A cheap fingerprint of the sheets' text, rather than all of it: which
    // nodes hold it, and each piece's length, buffer and ends.
    // (Small pieces are hashed whole.)
    fn piece(h: &mut impl Hasher, t: &str) {
        if t.len() <= 4096 {
            t.hash(h);
            return;
        }
        t.len().hash(h);
        (t.as_ptr() as usize).hash(h);
        let b = t.as_bytes();
        b[..b.len().min(64)].hash(h);
        b[b.len().saturating_sub(64)..].hash(h);
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    // The sheets in the document, in order (as `ordered_sheets` reads them).
    let mut stack: Vec<NodeId> = s.dom.children(root).iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        match s.dom.tag(id) {
            Some("style") => {
                if s.dom.attr(id, "disabled").is_none() {
                    id.hash(&mut h);
                    for &c in s.dom.children(id) {
                        c.hash(&mut h);
                        match &s.dom.nodes[c as usize].data {
                            Data::Text(t) => piece(&mut h, t),
                            _ => s.dom.text(c).hash(&mut h),
                        }
                    }
                }
                continue;
            }
            Some("link") if crate::is_stylesheet_link(&s.dom, id) => (u32::MAX, id).hash(&mut h),
            Some("template") => continue,
            _ => {}
        }
        stack.extend(s.dom.children(id).iter().rev());
    }
    // (Linked sheets are the page's.)
    let linked: &[String] = if root == ROOT { &s.sheets } else { &[] };
    for x in linked {
        piece(&mut h, x);
    }
    for (t, k) in scoped {
        t.hash(&mut h);
        k.hash(&mut h);
    }
    s.env.width.to_bits().hash(&mut h);
    s.env.height.to_bits().hash(&mut h);
    s.env.dark.hash(&mut h);
    let key = h.finish();
    match s.cascade.get(&root) {
        Some((k, c)) if *k == key => c.clone(),
        _ => {
            let all = crate::ordered_sheets_in(&s.dom, root, linked);
            let c = Rc::new(style::Cascade::with_scoped(&all, scoped, &s.env));
            if s.cascade.len() >= 16 {
                s.cascade.clear(); // (documents of frames long gone)
            }
            s.cascade.insert(root, (key, c.clone()));
            c
        }
    }
}

/// Styles come from the sheets of the document `of` is in.
fn with_styles<R>(st: &S, of: NodeId, f: impl FnOnce(&Dom, &mut dyn FnMut(NodeId) -> Rc<style::Style>) -> R) -> Option<R> {
    with_computed(st, of, |dom, c| {
        let (cascade, memo) = (c.cascade.clone(), &mut c.memo);
        f(dom, &mut |n: NodeId| cascade.style_of(dom, n, memo))
    })
}

/// The same with all that's kept about the tree's styles.
fn with_computed<R>(st: &S, of: NodeId, f: impl FnOnce(&Dom, &mut Computed) -> R) -> Option<R> {
    let mut s = st.borrow_mut();
    let generation = s.generation;
    let root = tree_root(&s.dom, of);
    if s.computed.get(&root).map(|c| c.generation) != Some(generation) {
        s.computed.retain(|_, c| c.generation == generation);
        let cascade = cascade_of(&mut s, root, &[]);
        s.computed.insert(root, Computed { generation, cascade, memo: style::Memo::default(), moving: None });
    }
    let state = &mut *s;
    let c = state.computed.get_mut(&root)?;
    Some(f(&state.dom, c))
}

/// A property's computed value as `getComputedStyle` gives it (None for
/// properties Canard doesn't know).
fn computed_value(st: &style::Style, prop: &str) -> Option<String> {
    use style::{AlignItems, BorderStyle, Display, Justify, Len, Position};
    if let Some(name) = prop.strip_prefix("--") {
        return Some(st.vars.get(&format!("--{name}")).or_else(|| st.vars.get(name)).map(|v| v.trim().to_string()).unwrap_or_default());
    }
    // camelCase names too (`fontSize`, `WebkitTransform`).
    let kebab: String;
    let prop = if prop.bytes().any(|b| b.is_ascii_uppercase()) {
        let mut k = String::new();
        for (i, c) in prop.chars().enumerate() {
            if c.is_ascii_uppercase() {
                if i > 0 {
                    k.push('-');
                }
                k.push(c.to_ascii_lowercase());
            } else {
                k.push(c);
            }
        }
        kebab = if k.starts_with("webkit-") || k.starts_with("moz-") { format!("-{k}") } else { k };
        kebab.as_str()
    } else {
        prop
    };
    let prop = prop.strip_prefix("-webkit-").unwrap_or(prop);
    let color = |c: style::Color| if c.a == 255 { format!("rgb({}, {}, {})", c.r, c.g, c.b) } else { format!("rgba({}, {}, {}, {})", c.r, c.g, c.b, (c.a as f32 / 255.0 * 1000.0).round() / 1000.0) };
    let num = |v: f32| {
        let r = (v * 1000.0).round() / 1000.0;
        if r == r.trunc() { format!("{}", r as i64) } else { format!("{r}") }
    };
    let px = |v: f32| format!("{}px", num(v));
    let len = |l: Len, auto: &str| match l {
        Len::Px(v) => px(v),
        Len::Pct(p) => format!("{}%", num(p)),
        Len::Mix(v, p) => format!("calc({}% + {})", num(p), px(v)),
        Len::Auto => auto.to_string(),
    };
    let side = |name: &str| ["top", "right", "bottom", "left"].iter().position(|s| *s == name);
    let bstyle = |b: BorderStyle| format!("{b:?}").to_ascii_lowercase();
    let align = |a: AlignItems| match a {
        AlignItems::Stretch => "stretch",
        AlignItems::Start => "flex-start",
        AlignItems::Center => "center",
        AlignItems::End => "flex-end",
        AlignItems::Baseline => "baseline",
        AlignItems::LastBaseline => "last baseline",
    };
    let display = || -> String {
        if st.contents {
            return "contents".into();
        }
        if st.flow_root && st.display == Display::Block {
            return "flow-root".into();
        }
        match st.display {
            Display::Flex if st.inline_level => "inline-flex".into(),
            Display::Grid if st.inline_level => "inline-grid".into(),
            Display::Table if st.inline_level => "inline-table".into(),
            Display::ListItem => "list-item".into(),
            Display::InlineBlock => "inline-block".into(),
            Display::TableRowGroup => match st.table_section {
                1 => "table-header-group".into(),
                2 => "table-footer-group".into(),
                _ => "table-row-group".into(),
            },
            Display::TableRow => "table-row".into(),
            Display::TableCell => "table-cell".into(),
            Display::TableCaption => "table-caption".into(),
            Display::TableColumn => "table-column".into(),
            Display::TableColumnGroup => "table-column-group".into(),
            d => format!("{d:?}").to_ascii_lowercase(),
        }
    };
    let family = || match st.family {
        style::Family::Face(i) => crate::fonts::face_info(i).map(|(n, _)| if n.contains(' ') { format!("\"{n}\"") } else { n }).unwrap_or_else(|| "sans-serif".into()),
        style::Family::Serif => "serif".into(),
        style::Family::Mono => "monospace".into(),
        style::Family::Sans => "sans-serif".into(),
    };
    let word = |k: u8| ["visible", "hidden", "clip", "scroll", "auto"][k.min(4) as usize];
    let overflow = || match prop {
        "overflow-x" => word(st.overflow_xy[0]).to_string(),
        "overflow-y" => word(st.overflow_xy[1]).to_string(),
        _ if st.overflow_xy[0] == st.overflow_xy[1] => word(st.overflow_xy[0]).to_string(),
        _ => format!("{} {}", word(st.overflow_xy[0]), word(st.overflow_xy[1])),
    };
    let transform = || match (&st.xform, st.translate) {
        (Some(ops), _) => {
            let m = crate::layout::ops_matrix(ops, 0.0, 0.0);
            let clean = |v: f32| if v.abs() < 1e-6 { 0.0 } else { (v * 1e6).round() / 1e6 };
            format!("matrix({})", m.iter().map(|v| num(clean(*v))).collect::<Vec<_>>().join(", "))
        }
        (None, Some((Len::Px(x), Len::Px(y)))) if x != 0.0 || y != 0.0 => format!("matrix(1, 0, 0, 1, {}, {})", num(x), num(y)),
        _ => "none".to_string(),
    };
    Some(match prop {
        "display" => display(),
        "visibility" => (if st.hidden { "hidden" } else { "visible" }).into(),
        "opacity" => num(st.opacity),
        "color" => color(st.color),
        "background-color" => color(st.background),
        "background-image" => match &st.bg {
            Some(b) if !b.images.is_empty() => b.images.iter().map(|u| if u.is_empty() { "none".to_string() } else if u.contains('(') { u.clone() } else { format!("url(\"{u}\")") }).collect::<Vec<_>>().join(", "),
            _ => "none".into(),
        },
        "font-size" => px(st.font_size),
        "font-weight" => st.weight.to_string(),
        "font-style" => (if st.italic { "italic" } else { "normal" }).into(),
        "font-family" => family(),
        "line-height" => px(st.line_height),
        "letter-spacing" => "normal".into(),
        "word-spacing" => len(st.word_spacing, "0px"),
        "text-indent" => len(st.indent, "0px"),
        "text-align" => match st.align_logical {
            Some(true) => "start".into(),
            Some(false) => "end".into(),
            None => format!("{:?}", st.align).to_ascii_lowercase(),
        },
        "direction" => if st.rtl { "rtl" } else { "ltr" }.into(),
        "text-transform" => match st.transform {
            style::Transform::None => "none",
            style::Transform::Upper => "uppercase",
            style::Transform::Lower => "lowercase",
            style::Transform::Capitalize => "capitalize",
        }
        .into(),
        "text-decoration" | "text-decoration-line" => match (st.underline, st.strike) {
            (false, false) => "none".into(),
            (true, false) => "underline".into(),
            (false, true) => "line-through".into(),
            (true, true) => "underline line-through".into(),
        },
        "white-space" => match st.space {
            style::Space::Normal => "normal",
            style::Space::Pre => "pre",
            style::Space::PreWrap => "pre-wrap",
            style::Space::NoWrap => "nowrap",
        }
        .into(),
        "word-break" => (if st.break_all { "break-all" } else if st.keep_all { "keep-all" } else { "normal" }).into(),
        "overflow-wrap" | "word-wrap" => (if st.wrap_anywhere { "anywhere" } else if st.break_words { "break-word" } else { "normal" }).into(),
        "vertical-align" => format!("{:?}", st.valign).to_ascii_lowercase().replace("texttop", "text-top").replace("textbottom", "text-bottom"),
        "list-style-type" => format!("{:?}", st.list).to_ascii_lowercase(),
        "writing-mode" => "horizontal-tb".into(),
        "position" => match st.position {
            Position::Static => "static",
            Position::Relative => "relative",
            Position::Absolute => "absolute",
            Position::Fixed => "fixed",
            Position::Sticky => "sticky",
        }
        .into(),
        "top" | "right" | "bottom" | "left" => len(st.inset[side(prop)?], "auto"),
        "z-index" => st.z_index.map(|z| z.to_string()).unwrap_or_else(|| "auto".into()),
        "float" | "css-float" => format!("{:?}", st.float).to_ascii_lowercase(),
        "clear" => format!("{:?}", st.clear).to_ascii_lowercase(),
        "width" => len(st.width, "auto"),
        "height" => len(st.height, "auto"),
        "min-width" => len(st.min_width, "auto"),
        "min-height" => len(st.min_height, "auto"),
        "max-width" => len(st.max_width, "none"),
        "max-height" => len(st.max_height, "none"),
        "box-sizing" => (if st.border_box { "border-box" } else { "content-box" }).into(),
        "overflow" | "overflow-x" | "overflow-y" => overflow(),
        "transform" => transform(),
        "border-radius" | "border-top-left-radius" | "border-top-right-radius" | "border-bottom-left-radius" | "border-bottom-right-radius" => len(st.radius, "0px"),
        "border-collapse" => (if st.border_collapse { "collapse" } else { "separate" }).into(),
        "border-spacing" => format!("{} {}", px(st.border_spacing.0), px(st.border_spacing.1)),
        "border-width" => px(st.border_width[0]),
        "border-style" => bstyle(st.border_style[0]),
        "border-color" => color(st.border_color[0]),
        "flex-direction" => match (st.column, st.reverse) {
            (false, false) => "row",
            (false, true) => "row-reverse",
            (true, false) => "column",
            (true, true) => "column-reverse",
        }
        .into(),
        "flex-wrap" => (if st.wrap { "wrap" } else { "nowrap" }).into(),
        "flex-grow" => num(st.grow),
        "flex-shrink" => num(st.shrink),
        "flex-basis" => len(st.basis, "auto"),
        "flex" => format!("{} {} {}", num(st.grow), num(st.shrink), len(st.basis, "auto")),
        "order" => st.order.to_string(),
        "justify-content" => match st.justify {
            Justify::Start => "normal",
            Justify::Center => "center",
            Justify::End => "flex-end",
            Justify::Between => "space-between",
            Justify::Around => "space-around",
            Justify::Evenly => "space-evenly",
        }
        .into(),
        "align-items" => (if st.align_items == AlignItems::Stretch { "normal" } else { align(st.align_items) }).into(),
        "align-self" => st.align_self.map(align).unwrap_or("auto").into(),
        "align-content" => format!("{:?}", st.align_content).to_ascii_lowercase().replace("between", "space-between").replace("around", "space-around").replace("evenly", "space-evenly").replace("stretch", "normal"),
        "row-gap" => if st.row_gap == 0.0 { "normal".into() } else { px(st.row_gap) },
        "column-gap" => if st.column_gap == 0.0 { "normal".into() } else { px(st.column_gap) },
        "gap" => format!("{} {}", if st.row_gap == 0.0 { "normal".into() } else { px(st.row_gap) }, if st.column_gap == 0.0 { "normal".into() } else { px(st.column_gap) }),
        "content" => st.content.clone().unwrap_or_else(|| "normal".into()),
        "object-fit" => format!("{:?}", st.object_fit).to_ascii_lowercase().replace("scaledown", "scale-down"),
        "cursor" | "pointer-events" | "user-select" | "touch-action" | "will-change" | "appearance" => "auto".into(),
        "transition-duration" | "transition-delay" | "transition-property" | "transition-timing-function" | "transition" => {
            let t = st.transitions.as_deref().cloned().unwrap_or_default();
            let secs = |v: &[f32]| v.iter().map(|x| format!("{}s", num(*x))).collect::<Vec<_>>().join(", ");
            match prop {
                "transition-duration" => secs(&t.durations),
                "transition-delay" => secs(&t.delays),
                "transition-property" => t.props.join(", "),
                "transition-timing-function" => t.timing.join(", "),
                _ => (0..t.props.len())
                    .map(|k| {
                        let at = |v: &[f32]| v.get(k % v.len().max(1)).copied().unwrap_or(0.0);
                        format!("{} {}s {} {}s", t.props[k], num(at(&t.durations)), t.timing.get(k % t.timing.len().max(1)).map(String::as_str).unwrap_or("ease"), num(at(&t.delays)))
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
            }
        }
        "animation-name" | "animation-duration" | "animation-delay" | "animation-iteration-count" | "animation-direction" | "animation-fill-mode" | "animation-play-state"
        | "animation-timing-function" => {
            let a = st.animations.as_deref().cloned().unwrap_or_default();
            let secs = |v: &[f32]| if v.is_empty() { "0s".to_string() } else { v.iter().map(|t| format!("{}s", t)).collect::<Vec<_>>().join(", ") };
            let words = |v: &[String], d: &str| if v.is_empty() { d.to_string() } else { v.join(", ") };
            match prop {
                "animation-name" => words(&a.names, "none"),
                "animation-duration" => secs(&a.durations),
                "animation-delay" => secs(&a.delays),
                "animation-iteration-count" => {
                    if a.counts.is_empty() {
                        "1".into()
                    } else {
                        a.counts.iter().map(|c| if c.is_infinite() { "infinite".to_string() } else { c.to_string() }).collect::<Vec<_>>().join(", ")
                    }
                }
                "animation-direction" => words(&a.directions, "normal"),
                "animation-fill-mode" => words(&a.fills, "none"),
                "animation-play-state" => {
                    if a.paused.is_empty() {
                        "running".into()
                    } else {
                        a.paused.iter().map(|p| if *p { "paused" } else { "running" }).collect::<Vec<_>>().join(", ")
                    }
                }
                _ => words(&a.timing, "ease"),
            }
        }
        "rotate" => match st.rotate {
            None => "none".into(),
            Some(style::TOp::Rotate(r)) => format!("{}deg", num(r.to_degrees())),
            Some(style::TOp::Scale(1.0, k)) => format!("x {}deg", num(k.clamp(-1.0, 1.0).acos().to_degrees())),
            Some(style::TOp::Scale(k, _)) => format!("y {}deg", num(k.clamp(-1.0, 1.0).acos().to_degrees())),
            Some(_) => "none".into(),
        },
        "scale" => match st.scale {
            None => "none".into(),
            Some((x, y)) if x == y => num(x),
            Some((x, y)) => format!("{} {}", num(x), num(y)),
        },
        "filter" | "backdrop-filter" | "box-shadow" | "text-shadow" | "clip-path" | "mask-image" | "outline-style" | "perspective" => "none".into(),
        "outline-width" => "0px".into(),
        "outline-color" => color(st.color),
        "visibility-hidden" => return None,
        p => {
            // The four sides of margin, padding and border.
            let (head, rest) = p.split_once('-')?;
            match head {
                "margin" => len(st.margin[side(rest)?], "auto"),
                "padding" => len(st.padding[side(rest)?], "0px"),
                "border" => {
                    let (s, what) = rest.split_once('-')?;
                    let k = side(s)?;
                    match what {
                        "width" => px(if st.border_style[k].visible() { st.border_width[k] } else { 0.0 }),
                        "style" => bstyle(st.border_style[k]),
                        "color" => color(st.border_color[k]),
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
    })
}

/// The properties a computed style lists (`length`, `item()`, iteration).
const COMPUTED_PROPS: &[&str] = &[
    "align-content", "align-items", "align-self", "background-color", "background-image", "border-bottom-color", "border-bottom-style", "border-bottom-width",
    "border-collapse", "border-left-color", "border-left-style", "border-left-width", "border-right-color", "border-right-style", "border-right-width",
    "border-spacing", "border-top-color", "border-top-style", "border-top-width", "bottom", "box-sizing", "clear", "color", "column-gap", "content",
    "cursor", "direction", "display", "flex-basis", "flex-direction", "flex-grow", "flex-shrink", "flex-wrap", "float", "font-family", "font-size",
    "font-style", "font-weight", "height", "justify-content", "left", "letter-spacing", "line-height", "list-style-type", "margin-bottom", "margin-left",
    "margin-right", "margin-top", "max-height", "max-width", "min-height", "min-width", "object-fit", "opacity", "order", "overflow-x", "overflow-y",
    "padding-bottom", "padding-left", "padding-right", "padding-top", "pointer-events", "position", "right", "row-gap", "text-align", "text-decoration-line",
    "text-indent", "text-transform", "top", "transform", "vertical-align", "visibility", "white-space", "width", "word-break", "word-spacing", "z-index",
];

// ------------------------------------------------------------------ the runtime

/// What the app lays out: the document as it is now, in document order.
pub struct Snapshot {
    pub dom: Dom,
    /// The style sheets of the shadow trees composed into `dom`, by scope.
    pub scoped: Vec<(String, u32)>,
    /// What's drawn on each `<canvas>`, by the `src` layout gives its box.
    pub canvases: HashMap<String, std::sync::Arc<crate::canvas::Canvas>>,
    /// For each node of `dom`, the runtime's node (to send clicks back).
    pub map: Vec<NodeId>,
    pub title: String,
    pub url: String,
    pub generation: u64,
}

/// Does this page look like it came out right in Canard? `None` if so,
/// otherwise why not: the reasons a browser should hand the page to WebKit.
/// `errors` is how many uncaught script errors the page had.
/// The User-Agent pages see, in requests and as `navigator.userAgent` (prelude.js says the same).
pub const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15 Volant/1.0";

pub fn assess(snap: &Snapshot, errors: usize) -> Option<&'static str> {
    fn walk(dom: &Dom, id: NodeId, text: &mut usize, scripts: &mut usize, media: &mut usize, frameset: &mut bool) {
        match dom.tag(id) {
            Some("script") => {
                *scripts += 1;
                return;
            }
            Some("style" | "noscript" | "template" | "head" | "title") => return,
            Some("frameset") => *frameset = true,
            Some("video" | "audio" | "embed" | "object") => *media += 1,
            _ => {}
        }
        if let Data::Text(t) = &dom.nodes[id as usize].data {
            *text += t.chars().filter(|c| !c.is_whitespace()).count();
        }
        for &c in dom.children(id) {
            walk(dom, c, text, scripts, media, frameset);
        }
    }
    let (mut text, mut scripts, mut media, mut frameset) = (0, 0, 0, false);
    walk(&snap.dom, ROOT, &mut text, &mut scripts, &mut media, &mut frameset);
    if frameset {
        Some("the page is made of frames")
    } else if text < 80 && scripts > 0 {
        Some("the page is built by scripts and came out empty")
    } else if text < 80 && media > 0 {
        Some("the page is a video or plug-in")
    } else if errors >= 3 && text < 600 {
        Some("the page's scripts failed")
    } else {
        None
    }
}

pub struct Runtime {
    pub interp: Interp,
    pub state: S,
    started: std::time::Instant,
    preload: std::sync::Arc<Preload>,
    /// Steps each script, timer or event may take before it's stopped.
    pub budget: u64,
}

const PRELUDE: &str = include_str!("prelude.js");
/// The rest of the DOM's interfaces, over what the prelude sets up.
const INTERFACES: &str = include_str!("interfaces.js");

impl Runtime {
    /// Parses `html` (keeping scripts) and sets up the page's JavaScript world; runs nothing yet.
    pub fn new(html: &str, url: &str, env: Env, host: Rc<dyn Host>) -> Runtime {
        Runtime::from_dom(html::parse_page(html), url, env, host)
    }

    /// Like [`Runtime::new`], parsing as the Content-Type says: XHTML and XML
    /// with the XML parser (falling back to HTML's if it isn't well-formed).
    pub fn new_typed(text: &str, url: &str, content_type: &str, env: Env, host: Rc<dyn Host>) -> Runtime {
        Runtime::new_typed_with(text, url, content_type, env, host, true)
    }

    /// [`Runtime::new_typed`], with scripting on or off (the page's scripts never
    /// run, and `<noscript>` holds markup).
    pub fn new_typed_with(text: &str, url: &str, content_type: &str, env: Env, host: Rc<dyn Host>, scripting: bool) -> Runtime {
        let ty = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        if matches!(ty.as_str(), "application/xhtml+xml" | "application/xml" | "text/xml") {
            if let Ok(dom) = volant_core::xml::parse(text) {
                let rt = Runtime::from_dom_with(dom, url, env, host, scripting);
                rt.state.borrow_mut().documents.insert(ROOT, ty);
                return rt;
            }
        }
        let dom = if scripting { html::parse_page(text) } else { html::parse_page_without_scripts(text) };
        Runtime::from_dom_with(dom, url, env, host, scripting)
    }

    fn from_dom(dom: Dom, url: &str, env: Env, host: Rc<dyn Host>) -> Runtime {
        Runtime::from_dom_with(dom, url, env, host, true)
    }

    fn from_dom_with(mut dom: Dom, url: &str, env: Env, host: Rc<dyn Host>, scripting: bool) -> Runtime {
        ensure_structure(&mut dom);
        // Everything the page will need first starts on its way now, all at once (no scripts with scripting off).
        let preload = std::sync::Arc::new(Preload::default());
        if let Some(fetch) = host.background() {
            let mut files = subresources(&dom, &base_url(&dom, url));
            files.retain(|(_, d)| scripting || *d != Dest::Script);
            preload.start(files, url, fetch);
        }
        let host: Rc<dyn Host> = Rc::new(Preloading { inner: host, preload: preload.clone() });
        let state = Rc::new(RefCell::new(State {
            dom,
            url: url.to_string(),
            env,
            sheets: Vec::new(),
            fonts: None,
            geometry: None,
            layout_spent: (std::time::Instant::now(), std::time::Duration::ZERO),
            listeners: HashMap::new(),
            wrappers: HashMap::new(),
            styles: HashMap::new(),
            datasets: HashMap::new(),
            tracked: HashMap::new(),
            handlers: HashMap::new(),
            focus: None,
            navigate: None,
            cookies: volant_core::cookies::Jar::new(),
            inbox: net::Inbox::default(),
            idb: HashMap::new(),
            caret: 0,
            hover: None,
            hover_rules: None,
            menu: None,
            contexts: HashMap::new(),
            pictures: HashMap::new(),
            font_files: HashMap::new(),
            scroll_to_anchor: false,
            current_script: None,
            ready: 3,
            scripting: true,
            ran: std::collections::HashSet::new(),
            loader: Rc::new(PageLoader { host: host.clone(), page: url.to_string(), imports: RefCell::new(Vec::new()), blobs: RefCell::default() }),
            host: host.clone(),
            protos: None,
            generation: 1,
            computed: HashMap::new(),
            trans_seen: HashMap::new(),
            trans_gen: u64::MAX,
            trans_spent: (std::time::Instant::now(), std::time::Duration::ZERO),
            trans_running: HashMap::new(),
            anim_seen: HashMap::new(),
            anim_gen: 0,
            anim_running: HashMap::new(),
            anim_start: HashMap::new(),
            scroll_events: Default::default(),
            page_y: 0.0,
            scrolled_to: None,
            page_scroll_event: false,
            observed: (u64::MAX, 0.0, 0.0, 0.0),
            cascade: HashMap::new(),
            selector_cache: HashMap::new(),
            base_cache: RefCell::new(None),
            charset: "UTF-8",
            lists: LiveLists::default(),
            owners: HashMap::new(),
            doc_urls: HashMap::new(),
            documents: HashMap::new(),
            watched: HashMap::new(),
            ranges_live: false,
            ce_active: false,
            adopted: HashMap::new(),
            frame_windows: HashMap::new(),
            window_docs: HashMap::new(),
            realm_frames: HashMap::new(),
            frame_docs: HashMap::new(),
        }));
        let mut interp = Interp::new();
        // Real pages nest calls deeply (module loaders, jQuery); run on a big stack (see STACK).
        interp.max_depth = 3000;
        interp.base_url = url.into();
        interp.loader = Some(state.borrow().loader.clone());
        install(&mut interp, &state);
        net::install(&mut interp, &state);
        let origin = origin_of(url);
        let kept = |session| Some(&origin).filter(|o| *o != "null").and_then(|o| host.site_data(o, session)).unwrap_or_default();
        storage::install(&mut interp, &state, kept(false), kept(true));
        let st = state.clone();
        interp.live_hook = Some(Rc::new(move |i, o| refresh_list(i, &st, o)));
        install_message_handlers(&interp, &host, url);
        // (VOLANT_NO_TIME_LIMIT=1 lifts it, for profiling under a slow tool.)
        interp.time_limit = if std::env::var_os("VOLANT_NO_TIME_LIMIT").is_some() { None } else { Some(TIME_LIMIT) };
        interp.reset_steps(BUDGET);
        interp.lax_define = true;
        let ran = interp.run(PRELUDE).and_then(|_| interp.run(INTERFACES));
        interp.lax_define = false;
        if let Err(e) = ran {
            interp.errors.push(format!("prelude: {e}"));
        }
        volant_js::builtins::native_lengths(&mut interp);
        state.borrow_mut().scripting = scripting;
        Runtime { interp, state, started: std::time::Instant::now(), preload, budget: BUDGET }
    }

    /// The page's network (preloaded files come from the preload), for its style sheets and the like.
    pub fn host(&self) -> Rc<dyn Host> {
        self.state.borrow().host.clone()
    }

    /// Milliseconds the page has spent waiting for preloaded files.
    pub fn preload_waited(&self) -> f64 {
        *self.preload.waited.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The document's scripts, in the order they run (deferred ones last).
    fn scripts(&self) -> Vec<NodeId> {
        let s = self.state.borrow();
        let (mut normal, mut deferred) = (Vec::new(), Vec::new());
        for id in descendants(&s.dom, ROOT) {
            if s.dom.tag(id) != Some("script") || !is_js(&s.dom, id) {
                continue;
            }
            // Modules and `defer`red scripts wait for the whole document.
            let module = script_kind(&s.dom, id) == Some(ScriptKind::Module);
            if module || (s.dom.attr(id, "defer").is_some() && s.dom.attr(id, "src").is_some()) {
                deferred.push(id);
            } else {
                normal.push(id);
            }
        }
        normal.extend(deferred);
        normal
    }

    /// Runs the page's scripts, then DOMContentLoaded and load, then what they scheduled (about a second's worth).
    /// Runs the browser's own script in the page before any of the page's
    /// (a content blocker's scriptlets, at "document start").
    pub fn run_early(&mut self, code: &str) {
        self.interp.reset_steps(self.budget);
        if let Err(e) = self.interp.run(code) {
            self.interp.output.push(format!("Uncaught (browser script) {e}"));
        }
        self.interp.run_microtasks();
    }

    pub fn run_scripts(&mut self) {
        self.state.borrow_mut().ready = 0;
        for id in self.scripts() {
            if !self.state.borrow_mut().ran.insert(id) {
                continue;
            }
            self.interp.reset_steps(self.budget);
            execute(&mut self.interp, &self.state, id);
        }
        {
            let mut s = self.state.borrow_mut();
            s.current_script = None;
            s.ready = 1;
        }
        self.interp.reset_steps(self.budget);
        let i = &mut self.interp;
        fire(i, &self.state, ROOT, "readystatechange", false);
        fire(i, &self.state, ROOT, "DOMContentLoaded", true);
        // The page's frames load first (same-origin ones are fetched now).
        let start = i.realms[0].0.borrow().get_own("__startFrames").cloned();
        if let Some(Slot::Data(f)) = start {
            let _ = i.call(&f, Value::Undefined, Vec::new());
            i.run_microtasks();
        }
        self.state.borrow_mut().ready = 2;
        fire(i, &self.state, ROOT, "readystatechange", false);
        fire(i, &self.state, WINDOW, "load", false);
        fire(i, &self.state, WINDOW, "pageshow", false);
        self.interp.run_microtasks();
        if self.interp.time_limit == Some(TIME_LIMIT) {
            self.interp.time_limit = Some(LATER_LIMIT);
        }
        self.settle(1000.0);
    }

    /// Runs timers due within the next `ms` of virtual time.
    fn settle(&mut self, ms: f64) {
        self.interp.reset_steps(self.budget);
        let until = self.interp.now + ms;
        // Frame by frame (skipping time with nothing due), looking for transitions after each,
        // as styles are updated between frames.
        scan_transitions(&mut self.interp, &self.state);
        scan_animations(&mut self.interp, &self.state);
        let mut jobs = 20_000;
        let mut first = true;
        loop {
            let due = self.interp.timers.iter().map(|t| t.due).fold(f64::INFINITY, f64::min);
            let next = (self.interp.now + 16.0).max(due).min(until);
            jobs -= self.interp.run_jobs(next, jobs).min(jobs);
            self.interp.now = self.interp.now.max(next);
            flush(&mut self.interp, &self.state);
            scan_transitions(&mut self.interp, &self.state);
            scan_animations(&mut self.interp, &self.state);
            if self.interp.now >= until || jobs == 0 {
                break;
            }
            // (Observers look after the first frame and the last: each look is a layout.)
            if std::mem::take(&mut first) {
                self.observe();
            }
        }
        self.interp.now = self.interp.now.max(until);
        self.observe();
    }

    /// Gives the page what its network brought since last time, each as a task.
    /// True if there was anything.
    pub fn pump(&mut self) -> bool {
        let mut any = false;
        // (Not for ever: a socket can bring messages faster than the page reads them.)
        for _ in 0..256 {
            let Some(args) = net::next_event(&mut self.interp, &self.state) else { break };
            any = true;
            let f = self.interp.realms[0].0.borrow().get_own("__netEvent").cloned();
            let Some(Slot::Data(f)) = f else { break };
            self.interp.reset_steps(self.budget);
            // (It reports its own handlers' errors, as events do.)
            let _ = self.interp.call(&f, Value::Undefined, args);
            self.interp.run_microtasks();
        }
        if any {
            flush(&mut self.interp, &self.state);
        }
        any
    }

    /// The app scrolled the page (or its window changed height): scripts hear of it.
    pub fn scrolled(&mut self, y: f32, view_h: f32) {
        let (moved, resized) = {
            let mut s = self.state.borrow_mut();
            // (Where a script just scrolled to counts until the app has gone there.)
            let y = if s.scrolled_to.is_some() { s.page_y } else { y.max(0.0) };
            let was = (s.page_y, s.env.height);
            s.page_y = y;
            s.env.height = view_h;
            if was.1 != view_h {
                s.geometry = None;
            }
            (was.0 != y, was.1 != view_h)
        };
        if moved {
            page_scrolled(&mut self.interp, &self.state);
        }
        if resized {
            fire(&mut self.interp, &self.state, WINDOW, "resize", false);
        }
    }

    /// The window's size (or appearance) changed.
    pub fn resize(&mut self, width: f32, height: f32, dark: bool) {
        {
            let mut s = self.state.borrow_mut();
            if (s.env.width, s.env.height, s.env.dark) == (width, height, dark) {
                return;
            }
            s.env = Env { width, height, dark };
            s.geometry = None;
        }
        fire(&mut self.interp, &self.state, WINDOW, "resize", false);
        self.interp.run_microtasks();
    }

    /// Where a script scrolled the page to, for the app to follow.
    pub fn take_scroll(&mut self) -> Option<f32> {
        self.state.borrow_mut().scrolled_to.take()
    }

    /// Lets the page's ResizeObservers and IntersectionObservers look, if anything they could see changed.
    fn observe(&mut self) {
        let now = {
            let s = self.state.borrow();
            (s.generation, s.page_y, s.env.width, s.env.height)
        };
        let f = self.interp.realms[0].0.borrow().get_own("__observe").cloned();
        let Some(Slot::Data(f)) = f else { return };
        let changed = std::mem::replace(&mut self.state.borrow_mut().observed, now) != now;
        let _ = self.interp.call(&f, Value::Undefined, vec![Value::Bool(changed)]);
        self.interp.run_microtasks();
    }

    /// Calls `w` (from another thread) whenever [`Runtime::pump`] has something to do.
    pub fn set_waker(&self, w: Box<dyn Fn() + Send>) {
        self.state.borrow().inbox.set_waker(w);
    }

    /// Requests the page made that have had no answer yet.
    pub fn requests_waiting(&self) -> usize {
        self.state.borrow().inbox.waiting()
    }

    /// Milliseconds until the page's next timer is due; None if it has none.
    pub fn next_timer(&self) -> Option<f64> {
        let real = self.started.elapsed().as_secs_f64() * 1000.0 + 1000.0;
        self.interp.timers.iter().map(|t| t.due).fold(None, |a: Option<f64>, d| Some(a.map_or(d, |a| a.min(d)))).map(|d| (d - real).max(0.0))
    }

    /// Lets the page's clock catch up with real time (timers, animations).
    pub fn tick(&mut self) {
        self.pump();
        let real = self.started.elapsed().as_secs_f64() * 1000.0 + 1000.0;
        if real > self.interp.now {
            let ms = real - self.interp.now;
            self.settle(ms);
        } else {
            self.observe();
        }
    }

    pub fn has_timers(&self) -> bool {
        !self.interp.timers.is_empty()
    }

    /// A click on a node (from hit testing a snapshot).
    pub fn click(&mut self, node: NodeId) {
        self.interp.reset_steps(self.budget);
        let target = {
            let s = self.state.borrow();
            if node as usize >= s.dom.nodes.len() {
                return;
            }
            // Text isn't an event target: its element is.
            if matches!(s.dom.nodes[node as usize].data, Data::Text(_)) { s.dom.parent(node) } else { node }
        };
        let i = &mut self.interp;
        for ty in ["pointerdown", "mousedown", "pointerup", "mouseup"] {
            fire(i, &self.state, target, ty, true);
        }
        let ev = make_event(i, &self.state, "click", true, true);
        let _ = i.set(&ev, "button", Value::Num(0.0));
        let _ = i.set(&ev, "detail", Value::Num(1.0));
        dispatch_click(i, &self.state, target, &ev);
        let focusable = {
            let s = self.state.borrow();
            closest(&s.dom, target, |d, n| matches!(d.tag(n), Some("input" | "textarea" | "select" | "button" | "a")))
        };
        if focusable.is_none() {
            focus(&mut self.interp, &self.state, None);
        }
        self.interp.run_microtasks();
        self.settle(50.0);
    }

    /// Typed text goes into the focused field.
    pub fn type_text(&mut self, text: &str) {
        self.interp.reset_steps(self.budget);
        let Some(f) = self.state.borrow().focus else { return };
        if !is_text_field(&self.state.borrow().dom, f) {
            return;
        }
        for c in text.chars() {
            let i = &mut self.interp;
            let ev = make_event(i, &self.state, "keydown", true, true);
            let _ = i.set(&ev, "key", str_val(&c.to_string()));
            if !dispatch(i, &self.state, f, &ev) {
                continue;
            }
            {
                let mut s = self.state.borrow_mut();
                let mut v: Vec<char> = field_value(&s.dom, f).chars().collect();
                let at = s.caret.min(v.len());
                v.insert(at, c);
                set_field_value(&mut s.dom, f, &v.into_iter().collect::<String>());
                s.caret = at + 1;
                s.generation += 1;
            }
            let ev = make_event(i, &self.state, "input", true, false);
            let _ = i.set(&ev, "data", str_val(&c.to_string()));
            let _ = i.set(&ev, "inputType", str_val("insertText"));
            dispatch(i, &self.state, f, &ev);
            let ev = make_event(i, &self.state, "keyup", true, true);
            let _ = i.set(&ev, "key", str_val(&c.to_string()));
            dispatch(i, &self.state, f, &ev);
        }
        self.settle(50.0);
    }

    /// A special key: "Backspace", "Delete", "Enter", "Tab", "Escape", the arrows, "Home" or "End".
    pub fn key(&mut self, key: &str) {
        self.interp.reset_steps(self.budget);
        let target = {
            let s = self.state.borrow();
            s.focus.or_else(|| s.dom.find("body")).unwrap_or(ROOT)
        };
        let i = &mut self.interp;
        let ev = make_event(i, &self.state, "keydown", true, true);
        let _ = i.set(&ev, "key", str_val(key));
        let _ = i.set(&ev, "code", str_val(key));
        let _ = i.set(&ev, "keyCode", Value::Num(match key {
            "Enter" => 13.0,
            "Backspace" => 8.0,
            "Tab" => 9.0,
            "Escape" => 27.0,
            "ArrowLeft" => 37.0,
            "ArrowUp" => 38.0,
            "ArrowRight" => 39.0,
            "ArrowDown" => 40.0,
            "Delete" => 46.0,
            "Home" => 36.0,
            "End" => 35.0,
            _ => 0.0,
        }));
        if dispatch(i, &self.state, target, &ev) {
            let field = self.state.borrow().focus.filter(|&f| is_text_field(&self.state.borrow().dom, f));
            match (key, field) {
                ("Backspace" | "Delete", Some(f)) => {
                    let changed = {
                        let mut s = self.state.borrow_mut();
                        let mut v: Vec<char> = field_value(&s.dom, f).chars().collect();
                        let at = s.caret.min(v.len());
                        let gone = if key == "Backspace" { at.checked_sub(1) } else { (at < v.len()).then_some(at) };
                        if let Some(k) = gone {
                            v.remove(k);
                            set_field_value(&mut s.dom, f, &v.into_iter().collect::<String>());
                            s.caret = k;
                            s.generation += 1;
                        }
                        gone.is_some()
                    };
                    if changed {
                        let ev = make_event(i, &self.state, "input", true, false);
                        let _ = i.set(&ev, "inputType", str_val(if key == "Backspace" { "deleteContentBackward" } else { "deleteContentForward" }));
                        dispatch(i, &self.state, f, &ev);
                    }
                }
                ("ArrowLeft" | "ArrowRight" | "Home" | "End" | "ArrowUp" | "ArrowDown", Some(f)) => {
                    let mut s = self.state.borrow_mut();
                    let v: Vec<char> = field_value(&s.dom, f).chars().collect();
                    let at = s.caret.min(v.len());
                    // Up and Down move a line in a textarea (to its start or end in a single-line field).
                    let line_start = v[..at].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
                    let line_end = v[at..].iter().position(|&c| c == '\n').map(|p| at + p).unwrap_or(v.len());
                    s.caret = match key {
                        "ArrowLeft" => at.saturating_sub(1),
                        "ArrowRight" => (at + 1).min(v.len()),
                        "Home" => line_start,
                        "End" => line_end,
                        "ArrowUp" => match line_start.checked_sub(1) {
                            Some(prev_end) => {
                                let prev_start = v[..prev_end].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
                                (prev_start + (at - line_start)).min(prev_end)
                            }
                            None => 0,
                        },
                        _ => match v[line_end..].first() {
                            Some('\n') => {
                                let next_start = line_end + 1;
                                let next_end = v[next_start..].iter().position(|&c| c == '\n').map(|p| next_start + p).unwrap_or(v.len());
                                (next_start + (at - line_start)).min(next_end)
                            }
                            _ => v.len(),
                        },
                    };
                    s.generation += 1;
                }
                ("Enter", Some(f)) => {
                    let (is_area, form) = {
                        let s = self.state.borrow();
                        (s.dom.tag(f) == Some("textarea"), closest(&s.dom, f, |d, n| d.tag(n) == Some("form")))
                    };
                    if is_area {
                        {
                            let mut s = self.state.borrow_mut();
                            let mut v: Vec<char> = field_value(&s.dom, f).chars().collect();
                            let at = s.caret.min(v.len());
                            v.insert(at, '\n');
                            set_field_value(&mut s.dom, f, &v.into_iter().collect::<String>());
                            s.caret = at + 1;
                            s.generation += 1;
                        }
                        fire(i, &self.state, f, "input", true);
                    } else {
                        fire(i, &self.state, f, "change", true);
                        if let Some(form) = form {
                            submit(i, &self.state, form, None);
                        }
                    }
                }
                ("Tab", _) => {
                    let next = {
                        let s = self.state.borrow();
                        let fields: Vec<NodeId> = descendants(&s.dom, ROOT).into_iter().filter(|&n| is_text_field(&s.dom, n)).collect();
                        let at = s.focus.and_then(|f| fields.iter().position(|&x| x == f)).map(|p| p + 1).unwrap_or(0);
                        fields.get(at % fields.len().max(1)).copied()
                    };
                    focus(i, &self.state, next);
                }
                ("Escape", _) => focus(i, &self.state, None),
                _ => {}
            }
        }
        let ev = make_event(i, &self.state, "keyup", true, true);
        let _ = i.set(&ev, "key", str_val(key));
        dispatch(i, &self.state, target, &ev);
        self.settle(50.0);
    }

    /// A `<select>` the person clicked, once, with its options for a menu.
    pub fn take_menu(&mut self) -> Option<(NodeId, Vec<MenuItem>)> {
        let n = self.state.borrow_mut().menu.take()?;
        let s = self.state.borrow();
        let chosen = crate::forms::selected_option(&s.dom, n);
        let mut items = Vec::new();
        fn walk(dom: &Dom, id: NodeId, chosen: Option<NodeId>, group_off: bool, out: &mut Vec<MenuItem>) {
            for &c in dom.children(id) {
                match dom.tag(c) {
                    Some("option") => out.push(MenuItem {
                        label: dom.attr(c, "label").map(str::to_string).unwrap_or_else(|| dom.text(c).split_whitespace().collect::<Vec<_>>().join(" ")),
                        disabled: group_off || dom.attr(c, "disabled").is_some(),
                        selected: Some(c) == chosen,
                        header: false,
                    }),
                    Some("optgroup") => {
                        out.push(MenuItem { label: dom.attr(c, "label").unwrap_or("").to_string(), disabled: true, selected: false, header: true });
                        walk(dom, c, chosen, group_off || dom.attr(c, "disabled").is_some(), out);
                    }
                    _ => {}
                }
            }
        }
        walk(&s.dom, n, chosen, false, &mut items);
        Some((n, items))
    }

    /// The person picked the `index`th option (counting options only, not group headers).
    pub fn choose(&mut self, select: NodeId, index: usize) {
        self.interp.reset_steps(self.budget);
        let changed = {
            let mut s = self.state.borrow_mut();
            if s.dom.tag(select) != Some("select") {
                return;
            }
            let options: Vec<NodeId> = descendants(&s.dom, select).into_iter().filter(|&o| s.dom.tag(o) == Some("option")).collect();
            let Some(&pick) = options.get(index) else { return };
            if s.dom.attr(pick, "disabled").is_some() {
                return;
            }
            let before = crate::forms::selected_option(&s.dom, select);
            for &o in &options {
                s.dom.live.entry(o).or_default().selected = Some(o == pick);
            }
            s.generation += 1;
            before != Some(pick)
        };
        if changed {
            fire(&mut self.interp, &self.state, select, "input", true);
            fire(&mut self.interp, &self.state, select, "change", true);
        }
        self.settle(50.0);
    }

    /// The pointer is over `node` (or has left the page): fires mouseover/out
    /// and enter/leave, and tells whether a `:hover` style changed (so the page
    /// needs laying out again).
    pub fn hover(&mut self, node: Option<NodeId>) -> bool {
        let node = {
            let s = self.state.borrow();
            node.filter(|&n| (n as usize) < s.dom.nodes.len()).map(|n| if matches!(s.dom.nodes[n as usize].data, Data::Text(_)) { s.dom.parent(n) } else { n })
        };
        let old = self.state.borrow().hover;
        if old == node {
            return false;
        }
        self.interp.reset_steps(self.budget);
        let (old_chain, new_chain) = {
            let s = self.state.borrow();
            (old.map(|n| element_chain(&s.dom, n)).unwrap_or_default(), node.map(|n| element_chain(&s.dom, n)).unwrap_or_default())
        };
        let i = &mut self.interp;
        if let Some(o) = old.filter(|&o| connected(&self.state.borrow().dom, o)) {
            for ty in ["pointerout", "mouseout"] {
                fire(i, &self.state, o, ty, true);
            }
            for &n in old_chain.iter().filter(|n| !new_chain.contains(n)) {
                fire(i, &self.state, n, "mouseleave", false);
            }
        }
        self.state.borrow_mut().hover = node;
        if let Some(n) = node {
            for ty in ["pointerover", "mouseover"] {
                fire(i, &self.state, n, ty, true);
            }
            for &x in new_chain.iter().rev().filter(|x| !old_chain.contains(x)) {
                fire(i, &self.state, x, "mouseenter", false);
            }
        }
        let matters = self.hover_matters(&old_chain, &new_chain);
        if matters {
            self.state.borrow_mut().generation += 1;
        }
        self.settle(20.0);
        matters
    }

    /// Would moving the hover from `old` to `new` change what any `:hover` rule matches?
    fn hover_matters(&mut self, old: &[NodeId], new: &[NodeId]) -> bool {
        let rules = {
            let mut s = self.state.borrow_mut();
            let all = crate::ordered_sheets(&s.dom, &s.sheets);
            let key = all.iter().map(|t| t.len()).sum::<usize>() ^ (all.len() << 48);
            match &s.hover_rules {
                Some((k, r)) if *k == key => r.clone(),
                _ => {
                    let r = Rc::new(style::hover_selectors(&all, &s.env));
                    s.hover_rules = Some((key, r.clone()));
                    r
                }
            }
        };
        if rules.is_empty() {
            return false;
        }
        let changed: Vec<NodeId> = old.iter().filter(|n| !new.contains(n)).chain(new.iter().filter(|n| !old.contains(n))).copied().collect();
        let mut s = self.state.borrow_mut();
        let dom = &mut s.dom;
        // A :hover rule can only change for the elements that changed state and what's inside them.
        let mut affected: Vec<NodeId> = Vec::new();
        for &c in &changed {
            affected.push(c);
            affected.extend(descendants(dom, c).into_iter().filter(|&n| dom.tag(n).is_some()));
            if affected.len() > 20_000 {
                return true;
            }
        }
        let mut seen = std::collections::HashSet::new();
        affected.retain(|n| seen.insert(*n));
        let matched = |dom: &Dom| -> Vec<bool> { affected.iter().flat_map(|&n| rules.iter().map(move |r| (n, r))).map(|(n, r)| style::matches(dom, n, r)).collect() };
        let mark = |dom: &mut Dom, chain: &[NodeId], on: bool| {
            for &n in chain {
                if on {
                    set_attr(dom, n, css::STATE_HOVER, "");
                } else {
                    remove_attr(dom, n, css::STATE_HOVER);
                }
            }
        };
        mark(dom, old, true);
        let before = matched(dom);
        mark(dom, old, false);
        mark(dom, new, true);
        let after = matched(dom);
        mark(dom, new, false);
        before != after
    }

    /// What a `<canvas>` has drawn (None if it has no 2D context yet).
    fn canvas(&mut self, node: NodeId) -> Option<std::sync::Arc<crate::canvas::Canvas>> {
        canvas_run::snapshot(&mut self.interp, &self.state, node)
    }

    /// Whether the page moved to a `#fragment` since the last call (so the app scrolls to it).
    pub fn take_anchor_scroll(&mut self) -> bool {
        std::mem::take(&mut self.state.borrow_mut().scroll_to_anchor)
    }

    /// Where the page asked to go (a link, a form, `location.href = …`), once.
    pub fn take_navigation(&mut self) -> Option<Navigation> {
        self.state.borrow_mut().navigate.take()
    }

    /// What scripts printed, and their uncaught errors, since the last call.
    pub fn take_console(&mut self) -> Vec<String> {
        let mut out = std::mem::take(&mut self.interp.output);
        out.extend(self.interp.errors.drain(..).map(|e| format!("Uncaught {e}")));
        out
    }

    pub fn generation(&self) -> u64 {
        self.state.borrow().generation
    }

    pub fn focused(&self) -> Option<NodeId> {
        self.state.borrow().focus
    }

    /// The document, laid out-ready: in document order, form controls filled in.
    pub fn snapshot(&mut self) -> Snapshot {
        flush(&mut self.interp, &self.state);
        let (mut snap, canvas_nodes) = snapshot_of(&self.state.borrow());
        for (copy, orig) in canvas_nodes {
            if let Some(c) = self.canvas(orig) {
                snap.canvases.insert(crate::canvas::src_for(copy), c);
            }
        }
        snap
    }
}

/// A copy of the document to style and lay out (without canvas pixels),
/// and the (copy, original) pairs of its canvases.
fn snapshot_of(s: &State) -> (Snapshot, Vec<(NodeId, NodeId)>) {
    {
        let mut dom = Dom { nodes: vec![Node { parent: ROOT, children: Vec::new(), data: Data::Document }], ns: Default::default(), attr_ns: Default::default(), contents: Default::default(), log: None, live: Default::default(), shadow: Default::default(), scroll: Default::default(), version: (0, 0) };
        let mut map = vec![ROOT];
        // Interaction states, marked on the copy for `:hover`, `:focus`, `:focus-within` and `:target`.
        let mut marks: HashMap<NodeId, Vec<&'static str>> = HashMap::new();
        if let Some(h) = s.hover.filter(|&h| connected(&s.dom, h)) {
            for n in element_chain(&s.dom, h) {
                marks.entry(n).or_default().push(css::STATE_HOVER);
            }
        }
        if let Some(f) = s.focus.filter(|&f| connected(&s.dom, f)) {
            marks.entry(f).or_default().push(css::STATE_FOCUS);
            for n in element_chain(&s.dom, f) {
                marks.entry(n).or_default().push(css::STATE_FOCUS_WITHIN);
            }
        }
        if let Some(frag) = s.url.split_once('#').map(|(_, f)| percent_decode(f)).filter(|f| !f.is_empty()) {
            if let Some(t) = anchor_target(&s.dom, &frag) {
                marks.entry(t).or_default().push(css::STATE_TARGET);
            }
        }
        struct Copy<'a> {
            src: &'a Dom,
            marks: &'a HashMap<NodeId, Vec<&'static str>>,
            focus: Option<NodeId>,
            focus_copy: Option<NodeId>,
            /// (copy, original) for each canvas.
            canvases: Vec<(NodeId, NodeId)>,
            adopted: &'a HashMap<NodeId, Vec<String>>,
            /// The hosts whose shadow trees are being copied, innermost last.
            hosts: Vec<HostCtx>,
            /// The tree scope being copied (0: the document), and each set of
            /// shadow tree sheets' scope (trees with the same sheets share one).
            scope: u32,
            groups: HashMap<String, u32>,
            scoped: Vec<(String, u32)>,
        }
        struct HostCtx {
            src: NodeId,
            copy: NodeId,
            outer: u32,
            /// Slot names already given their nodes (the first slot of a name gets them).
            used: Vec<String>,
        }
        /// A shadow tree's sheets: its `<style>`s in order, then its adopted sheets.
        fn sheet_text(dom: &Dom, root: NodeId, adopted: &HashMap<NodeId, Vec<String>>) -> String {
            let mut out = String::new();
            let mut stack: Vec<NodeId> = dom.children(root).iter().rev().copied().collect();
            while let Some(n) = stack.pop() {
                match dom.tag(n) {
                    Some("style") => {
                        if dom.attr(n, "disabled").is_none() {
                            out.push_str(&dom.text(n));
                            out.push('\n');
                        }
                        continue;
                    }
                    Some("template") => continue,
                    _ => {}
                }
                stack.extend(dom.children(n).iter().rev());
            }
            for t in adopted.get(&root).into_iter().flatten() {
                out.push_str(t);
                out.push('\n');
            }
            out
        }
        /// The slot a host's child goes in (None: none, as a comment).
        fn slot_name(dom: &Dom, n: NodeId) -> Option<&str> {
            match &dom.nodes[n as usize].data {
                Data::Element { .. } => Some(dom.attr(n, "slot").unwrap_or("")),
                Data::Text(_) | Data::CData(_) => Some(""),
                _ => None,
            }
        }
        fn copy(c: &mut Copy, sid: NodeId, dst: &mut Dom, parent: NodeId, map: &mut Vec<NodeId>) {
            let data = match &c.src.nodes[sid as usize].data {
                Data::Element { name, .. } if name.starts_with('#') => return,
                Data::Element { name, attrs } => {
                    let mut attrs = attrs.clone();
                    if let Some(m) = c.marks.get(&sid) {
                        attrs.extend(m.iter().map(|k| (k.to_string().into(), String::new().into())));
                    }
                    Data::Element { name: name.clone(), attrs }
                }
                // To render, a CDATA section is text (a style sheet's, often).
                Data::Text(t) | Data::CData(t) => Data::Text(t.clone()),
                Data::Document | Data::Comment(_) | Data::Doctype { .. } | Data::Pi { .. } => return,
            };
            let id = dst.nodes.len() as NodeId;
            dst.nodes.push(Node { parent, children: Vec::new(), data });
            dst.nodes[parent as usize].children.push(id);
            map.push(sid);
            if c.scope != 0 {
                dst.shadow.scope.insert(id, c.scope);
            }
            if c.focus == Some(sid) {
                c.focus_copy = Some(id);
            }
            if let Some(ns) = c.src.ns.get(&sid) {
                dst.ns.insert(id, ns.clone());
            }
            if let Some(l) = c.src.live.get(&sid) {
                dst.live.insert(id, l.clone());
            }
            if let Some(&o) = c.src.scroll.get(&sid) {
                dst.scroll.insert(id, o);
            }
            if c.src.tag(sid) == Some("canvas") {
                c.canvases.push((id, sid));
            }
            // A shadow host shows its shadow tree, its children going in the tree's slots.
            if let Some(&root) = c.src.shadow.roots.get(&sid) {
                let text = sheet_text(c.src, root, c.adopted);
                let k = match c.groups.get(&text) {
                    Some(&k) => k,
                    None => {
                        let k = c.groups.len() as u32 + 1;
                        if !text.trim().is_empty() {
                            c.scoped.push((text.clone(), k));
                        }
                        c.groups.insert(text, k);
                        k
                    }
                };
                dst.shadow.host_scope.insert(id, k);
                c.hosts.push(HostCtx { src: sid, copy: id, outer: c.scope, used: Vec::new() });
                let outer = std::mem::replace(&mut c.scope, k);
                for &ch in c.src.children(root) {
                    copy(c, ch, dst, id, map);
                }
                c.scope = outer;
                c.hosts.pop();
                return;
            }
            if c.scope != 0 && c.src.tag(sid) == Some("slot") && !c.hosts.is_empty() {
                let name = c.src.attr(sid, "name").unwrap_or("").to_string();
                let top = c.hosts.last_mut().expect("a host");
                let assigned: Vec<NodeId> = if top.used.contains(&name) {
                    Vec::new()
                } else {
                    top.used.push(name.clone());
                    c.src.children(top.src).iter().copied().filter(|&n| slot_name(c.src, n) == Some(name.as_str())).collect()
                };
                if !assigned.is_empty() {
                    // (Slotted nodes are the outer tree's, and its slots theirs.)
                    let ctx = c.hosts.pop().expect("a host");
                    let inner = std::mem::replace(&mut c.scope, ctx.outer);
                    for a in assigned {
                        let at = dst.nodes.len() as NodeId;
                        copy(c, a, dst, id, map);
                        if (at as usize) < dst.nodes.len() {
                            dst.shadow.sel_parent.insert(at, ctx.copy);
                        }
                    }
                    c.scope = inner;
                    c.hosts.push(ctx);
                    return;
                }
            }
            for &k in c.src.children(sid) {
                copy(c, k, dst, id, map);
            }
        }
        let mut cp = Copy { src: &s.dom, marks: &marks, focus: s.focus, focus_copy: None, canvases: Vec::new(), adopted: &s.adopted, hosts: Vec::new(), scope: 0, groups: HashMap::new(), scoped: Vec::new() };
        for &c in s.dom.children(ROOT) {
            copy(&mut cp, c, &mut dom, ROOT, &mut map);
        }
        let caret = match (cp.focus_copy, s.focus) {
            (Some(copy), Some(f)) if is_text_field(&s.dom, f) => Some((copy, s.caret.min(field_value(&s.dom, f).chars().count()))),
            _ => None,
        };
        let before = dom.nodes.len();
        crate::forms::prepare_with(&mut dom, caret);
        // What form controls added maps to the control.
        for k in before..dom.nodes.len() {
            let mut p = dom.nodes[k].parent as usize;
            while p >= before {
                p = dom.nodes[p].parent as usize;
            }
            map.push(map[p]);
        }
        let title = dom.find("title").map(|t| dom.text(t).split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
        let (url, generation, canvas_nodes) = (s.url.clone(), s.generation, std::mem::take(&mut cp.canvases));
        (Snapshot { dom, scoped: cp.scoped, canvases: HashMap::new(), map, title, url, generation }, canvas_nodes)
    }
}

/// Renders a snapshot: the document's own `<style>`s plus `sheets`.
pub fn render_snapshot(snap: &Snapshot, sheets: &[String], env: Env, fonts: &dyn crate::Fonts, images: &dyn crate::Images) -> crate::Page {
    let all = crate::ordered_sheets(&snap.dom, sheets);
    let styled = style::compute_scoped(&snap.dom, &all, &snap.scoped, &env);
    crate::layout::layout(&snap.dom, &styled, env.width, env.height, fonts, images)
}

/// Fetches a web font's first source Canard can read and adds it; false if none would load.
fn load_font(st: &S, family: &str, weight: (u16, u16), italic: bool, sources: &[String], base: &str) -> bool {
    for src in sources {
        let url = resolve_url(base, src);
        let key = format!("{family}\u{0}{}-{}{}\u{0}{url}", weight.0, weight.1, italic as u8);
        if let Some(&ok) = st.borrow().font_files.get(&key) {
            if ok {
                return true;
            }
            continue;
        }
        let bytes = match volant_core::base64::data_url(&url) {
            Some((_, b)) => Some(b),
            None => {
                let (host, page) = {
                    let s = st.borrow();
                    (s.host.clone(), s.url.clone())
                };
                host.get_as(&url, &page, Dest::Font).filter(|r| r.success()).map(|r| r.body)
            }
        };
        let ok = bytes.is_some_and(|b| crate::fonts::add_file(family, weight, italic, &b));
        st.borrow_mut().font_files.insert(key, ok);
        if ok {
            return true;
        }
    }
    false
}

/// The `<link rel=stylesheet>` URLs of a document, absolute, in order, with their media.
/// The root of the tree a node is in: a document, or a node out of any.
fn tree_root(dom: &Dom, mut n: NodeId) -> NodeId {
    if (n as usize) >= dom.nodes.len() {
        return ROOT;
    }
    loop {
        let p = dom.parent(n);
        if p == n {
            return n;
        }
        n = p;
    }
}

fn in_template(dom: &Dom, mut n: NodeId) -> bool {
    loop {
        let p = dom.parent(n);
        if p == n {
            return false;
        }
        if dom.tag(p) == Some("template") {
            return true;
        }
        n = p;
    }
}

pub fn stylesheet_links(dom: &Dom, base: &str) -> Vec<(String, String)> {
    descendants(dom, ROOT)
        .into_iter()
        .filter(|&n| crate::is_stylesheet_link(dom, n) && !in_template(dom, n))
        .filter_map(|n| dom.attr(n, "href").map(|h| (resolve_url(base, h), dom.attr(n, "media").unwrap_or("").to_string())))
        .collect()
}

mod canvas_run;
mod net;
mod storage;
pub use net::{Net, Part};
pub use storage::Site;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod selector_syntax_tests {
    use super::selector_syntax_error;

    #[test]
    fn valid_selectors_pass() {
        for sel in [
            "a[href^=\"http\"]", "div > p:not(.x)", "input[type=checkbox]:checked", "[data-foo]", "li:nth-child(2n+1)", "*", ":is(a, b) > c", ".a\\:b",
            "#\\31 23", "[data-x=\"a,b\"]", "a:has(> img)", "::-webkit-scrollbar", "div::after", ":root", "[lang|=en]", ".foo-bar_baz", "html[dir=\"rtl\"] .x",
            "a[href$=\".pdf\" i]", "#id.class[attr]:hover::before", "body *", "tr:nth-of-type(odd)", ".a ~ .b + .c > .d", ":host(.x)", "div:not([hidden])",
            "[aria-expanded='true']", "a:not(:first-child)", "[class*=\"col-\"]", "input:-webkit-autofill", ".grid--2", "*|div", "|div", "div, span", "-x", "--y",
            "a:before", "x-foo", "[ data-a = b ]", "é", ".日本", "div:where(.a, .b)", "a:-moz-any-link", "rect", ":scope > li", "a>b", "a+b~c",
        ] {
            assert!(!selector_syntax_error(sel), "{sel} flagged");
        }
    }

    #[test]
    fn invalid_selectors_fail() {
        for sel in [
            "", " ", "div,", ",div", ">", ">*", "div >", "div ~~ p", "div ++ p", "div % p", "#", ".", ".5cm", "..test", ".foo..quux", ".bar.", "ns|div", "[",
            "]", "(", ")", "{", "}", "[*=test]", "[*|*=test]", ":example", "::example", "div:linkexample", ":::before", "^|div", "$|div", "[class= space unquoted ]",
            "<", "div::",
        ] {
            assert!(selector_syntax_error(sel), "{sel:?} not flagged");
        }
    }
}
