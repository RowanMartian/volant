//! The macOS shell.
//!
//! All browser state lives in one [`Browser`] value owned by the main thread.
//! AppKit and WebKit call back into us from the run loop. Those callbacks use
//! [`with`], which runs the closure right away, or queues it for the next turn of
//! the run loop if the state is already in use (WebKit sometimes notifies
//! synchronously while we're in the middle of changing a web view).

pub mod actions;
pub mod anim;
pub mod bar;
pub mod blocking;
pub mod command;
pub mod crypto;
mod delegate;
pub mod find;
pub mod glass;
pub mod help;
pub mod images;
pub mod jet;
pub mod switcher;
pub mod lights;
mod menu;
pub mod system;
pub mod tabs;
pub mod theme;
pub mod ui;
pub mod updater;
mod views;
pub mod net;
pub mod pages;
mod palette;
mod sheet;
mod smoke;
mod smoke_glass;
mod smoke_tabs;
pub mod vault;
mod water;
pub mod web;

use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSImage, NSWindow};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use objc2_web_kit::{WKWebViewConfiguration, WKWebsiteDataStore};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use volant_core::history::History;
use volant_core::store::{Settings, Spaces};
use volant_core::tabs::{SpaceId, TabId, Tabs};

use crate::shared::{instant, locker, logins, mail, notes, sleep, stash, weather};
pub use crate::{COMMIT, VERSION};

pub struct Paths {
    #[allow(dead_code)]
    pub data: PathBuf,
    pub settings: PathBuf,
    pub session: PathBuf,
    pub history: PathBuf,
    pub favorites: PathBuf,
    pub bookmarks: PathBuf,
    pub spaces: PathBuf,
    pub downloads: PathBuf,
}

impl Paths {
    fn new() -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
        let data = std::env::var_os("VOLANT_DATA_DIR").map(PathBuf::from).unwrap_or_else(|| home.join("Library/Application Support/Volant"));
        let _ = std::fs::create_dir_all(&data);
        Self {
            settings: data.join("settings.txt"),
            session: data.join("session.txt"),
            history: data.join("history.log"),
            favorites: data.join("favorites.txt"),
            bookmarks: data.join("bookmarks.txt"),
            spaces: data.join("spaces.txt"),
            downloads: home.join("Downloads"),
            data,
        }
    }
}

pub struct Download {
    pub obj: Retained<objc2_web_kit::WKDownload>,
    pub name: String,
    pub path: PathBuf,
    pub done: bool,
    pub failed: bool,
    pub finished_at: u64,
}

pub struct Browser {
    pub mtm: MainThreadMarker,
    pub window: Retained<NSWindow>,
    pub ui: ui::Ui,
    pub tabs: Tabs,
    /// Live web views. Sleeping tabs have none.
    pub webs: HashMap<TabId, web::WebTab>,
    pub history: History,
    pub settings: Settings,
    pub spaces: Spaces,
    /// Cookies and data of the spaces that have been opened (but the first, which has the usual ones).
    pub stores: HashMap<SpaceId, Retained<WKWebsiteDataStore>>,
    pub favorites: volant_core::store::Favorites,
    pub bookmarks: volant_core::bookmarks::Bookmarks,
    /// What the address pill says for a moment.
    pub says: Option<&'static str>,
    pub weather: weather::Cache,
    pub update: updater::State,
    pub paths: Paths,
    pub config: Retained<WKWebViewConfiguration>,
    pub delegate: Retained<delegate::Delegate>,
    pub web_delegate: Retained<web::WebDelegate>,
    pub icons: HashMap<String, Retained<NSImage>>,
    pub icon_requests: std::collections::HashSet<String>,
    pub command: command::CommandBar,
    pub find: find::FindBar,
    pub jet: jet::State,
    pub downloads: Vec<Download>,
    pub blocking: blocking::State,
    pub sleep: sleep::State,
    pub flights: crate::shared::flights::Flights,
    pub instant: instant::State,
    pub logins: logins::State,
    pub locker: locker::State,
    pub mail: mail::State,
    pub notes: notes::State,
    pub stash: stash::State,
    pub session_dirty: bool,
}

thread_local! {
    /// How long after the process started the window appeared.
    pub static SHOWN: std::cell::Cell<Option<std::time::Duration>> = const { std::cell::Cell::new(None) };
    static STATE: RefCell<Option<Browser>> = const { RefCell::new(None) };
    static PENDING_URLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Runs `f` with the browser state now if it's free, otherwise on the next turn of the run loop.
pub fn with(f: impl FnOnce(&mut Browser) + 'static) {
    let f = STATE.with(|s| match s.try_borrow_mut() {
        Ok(mut g) => match g.as_mut() {
            Some(b) => {
                f(b);
                None
            }
            None => None,
        },
        Err(_) => Some(f),
    });
    if let Some(f) = f {
        later(move || with(f));
    }
}

/// Like [`with`], but returns a value and gives up (returning `None`) if the state is busy.
pub fn try_with<R>(f: impl FnOnce(&mut Browser) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

struct MainOnly<F>(F);
// SAFETY: only ever constructed on the main thread and run on the main queue.
unsafe impl<F> Send for MainOnly<F> {}

/// Queues `f` to run on the main thread after the current event.
pub fn later(f: impl FnOnce() + 'static) {
    let job = MainOnly(f);
    dispatch2::DispatchQueue::main().exec_async(move || {
        let job = job;
        (job.0)()
    });
}

/// Runs `f` on the main thread after `secs` seconds, without a timer or thread.
pub fn after(secs: f64, f: impl FnOnce() + 'static) {
    let job = MainOnly(f);
    let when = dispatch2::DispatchTime::try_from(std::time::Duration::from_secs_f64(secs)).unwrap_or(dispatch2::DispatchTime::NOW);
    let _ = dispatch2::DispatchQueue::main().after(when, move || {
        let job = job;
        (job.0)()
    });
}

/// Notes that the open tabs changed; they're written to disk shortly after,
/// once, however many changes arrive in between.
pub fn mark_dirty(b: &mut Browser) {
    if !b.session_dirty {
        b.session_dirty = true;
        after(1.5, || with(actions::save_session));
    }
}

/// Ends Volant once what's running now is done.
pub fn quit() {
    later(|| {
        if let Some(mtm) = MainThreadMarker::new() {
            NSApplication::sharedApplication(mtm).terminate(None);
        }
    });
}

/// Runs `f` on the main thread from any thread.
pub fn on_main(f: impl FnOnce() + Send + 'static) {
    dispatch2::DispatchQueue::main().exec_async(f);
}

pub fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

pub fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w.max(0.0), h.max(0.0)))
}

pub fn now() -> u64 {
    volant_core::now()
}

pub fn run() {
    // The updater's helper: finish an update and exit, without starting the app.
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--finish-update") {
        std::process::exit(updater::finish_update(&args[2..]));
    }
    let mtm = MainThreadMarker::new().expect("Volant must start on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    let delegate = delegate::Delegate::new(mtm);
    app.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(&*delegate)));
    // The delegate must outlive the run loop; NSApplication only holds it weakly.
    std::mem::forget(delegate.clone());
    app.run();
}

/// Called once AppKit has finished launching.
pub fn start(delegate: Retained<delegate::Delegate>, mtm: MainThreadMarker) {
    let paths = Paths::new();
    let data = paths.data.clone();
    std::thread::spawn(move || crate::shared::files::forget_old_engine(&data));
    let settings = Settings::load(&paths.settings);
    let history = History::open(&paths.history);
    let favorites = volant_core::store::Favorites::load(&paths.favorites);
    let bookmarks = volant_core::bookmarks::Bookmarks::load(&paths.bookmarks);
    let spaces = Spaces::load(&paths.spaces);
    theme::apply_appearance(settings.appearance, mtm);

    let web_delegate = web::WebDelegate::new(mtm);
    let config = web::make_config(&web_delegate, mtm);
    blocking::set_switches(&config, settings.canard);
    let window = ui::make_window(&delegate, mtm);
    let ui = ui::Ui::build(&window, &delegate, mtm);
    let browser = Browser {
        mtm,
        window,
        ui,
        tabs: Tabs::new(),
        webs: HashMap::new(),
        history,
        settings,
        spaces,
        stores: HashMap::new(),
        favorites,
        bookmarks,
        says: None,
        weather: Default::default(),
        update: Default::default(),
        paths,
        config,
        delegate,
        web_delegate,
        icons: HashMap::new(),
        icon_requests: Default::default(),
        command: command::CommandBar::new(mtm),
        find: find::FindBar::new(mtm),
        jet: jet::State::new(mtm),
        downloads: Vec::new(),
        blocking: Default::default(),
        sleep: Default::default(),
        flights: Default::default(),
        instant: Default::default(),
        logins: Default::default(),
        locker: Default::default(),
        mail: Default::default(),
        notes: Default::default(),
        stash: Default::default(),
        session_dirty: false,
    };
    STATE.with(|s| *s.borrow_mut() = Some(browser));

    // Show the window first; starting WebKit for the first tab can wait one
    // turn of the run loop, so the window is on screen as early as possible.
    with(|b| {
        command::attach(b);
        find::attach(b);
        switcher::attach(b);
        menu::install(b);
        anim::refresh(b);
        glass::refresh(b);
        theme::refresh(b);
        lights::hold(&b.window, &b.delegate);
        ui::layout(b);
        b.window.makeKeyAndOrderFront(None);
        SHOWN.with(|t| t.set(crate::STARTED.get().map(|s| s.elapsed())));
    });
    later(|| {
        with(|b| {
            actions::restore(b);
            blocking::init(b);
            crate::shared::spaces::tidy(b);
            ui::layout(b);
            delegate::start_timers(b);
            web::watch_slider(b);
            updater::schedule(b);
            if std::env::args().any(|a| a == "--smoke-test") {
                delegate::smoke_test(b);
            }
            if std::env::args().any(|a| a == "--ublock-selftest") {
                crate::shared::selftest::start(b);
            }
            if std::env::args().any(|a| a == "--canard-selftest") {
                crate::shared::enginetest::start(b);
            }
            // CI: install the latest release over this copy, end to end, without asking.
            if std::env::args().any(|a| a == "--install-update") {
                updater::install(b);
            }
        })
    });
    // `Volant https://a.com https://b.com` opens those pages, like other browsers.
    for arg in std::env::args().skip(1).filter(|a| a.starts_with("http://") || a.starts_with("https://")) {
        PENDING_URLS.with(|p| p.borrow_mut().push(arg));
    }
    let pending: Vec<String> = PENDING_URLS.with(|p| std::mem::take(&mut *p.borrow_mut()));
    for url in pending {
        later(move || with(move |b| actions::open_external(b, &url)));
    }
    #[allow(deprecated)]
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
}

/// URLs handed to us before the browser finished starting.
pub fn queue_url(url: String) {
    let ready = STATE.with(|s| s.try_borrow().map(|g| g.is_some()).unwrap_or(true));
    if ready {
        // Behind anything already queued, such as restoring the last session.
        later(move || with(move |b| actions::open_external(b, &url)));
    } else {
        PENDING_URLS.with(|p| p.borrow_mut().push(url));
    }
}
