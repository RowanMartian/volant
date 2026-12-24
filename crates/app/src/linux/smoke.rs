//! `--smoke-test`: drives the real app through its main screens, saves
//! screenshots (with ImageMagick's `import`) and a short report to
//! $VOLANT_SMOKE_DIR, then quits. CI runs this under Xvfb.

use super::command::{self, Mode};
use super::{actions, find, switcher, theme, web, with, Browser};
use crate::shared::spaces;
use std::cell::{Cell, RefCell};
use volant_core::bookmarks::Bookmark;
use volant_core::store::Appearance;

type Step = (f64, Option<&'static str>, Box<dyn FnOnce(&mut Browser)>);

thread_local! {
    /// Pages GTK didn't have there.
    static MISSING: Cell<Vec<&'static str>> = const { Cell::new(Vec::new()) };
    /// What didn't go as it should, of the jet and the spaces.
    static WRONG: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    /// Every tab had its row, in order, and there were no others.
    static ROWS: Cell<bool> = const { Cell::new(false) };
    /// What the page on the web was called.
    static TITLE: Cell<String> = const { Cell::new(String::new()) };
}

/// Notes it if that isn't so.
fn check(what: &'static str, good: bool) {
    if !good {
        WRONG.with(|w| w.borrow_mut().push(what));
    }
}

fn flying(b: &Browser) -> bool {
    b.ui.sky.as_ref().is_some_and(|s| s.is_flying())
}

/// Goes to one of Volant's pages. GTK should have it there at once.
fn page(name: &'static str) -> Step {
    (0.4, None, Box::new(move |b| {
        actions::navigate(b, &format!("volant://{name}"));
        native(b, name);
    }))
}

/// Notes it if the tab in front isn't showing GTK's page.
fn native(b: &Browser, name: &'static str) {
    let shown = b.tabs.active.and_then(|id| b.webs.get(&id)).and_then(|w| w.page.as_ref()).is_some_and(|p| unsafe { super::ffi::gtk_stack_get_visible_child(b.ui.stack) == p.root() } && p.name == name);
    // It should fit the least room there can be, too: beside the sidebar, and in a narrow window.
    let room = if super::ui::is_narrow(b) { 344 } else { 530 };
    let mut least = 0;
    if let Some(p) = b.tabs.active.and_then(|id| b.webs.get(&id)).and_then(|w| w.page.as_ref()) {
        unsafe { super::ffi::gtk_widget_measure(p.root(), 0, -1, &mut least, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
    }
    if least > room {
        eprintln!("smoke: {name} needs {least} px, for {}", widest(b));
    }
    if !shown || least > room {
        MISSING.with(|m| {
            let mut all = m.take();
            all.push(name);
            m.set(all);
        });
    }
}

/// The widgets that ask for the most room, each inside the one before.
fn widest(b: &Browser) -> String {
    use super::ffi::*;
    let Some(p) = b.tabs.active.and_then(|id| b.webs.get(&id)).and_then(|w| w.page.as_ref()) else { return String::new() };
    let (mut at, mut found) = (p.root(), Vec::new());
    unsafe {
        while !at.is_null() {
            let (mut most, mut inside) = (0, std::ptr::null_mut());
            let mut child = gtk_widget_get_first_child(at);
            while !child.is_null() {
                let mut least = 0;
                gtk_widget_measure(child, 0, -1, &mut least, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
                if least > most {
                    (most, inside) = (least, child);
                }
                child = gtk_widget_get_next_sibling(child);
            }
            if !inside.is_null() {
                found.push(format!("{} {most}", std::ffi::CStr::from_ptr(g_type_name_from_instance(inside)).to_string_lossy()));
            }
            at = inside;
        }
    }
    found.join(" > ")
}

pub fn run() {
    let dir = std::env::var("VOLANT_SMOKE_DIR").unwrap_or_else(|_| "/tmp/volant-smoke".into());
    let _ = std::fs::create_dir_all(&dir);
    let shown = crate::STARTED.get().map(|s| s.elapsed().as_millis()).unwrap_or_default();
    let site = std::env::var("VOLANT_SMOKE_URL").unwrap_or_else(|_| "https://www.gnu.org/philosophy/free-sw.en.html".into());
    let site2 = site.clone();
    let shot = {
        let dir = dir.clone();
        move |name: &str| {
            let path = format!("{dir}/{name}.png");
            std::thread::spawn(move || std::process::Command::new("import").args(["-window", "root", &path]).status());
        }
    };
    let steps: Vec<Step> = vec![
        (4.0, Some("1-welcome"), Box::new(|_| {})),
        (1.5, None, Box::new(move |b| {
            b.settings.onboarded = true;
            for u in ["https://example.com/", "volant://settings", "volant://history"] {
                actions::open_tab(b, u, false);
            }
            actions::navigate(b, &site);
        })),
        (9.0, Some("2-browsing"), Box::new(|_| {})),
        (1.0, None, Box::new(|b| command::open(b, Mode::Current, ""))),
        (0.5, None, Box::new(|b| command::type_text(b, "gnu"))),
        (1.2, Some("3-command-bar"), Box::new(|_| {})),
        (1.0, None, Box::new(|b| {
            command::close(b);
            find::open(b);
        })),
        (1.0, Some("4-find"), Box::new(|_| {})),
        (1.0, None, Box::new(|b| {
            find::close(b);
            actions::toggle_reader(b);
        })),
        (3.0, Some("5-reader"), Box::new(move |b| {
            let title = b.tabs.list.iter().find(|t| t.url == site2).map(|t| t.title.clone()).unwrap_or_default();
            TITLE.with(|t| t.set(title));
            actions::toggle_reader(b);
        })),
        // Every page of Volant's, light and then dark.
        (1.0, None, Box::new(|b| {
            for (u, t) in [("github.com", "GitHub"), ("en.wikipedia.org", "Wikipedia"), ("rust-lang.org", "Rust")] {
                b.favorites.add(u, t);
            }
            for (u, t) in [("https://www.rust-lang.org/", "Rust"), ("https://www.gnome.org/", "GNOME"), ("https://webkitgtk.org/", "WebKitGTK")] {
                b.bookmarks.add([Bookmark { url: u.into(), title: t.into(), folder: if t == "Rust" { "" } else { "Desktop" }.into() }]);
            }
        })),
        page("newtab"),
        (1.2, Some("6-newtab"), Box::new(|_| {})),
        page("settings"),
        (1.2, Some("6-settings"), Box::new(|_| {})),
        page("history"),
        (1.2, Some("6-history"), Box::new(|_| {})),
        page("bookmarks"),
        (1.2, Some("6-bookmarks"), Box::new(|_| {})),
        page("passwords"),
        (1.2, Some("6-passwords"), Box::new(|_| {})),
        page("import"),
        (1.2, Some("6-import"), Box::new(|_| {})),
        page("blocker"),
        (1.2, Some("6-blocker"), Box::new(|_| {})),
        (1.0, None, Box::new(|b| actions::navigate(b, "http://127.0.0.1:59999/"))),
        (2.5, Some("6-error"), Box::new(|b| native(b, "error"))),
        // Back to the last of them, and its page is there again.
        (1.0, None, Box::new(actions::back)),
        (1.5, None, Box::new(|b| native(b, "blocker"))),
        (0.5, None, Box::new(|b| {
            b.settings.appearance = Appearance::Dark;
            theme::refresh(b);
            actions::open_tab(b, actions::NEWTAB, true);
        })),
        (3.0, Some("7-newtab-dark"), Box::new(|b| native(b, "newtab"))),
        // The jet: past the page, and in a flash over the one that's asked for.
        (0.2, None, Box::new(|b| {
            check("a flight is on its way", crate::shared::flights::is_waiting(b) || !super::jet::in_view(b));
            super::jet::pass(b, &mut volant_core::jet::Dice::new(2));
        })),
        (0.6, Some("7-jet-passes"), Box::new(|b| check("the jet passes", flying(b)))),
        (2.0, None, Box::new(|b| {
            check("the jet is gone again", !flying(b));
            crate::shared::pages::handle(b, None, "go", "example.com");
        })),
        (0.12, Some("7-jet-dash"), Box::new(|b| check("the jet dashes", b.ui.sky.as_ref().is_some_and(|s| s.flown.get() >= 2)))),
        (0.7, None, Box::new(|b| check("the dash is over in a flash", !flying(b) && b.ui.sky.as_ref().is_some_and(|s| s.flown.get() >= 2)))),
        (0.8, None, Box::new(|_| {})),
        page("settings"),
        (1.2, Some("7-settings-dark"), Box::new(|_| {})),
        page("welcome"),
        (1.2, Some("7-welcome-dark"), Box::new(|_| {})),
        // Tabs come and go, and their rows with them.
        (0.6, None, Box::new(|b| {
            for u in ["volant://history", "volant://bookmarks"] {
                actions::open_tab(b, u, true);
            }
        })),
        (0.6, None, Box::new(|b| {
            actions::close_current(b);
            let second = b.tabs.here().nth(1).map(|t| t.id);
            if let Some(id) = second {
                actions::close_tab(b, id);
            }
        })),
        (0.05, None, Box::new(|b| {
            actions::open_tab(b, "volant://history", false);
            if let Some(id) = b.tabs.active {
                actions::toggle_pin(b, id);
            }
        })),
        (0.8, None, Box::new(|b| ROWS.with(|r| r.set(super::ui::rows_match(b))))),
        (1.0, None, Box::new(actions::toggle_sidebar)),
        (1.2, Some("8-no-sidebar"), Box::new(actions::toggle_sidebar)),
        (1.0, None, Box::new(|b| unsafe { super::ffi::gtk_window_set_default_size(b.window, 480, 800) })),
        (1.2, Some("8-narrow"), Box::new(actions::toggle_sidebar)),
        (1.0, Some("8-narrow-sidebar"), Box::new(|_| {})),
        (0.6, None, Box::new(actions::toggle_sidebar)),
        page("newtab"),
        page("settings"),
        page("history"),
        page("passwords"),
        page("import"),
        page("blocker"),
        (0.6, Some("8-narrow-blocker"), Box::new(|_| {})),
        page("bookmarks"),
        (0.6, Some("8-narrow-bookmarks"), Box::new(|_| {})),
        (1.0, None, Box::new(|b| {
            unsafe { super::ffi::gtk_window_set_default_size(b.window, 1320, 860) };
            spaces::private(b);
        })),
        (2.5, Some("9-private"), Box::new(|b| {
            native(b, "newtab");
            check("private", b.tabs.is_private() && b.tabs.here().count() == 1 && switcher::is_right(b));
        })),
        // Spaces: a new one, its tabs, and back.
        (0.5, None, Box::new(|b| {
            spaces::go(b, 0);
            b.settings.appearance = Appearance::Light;
            theme::refresh(b);
        })),
        (0.6, None, Box::new(|b| {
            check("back from private", b.tabs.space() == 0 && spaces::places(b)[1].open && switcher::is_right(b));
            switcher::name(b, None);
        })),
        (0.6, Some("9-new-space"), Box::new(|b| check("naming", switcher::is_naming(b)))),
        (0.6, None, Box::new(|b| {
            switcher::type_name(b, "Work");
            switcher::finish(b);
            actions::open_tab(b, "https://example.com/", false);
            actions::open_tab(b, "volant://history", false);
        })),
        (1.5, Some("9-space"), Box::new(|b| {
            check("Work", spaces::places(b).len() == 3 && b.tabs.space() == b.spaces.list[1].id && b.tabs.here().count() == 3 && super::ui::rows_match(b) && switcher::is_right(b));
        })),
        (0.5, None, Box::new(|b| {
            for name in ["Holidays", "Reading", "Side project"] {
                spaces::add(b, name);
            }
        })),
        (0.8, Some("9-many-spaces"), Box::new(|b| check("many spaces", switcher::is_right(b)))),
        (0.5, None, Box::new(|b| {
            for id in b.spaces.list.iter().skip(2).map(|s| s.id).collect::<Vec<_>>() {
                spaces::remove(b, id);
            }
            spaces::close_private(b);
            let work = b.spaces.list[1].id;
            spaces::go(b, 0);
            if let Some(id) = b.tabs.active {
                spaces::send(b, id, work);
            }
            check("a tab moved", b.tabs.space() == work && b.tabs.here().count() == 4 && super::ui::rows_match(b));
        })),
        (0.6, None, Box::new(|b| {
            check("back in Work", switcher::is_right(b));
            let work = b.spaces.list[1].id;
            spaces::go(b, 0);
            spaces::remove(b, work);
        })),
        (0.6, None, Box::new(|b| check("all gone", spaces::places(b).len() == 2 && b.tabs.list.iter().all(|t| t.space == 0) && super::ui::rows_match(b) && switcher::is_right(b)))),
        (1.0, None, Box::new(move |b| {
            let title = TITLE.with(|t| t.take());
            let live = b.webs.values().filter(|w| !web::uri(w).is_empty()).count();
            let rss = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
            let kb = rss.lines().find_map(|l| l.strip_prefix("Pss:")).unwrap_or("?").trim().to_string();
            let missing = MISSING.with(|m| m.take()).join(" ");
            let wrong = WRONG.with(|w| w.take()).join(", ");
            let rows = ROWS.with(|r| r.get());
            let verdict = if !wrong.is_empty() || !rows || title.is_empty() || live < 4 || !missing.is_empty() { "FAIL" } else { "PASS" };
            let report = format!(
                "first page asked for {shown} ms after the process started\npage title: {title}\n{live} live pages, {} tabs\nVolant app process: {kb}\npages GTK didn’t draw, or that don’t fit: {}\nwhat went wrong with the jet and spaces: {}\na row for each tab after some came and went: {rows}\n{verdict}\n",
                b.tabs.len(),
                if missing.is_empty() { "none" } else { &missing },
                if wrong.is_empty() { "nothing" } else { &wrong }
            );
            eprint!("{report}");
            let _ = std::fs::write(format!("{dir}/report.txt"), report);
            super::quit();
        })),
    ];
    next(steps.into_iter(), shot);
}

fn next(mut steps: std::vec::IntoIter<(f64, Option<&'static str>, Box<dyn FnOnce(&mut Browser)>)>, shot: impl Fn(&str) + 'static) {
    let Some((secs, name, f)) = steps.next() else { return };
    super::after(secs, move || {
        with(f);
        if let Some(name) = name {
            shot(name);
        }
        next(steps, shot);
    });
}
