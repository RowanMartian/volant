//! The Linux shell: GTK 4 and libadwaita around WebKitGTK.
//!
//! As on macOS, all state lives in one [`Browser`] value owned by the main
//! thread. GTK and WebKit call back into us from the main loop, sometimes while
//! we're in the middle of changing something; [`with`] runs the closure right
//! away, or on the next turn of the loop if the state is in use.

pub mod actions;
pub mod blocking;
pub mod board;
pub mod chrome;
pub mod command;
pub mod crypto;
mod ffi;
pub mod find;
pub mod gtk;
pub mod help;
pub mod images;
pub mod jet;
pub mod switcher;
mod keys;
pub mod menu;
pub mod net;
pub mod pages;
pub mod panel;
mod smoke;
pub mod system;
pub mod tabs;
pub mod theme;
pub mod ui;
pub mod vault;
pub mod water;
pub mod web;

use crate::shared::{instant, locker, logins, mail, notes, sleep, stash, weather};
use ffi::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_int;
use std::path::PathBuf;
use volant_core::history::History;
use volant_core::store::{Settings, Spaces};
use volant_core::tabs::{TabId, Tabs};

/// Also the name of Volant's .desktop file.
pub const APP_ID: &str = "app.volant.Volant";

pub struct Paths {
    pub data: PathBuf,
    pub cache: PathBuf,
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
        // An absolute path in the environment, as the XDG rules have it.
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
        let own = env("VOLANT_DATA_DIR");
        let data = own.clone().unwrap_or_else(|| env("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share")).join("volant"));
        let cache = own.map(|d| d.join("cache")).unwrap_or_else(|| env("XDG_CACHE_HOME").unwrap_or_else(|| home.join(".cache")).join("volant"));
        let _ = std::fs::create_dir_all(&data);
        Self {
            settings: data.join("settings.txt"),
            session: data.join("session.txt"),
            history: data.join("history.log"),
            favorites: data.join("favorites.txt"),
            bookmarks: data.join("bookmarks.txt"),
            spaces: data.join("spaces.txt"),
            downloads: system::downloads_dir(&home),
            data,
            cache,
        }
    }
}

pub struct Browser {
    pub app: P,
    pub window: P,
    pub ui: ui::Ui,
    pub tabs: Tabs,
    /// Live web views. Sleeping tabs have none.
    pub webs: HashMap<TabId, web::WebTab>,
    pub engine: web::Engine,
    pub history: History,
    pub settings: Settings,
    pub spaces: Spaces,
    pub favorites: volant_core::store::Favorites,
    pub bookmarks: volant_core::bookmarks::Bookmarks,
    pub weather: weather::Cache,
    pub paths: Paths,
    /// Site icons for the sidebar, by host.
    pub icons: HashMap<String, Obj>,
    pub command: command::CommandBar,
    pub find: find::FindBar,
    pub downloads: Vec<web::Download>,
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
    static STATE: RefCell<Option<Browser>> = const { RefCell::new(None) };
    static PENDING_URLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Runs `f` with the browser state now if it's free, otherwise on the next turn of the main loop.
pub fn with(f: impl FnOnce(&mut Browser) + 'static) {
    let f = STATE.with(|s| match s.try_borrow_mut() {
        Ok(mut g) => {
            if let Some(b) = g.as_mut() {
                f(b);
            }
            None
        }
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

type Job = Box<dyn FnOnce()>;

unsafe extern "C" fn run_job(p: P) -> c_int {
    // SAFETY: made by `queue`, and GLib calls this once, as it returns 0.
    let job = Box::from_raw(p as *mut Job);
    job();
    0
}

/// Runs `f` on the main thread on the next turn of its loop.
pub fn later(f: impl FnOnce() + 'static) {
    let job: Job = Box::new(f);
    unsafe { g_idle_add_full(-10, run_job, Box::into_raw(Box::new(job)) as P, None) };
}

/// Runs `f` on the main thread after `secs` seconds.
pub fn after(secs: f64, f: impl FnOnce() + 'static) {
    let job: Job = Box::new(f);
    unsafe { g_timeout_add_full(0, (secs * 1000.0) as u32, run_job, Box::into_raw(Box::new(job)) as P, None) };
}

/// Runs `f` on the main thread from any thread.
pub fn on_main(f: impl FnOnce() + Send + 'static) {
    later(f);
}

/// Notes that the open tabs changed; they're written to disk shortly after,
/// once, however many changes arrive in between.
pub fn mark_dirty(b: &mut Browser) {
    if !b.session_dirty {
        b.session_dirty = true;
        after(1.5, || with(actions::save_session));
    }
}

pub fn now() -> u64 {
    volant_core::now()
}

/// Ends Volant once what's running now is done.
pub fn quit() {
    later(|| {
        with(|b| {
            actions::save_session(b);
            locker::quitting(b);
            unsafe { g_application_quit(b.app) };
        })
    });
}

/// `--flag` on the command line.
fn flag(name: &str) -> bool {
    std::env::args().any(|a| a == name)
}

pub fn run() {
    unsafe {
        g_set_prgname(c(APP_ID).as_ptr());
        g_set_application_name(c("Volant").as_ptr());
        // Handles opening links (4). A test run is its own instance (32).
        let testing = flag("--smoke-test") || flag("--ublock-selftest") || flag("--canard-selftest");
        let app = adw_application_new(c(APP_ID).as_ptr(), 4 | if testing { 32 } else { 0 });
        on(app, "activate", activate as *const (), 0);
        on(app, "open", open as *const (), 0);
        let mut args = vec![c("volant")];
        args.extend(std::env::args().skip(1).filter(|a| !a.starts_with("--")).map(|a| c(&a)));
        let ptrs: Vec<Str> = args.iter().map(|a| a.as_ptr()).collect();
        let code = g_application_run(app, ptrs.len() as c_int, ptrs.as_ptr());
        with(actions::save_session);
        std::process::exit(code);
    }
}

unsafe extern "C" fn activate(app: P, _: P) {
    if STATE.with(|s| s.try_borrow().is_ok_and(|g| g.is_none())) {
        start(app);
    } else {
        with(|b| unsafe { gtk_window_present(b.window) });
    }
}

/// Links from the command line or another app.
unsafe extern "C" fn open(app: P, files: *const P, n: c_int, _hint: Str, _: P) {
    let urls: Vec<String> = (0..n as usize).map(|i| take_text(g_file_get_uri(*files.add(i)))).collect();
    PENDING_URLS.with(|p| p.borrow_mut().extend(urls));
    activate(app, NULL);
    later(|| {
        with(|b| {
            b.tabs.leave_private();
            for url in PENDING_URLS.with(|p| std::mem::take(&mut *p.borrow_mut())) {
                // (The desktop's menu for the app asks for one this way.)
                if url.starts_with("volant://private") {
                    crate::shared::spaces::private(b);
                } else {
                    actions::open_tab(b, &url, true);
                }
            }
        })
    });
}

fn start(app: P) {
    let paths = Paths::new();
    let settings = Settings::load(&paths.settings);
    let history = History::open(&paths.history);
    let favorites = volant_core::store::Favorites::load(&paths.favorites);
    let bookmarks = volant_core::bookmarks::Bookmarks::load(&paths.bookmarks);
    let spaces = Spaces::load(&paths.spaces);
    let window = unsafe { adw_application_window_new(app) };
    let ui = ui::Ui::build(window);
    switcher::watch(window);
    let command = command::CommandBar::build(ui.root);
    let find = find::FindBar::build(ui.stage);
    let engine = web::Engine::new(settings.canard);
    let browser = Browser {
        app,
        window,
        ui,
        tabs: Tabs::new(),
        webs: HashMap::new(),
        engine,
        history,
        settings,
        spaces,
        favorites,
        bookmarks,
        weather: Default::default(),
        icons: HashMap::new(),
        command,
        find,
        downloads: Vec::new(),
        blocking: blocking::State::new(&paths),
        paths,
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
    with(|b| {
        keys::install(b);
        theme::start(b);
        gtk::when_changed(b.window, "is-active", crate::shared::flights::look);
        bring_icon(b);
        ui::layout(b);
        unsafe { gtk_window_present(b.window) };
    });
    // The window first; the first page can wait one turn of the loop.
    later(|| {
        with(|b| {
            actions::restore(b);
            blocking::init(b);
            crate::shared::spaces::tidy(b);
            every_minute();
            if flag("--smoke-test") {
                smoke::run();
            }
            if flag("--canard-selftest") {
                crate::shared::enginetest::start(b);
            }
            if flag("--ublock-selftest") {
                crate::shared::selftest::start(b);
            }
        })
    });
}

/// Volant's icon comes with the installed app. Run from anywhere else, it
/// brings its own.
fn bring_icon(b: &Browser) {
    let dir = b.paths.cache.join("icons");
    unsafe {
        let icons = gtk_icon_theme_get_for_display(gdk_display_get_default());
        if gtk_icon_theme_has_icon(icons, c(APP_ID).as_ptr()) != 0 {
            return;
        }
        let at = dir.join("hicolor/scalable/apps");
        let _ = std::fs::create_dir_all(&at);
        let _ = std::fs::write(at.join(format!("{APP_ID}.svg")), include_bytes!("../../../../assets/icon.svg"));
        gtk_icon_theme_add_search_path(icons, c(&dir.to_string_lossy()).as_ptr());
    }
}

/// Puts idle tabs to sleep, and keeps the lists and the weather fresh.
fn every_minute() {
    after(60.0, || {
        with(|b| {
            sleep::idle(b);
            if sleep::limit(b).is_some() {
                sleep::look(b);
            }
            blocking::ask(b, |sh, s| sh.tick(s));
            weather::tick(b);
            locker::tick(b);
            mail::tick(b);
        });
        every_minute();
    });
}
