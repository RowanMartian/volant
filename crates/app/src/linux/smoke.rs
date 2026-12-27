//! `--smoke-test`: drives the real app through its main screens, saves
//! screenshots (with ImageMagick's `import`) and a short report to
//! $VOLANT_SMOKE_DIR, then quits. CI runs this under Xvfb.

use super::command::{self, Mode};
use super::{actions, find, switcher, theme, web, with, Browser};
use crate::shared::spaces;
use std::cell::{Cell, RefCell};
use volant_core::bookmarks::Bookmark;
use volant_core::store::Appearance;
use volant_core::water::Place;

type Step = (f64, Option<&'static str>, Box<dyn FnOnce(&mut Browser)>);

thread_local! {
    /// Where the address and the first tab were, and the tabs' order.
    static AT: Cell<(Place, Place)> = Cell::default();
    static ORDER: RefCell<Vec<volant_core::tabs::TabId>> = const { RefCell::new(Vec::new()) };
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

/// The part of the page in front that's shown.
fn part(b: &Browser) -> &'static str {
    b.tabs.active.and_then(|id| b.webs.get(&id)).and_then(|w| w.page.as_ref()).map_or("", |p| p.place())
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

/// Mail, Notes and the Vault: with a pass, without one, and what's in them.
fn private() -> Vec<Step> {
    use crate::shared::{locker, mail, notes, stash};
    use volant_core::notes::{Stroke, Tool};
    let look = |name: &'static str| -> Step {
        (1.6, None, Box::new(move |b| {
            actions::navigate(b, &format!("volant://{name}"));
            native(b, name);
        }))
    };
    let key = |k: u32| -> Step { (0.9, None, Box::new(move |b| { super::keys::act(b, k, 0); })) };
    let size = |w: i32, h: i32| -> Step { (0.6, None, Box::new(move |b| unsafe { super::ffi::gtk_window_set_default_size(b.window, w, h) })) };
    let go = |place: &'static str| -> Step {
        (0.3, None, Box::new(move |b| {
            if let Some(p) = b.tabs.active.and_then(|id| b.webs.get(&id)).and_then(|w| w.page.as_ref()).map(|p| p.held()) {
                p.go(place);
            }
        }))
    };
    let files = std::env::var("VOLANT_SMOKE_FILES").or_else(|_| std::env::var("VOLANT_SMOKE_DIR")).unwrap_or_default();
    vec![
        page("mail"),
        (1.2, Some("p-mail-first"), Box::new(|b| check("the folder is open", b.locker.store.is_some() && !b.locker.is_locked()))),
        (0.2, None, Box::new(mail::pretend)),
        look("mail"),
        go("first"),
        (1.2, Some("p-mail"), Box::new(|_| {})),
        look("notes"),
        (0.8, None, Box::new(|b| {
            let id = notes::add(b);
            notes::write(b, id, Some("Books\nStick and Rudder\nWind, Sand and Stars".into()), None);
            let id = notes::add(b);
            notes::write(b, id, Some("Saturday\n\nTen at the harbour. Jonas brings the thermos, and the bad map.\n\nAsk Mira about the ridge.".into()), None);
            let line = |color, width, f: &dyn Fn(f64) -> (f64, f64)| Stroke { tool: Tool::Pen, color, width, points: (0..=60).map(|i| f(i as f64 / 60.0)).map(|(x, y)| [x, y, 0.6]).collect() };
            let ink = vec![
                line(0, 3.0, &|t| (60.0 + 420.0 * t, 330.0 - 110.0 * (t * 9.0).sin().abs() * (1.0 - (t - 0.5).abs()))),
                line(3, 3.0, &|t| (430.0 + 26.0 * (t * 6.3).cos(), 190.0 + 26.0 * (t * 6.3).sin())),
                line(1, 5.0, &|t| (60.0 + 420.0 * t, 350.0 + 6.0 * (t * 30.0).sin())),
            ];
            notes::write(b, id, None, Some(ink));
        })),
        look("history"),
        look("notes"),
        go("draw"),
        (1.0, Some("p-notes"), Box::new(|b| check("notes", b.notes.all.len() == 2))),
        look("vault"),
        (0.5, Some("p-vault-empty"), Box::new(|_| {})),
        (0.3, None, Box::new(move |b| {
            let mut all: Vec<_> = std::fs::read_dir(&files).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
            all.sort();
            all.truncate(20);
            stash::add(b, all);
        })),
        (6.0, Some("p-vault"), Box::new(|b| check("files came in", b.stash.adding.is_none() && !b.stash.shelf.items.is_empty()))),
        (0.2, None, Box::new(|b| {
            b.stash.originals.clear();
            locker::set_pass(b, "", "correct horse");
        })),
        (4.0, None, Box::new(|b| check("a pass was set", b.locker.has_pass() && !b.locker.is_locked() && !b.locker.converting))),
        (0.1, None, Box::new(locker::lock)),
        (1.2, Some("p-locked"), Box::new(|b| {
            check("locked", b.locker.is_locked() && b.stash.shelf.items.is_empty() && b.notes.all.is_empty() && b.mail.open.is_none());
            native(b, "vault");
            locker::unlock(b, "wrong horse");
        })),
        (2.0, Some("p-wrong"), Box::new(|b| check("still locked", b.locker.is_locked()))),
        (0.4, None, Box::new(|b| locker::unlock(b, "correct horse"))),
        (3.0, Some("p-vault-again"), Box::new(|b| check("unlocked", !b.locker.is_locked() && !b.stash.shelf.items.is_empty()))),
        go("first"),
        (3.0, Some("p-video"), Box::new(|_| {})),
        key(0xff53),
        (0.6, Some("p-viewer"), Box::new(|_| {})),
        key(0x2b),
        (0.6, Some("p-viewer-near"), Box::new(|_| {})),
        key(0xff53),
        key(0xff1b),
        go("files"),
        (1.5, Some("p-files"), Box::new(|_| {})),
        key(0x20),
        key(0xff1b),
        size(480, 800),
        (1.0, Some("p-narrow-files"), Box::new(|b| native(b, "vault"))),
        look("notes"),
        (0.8, Some("p-narrow-notes"), Box::new(|b| native(b, "notes"))),
        go("draw"),
        (0.8, Some("p-narrow-draw"), Box::new(|b| native(b, "notes"))),
        (0.1, None, Box::new(mail::pretend)),
        look("mail"),
        (0.8, Some("p-narrow-mail"), Box::new(|b| native(b, "mail"))),
        go("first"),
        (0.8, Some("p-narrow-message"), Box::new(|b| native(b, "mail"))),
        size(1320, 860),
        (0.6, None, Box::new(|b| {
            b.settings.appearance = Appearance::Dark;
            theme::refresh(b);
            mail::pretend(b);
        })),
        go("first"),
        (1.4, Some("p-mail-dark"), Box::new(|_| {})),
        look("notes"),
        go("draw"),
        (0.8, Some("p-notes-dark"), Box::new(|_| {})),
        look("vault"),
        (1.6, Some("p-vault-dark"), Box::new(|_| {})),
        look("settings"),
        (0.6, None, Box::new(|b| {
            b.settings.appearance = Appearance::Light;
            theme::refresh(b);
            locker::clear_pass(b, "correct horse");
        })),
        (4.0, None, Box::new(|b| check("the pass is gone", !b.locker.has_pass() && !b.locker.converting && !b.stash.shelf.items.is_empty()))),
    ]
}

/// Things that flow, one after another, for whoever watches (`scripts` record it).
fn fluid() -> Vec<Step> {
    let then = |secs: f64, f: fn(&mut Browser)| -> Step { (secs, None, Box::new(f)) };
    vec![
        then(1.5, |b| {
            b.settings.onboarded = true;
            for u in ["volant://settings", "volant://history", "volant://bookmarks"] {
                actions::open_tab(b, u, false);
            }
            actions::navigate(b, "volant://settings");
        }),
        then(1.5, spaces::private),
        then(1.0, |b| spaces::go(b, 0)),
        // Changed its mind on the way.
        then(1.0, |b| spaces::go(b, volant_core::tabs::PRIVATE)),
        then(0.1, |b| spaces::go(b, 0)),
        then(1.0, |b| { let id = b.tabs.here().nth(3).map(|t| t.id); id.into_iter().for_each(|id| actions::select(b, id)) }),
        then(1.0, |b| { let id = b.tabs.here().next().map(|t| t.id); id.into_iter().for_each(|id| actions::select(b, id)) }),
        then(1.0, |b| actions::navigate(b, "volant://blocker")),
        then(1.5, |b| super::water::press(b, "Trusted Sites")),
        then(1.0, |b| super::water::press(b, "Filter Lists")),
        then(1.0, |b| super::water::press(b, "Settings")),
        then(1.0, |b| super::water::press(b, "")),
        then(1.0, |b| super::water::press(b, "")),
        then(1.0, |b| actions::navigate(b, "volant://settings")),
        (1.0, Some("s-general"), Box::new(|b| super::water::press(b, "Speed"))),
        (0.8, Some("s-speed"), Box::new(|b| super::water::press(b, "Automatic"))),
        (0.8, Some("s-memory"), Box::new(|_| { super::menu::press("2 GB"); })),
        (0.8, None, Box::new(|b| super::water::press(b, "Privacy"))),
        (0.8, Some("s-privacy"), Box::new(|b| super::water::press(b, "Mail & Vault"))),
        (0.8, Some("s-private"), Box::new(|b| super::water::press(b, "Spaces"))),
        (0.8, Some("s-spaces"), Box::new(|b| super::water::press(b, "About"))),
        (0.8, Some("s-about"), Box::new(|b| super::water::press(b, "General"))),
        then(1.2, |b| super::water::press(b, "Dark")),
        then(1.2, |b| super::water::press(b, "Auto")),
        then(1.0, |b| super::water::press(b, "DuckDuckGo")),
        then(1.0, |_| { super::menu::press("Google"); }),
        then(1.0, |b| super::command::open(b, super::command::Mode::Current, "")),
        then(0.9, |b| super::command::type_text(b, "zoom")),
        then(0.7, |b| super::command::step(b, 1)),
        then(0.4, |b| super::command::step(b, 1)),
        then(0.6, |b| super::command::type_text(b, "example.org/x")),
        then(0.9, super::command::close),
        then(0.6, |b| actions::navigate(b, "https://example.com/")),
        then(3.0, find::open),
        then(1.2, find::close),
        then(0.6, |b| actions::navigate(b, "volant://newtab")),
        then(1.5, |b| { let _ = b; }),
        then(1.0, |_| {}),
    ]
}

/// Every menu, opened and gone through with the keys.
fn every_menu() -> Vec<Step> {
    use super::{menu, ui};
    const DOWN: u32 = 0xff54;
    const RIGHT: u32 = 0xff53;
    const LEFT: u32 = 0xff51;
    fn key(k: u32) -> impl FnOnce(&mut Browser) {
        move |_| check("the menu takes the key", menu::key_pressed(k, false))
    }
    fn has(what: &'static str) -> impl FnOnce(&mut Browser) {
        move |_| {
            let (all, right) = menu::says();
            eprintln!("menu: {}", all.join(" | "));
            check(what, all.iter().any(|w| w == what) && right);
        }
    }
    fn step(secs: f64, shot: Option<&'static str>, f: impl FnOnce(&mut Browser) + 'static) -> Step {
        (secs, shot, Box::new(f))
    }
    vec![
        step(1.5, None, |b| {
            b.settings.onboarded = true;
            for u in ["volant://history", "volant://bookmarks", "volant://settings"] {
                actions::open_tab(b, u, false);
            }
            actions::navigate(b, "https://example.com/");
        }),
        step(4.0, None, ui::settings_menu),
        step(0.7, Some("n-settings"), key(DOWN)),
        step(0.3, None, key(RIGHT)),
        step(0.3, None, key(DOWN)),
        step(0.3, None, key(DOWN)),
        step(0.5, Some("n-settings-on"), has("History")),
        step(0.1, None, |_| check("it closes", menu::close())),
        step(0.8, None, ui::new_tab_menu),
        step(0.7, Some("n-new"), |_| {}),
        step(0.4, None, |_| { menu::close(); }),
        step(0.8, None, ui::page_menu),
        step(0.7, None, key(DOWN)),
        step(0.5, Some("n-page"), has("Reader")),
        step(0.2, None, |_| { menu::press("More"); }),
        step(0.6, None, |b| check("the menu zooms", b.tabs.active.and_then(|id| b.webs.get(&id)).is_some_and(|w| (web::zoom(w) - 1.1).abs() < 0.01))),
        step(0.1, None, |_| { menu::press("As it was"); }),
        step(0.4, None, |_| { menu::press("Block Ads Here"); }),
        step(1.2, Some("n-page-off"), |_| { menu::close(); }),
        step(0.6, None, |b| {
            let w = b.tabs.active_tab().map(|t| t.id).and_then(|id| b.webs.get(&id)).map(web::host).unwrap_or_default();
            check("the menu turns blocking off for the site", !w.is_empty() && !super::blocking::site_on(b, &w));
            super::blocking::toggle_site(b);
        }),
        step(1.0, None, |b| ui::ask(b, "shield")),
        step(0.7, Some("n-shield"), |_| {}),
        step(0.4, None, |_| { menu::close(); }),
        step(0.8, None, |b| ui::ask(b, "tab")),
        step(0.7, Some("n-tab"), |_| {}),
        step(0.4, None, |_| { menu::press("Move To"); }),
        step(0.9, Some("n-tab-move"), has("Private")),
        step(0.1, None, key(LEFT)),
        step(0.9, None, has("Close Other Tabs")),
        step(0.1, None, |_| { menu::close(); }),
        step(0.8, None, |b| ui::ask(b, "space")),
        step(0.7, Some("n-space"), |_| {}),
        step(0.4, None, |_| { menu::close(); }),
        step(0.8, None, |b| ui::ask(b, "place")),
        step(0.7, Some("n-place"), |_| {}),
        step(0.4, None, |_| { menu::close(); }),
        step(0.8, None, |b| {
            let id = b.tabs.here().nth(1).map(|t| t.id);
            id.into_iter().for_each(|id| actions::close_tab(b, id));
            ui::new_tab_menu(b);
        }),
        step(0.7, Some("n-new-closed"), |_| {}),
        step(0.4, None, |_| { menu::press("Recently Closed"); }),
        step(0.6, Some("n-closed"), |_| { let first = menu::says().0.into_iter().nth(1).unwrap_or_default(); menu::press(&first); }),
        step(0.8, None, |b| check("a closed tab came back", b.tabs.here().count() == 4)),
        page("vault"),
        step(1.5, None, |b| super::water::press(b, "Files")),
        step(0.7, None, |b| super::water::press(b, "Sort")),
        step(0.7, Some("n-sort"), |_| {}),
        step(0.4, None, |_| { menu::close(); }),
        // The same in the dark, and in private.
        step(0.3, None, |b| {
            b.settings.appearance = Appearance::Dark;
            theme::refresh(b);
        }),
        step(0.6, None, |b| ui::ask(b, "tab")),
        step(0.7, Some("n-dark-tab"), |_| {}),
        step(0.4, None, ui::settings_menu),
        step(0.7, Some("n-dark-settings"), |_| {}),
        step(0.4, None, |b| {
            menu::close();
            spaces::private(b);
        }),
        step(1.0, None, |b| ui::ask(b, "tab")),
        step(0.7, Some("n-private-tab"), |_| {}),
        step(0.4, None, |_| { menu::close(); }),
        // With the setting off, a menu's just there: no springs, and nothing fading in.
        step(0.5, None, |b| {
            b.settings.motion = false;
            theme::apply_motion(b);
            ui::settings_menu(b);
        }),
        step(0.12, Some("n-still"), |b| {
            check("nothing moves with that off", !theme::lively(b) && super::water::is_calm() && menu::says().1);
            b.settings.motion = true;
            theme::apply_motion(b);
        }),
        step(0.4, None, |b| {
            check("and it does with it on", theme::lively(b));
            menu::close();
        }),
        page("mail"),
        step(1.0, None, |_| {}),
    ]
}

/// Mail from a real server: $VOLANT_SMOKE_IMAP, with an address and a password. It's one
/// made for this, with `Köln` in one subject and a message with a file.
fn posted(server: &str) -> Vec<Step> {
    use crate::shared::mail::{self, Which};
    use volant_core::imap::Role;
    let (server, whose) = server.split_once(' ').unwrap_or((server, ""));
    let (server, whose) = (server.to_string(), whose.to_string());
    let find = |b: &Browser, words: &str, role: Role| -> Option<Which> { mail::list(b, role, None, words, false).first().map(|m| (m.0, m.1, m.2.uid)) };
    fn seen(b: &Browser, what: &str) {
        let n = |r| mail::list(b, r, None, "", false).len();
        eprintln!("mail: {what}: inbox {}, archive {}, trash {}, sent {}, unread {}", n(Role::Inbox), n(Role::Archive), n(Role::Trash), n(Role::Sent), mail::unread(b, None));
    }
    vec![
        page("mail"),
        (0.6, None, Box::new(move |b| {
            let (email, pass) = whose.split_once(' ').unwrap_or_default();
            mail::add(b, "other", email, "not this one", &server);
            let (server, email, pass) = (server.clone(), email.to_string(), pass.to_string());
            super::after(5.0, move || with(move |b| {
                check("a wrong password is refused", b.mail.accounts.is_empty() && !b.mail.adding);
                mail::add(b, "other", &email, &pass, &server);
            }));
        })),
        (11.0, Some("m-inbox"), Box::new(move |b| {
            seen(b, "signed in");
            check("mail came", b.mail.accounts.len() == 1 && mail::list(b, Role::Inbox, None, "", false).len() >= 40 && mail::has_more(b, Role::Inbox, None));
            if let Some(w) = find(b, "newsletter", Role::Inbox) {
                mail::open(b, w);
            }
        })),
        (2.0, None, Box::new(move |b| {
            check("a message opened", b.mail.open.as_ref().is_some_and(|o| o.1.html.is_some() && mail::calls_out(&o.1)));
            if let Some(w) = find(b, "a file", Role::Inbox) {
                mail::mark(b, w, "flagged", true);
                mail::open(b, w);
            }
            mail::more(b, Role::Inbox);
        })),
        (3.0, None, Box::new(move |b| {
            seen(b, "more asked for");
            check("a file came whole", b.mail.open.as_ref().is_some_and(|o| o.1.attachments.iter().any(|a| a.data.len() == 1_024_000 && a.name == "Übersicht – plan.bin")));
            mail::save(b, 0, true);
            mail::search(b, "Number 77.");
        })),
        (3.0, None, Box::new(move |b| {
            check("found on the server", b.mail.found.as_ref().is_some_and(|f| f.1.iter().any(|m| m.2.subject == "Older message 77")));
            check("kept in the vault", b.stash.shelf.items.iter().any(|i| i.size == 1_024_000));
            if let Some(w) = find(b, "Köln", Role::Inbox) {
                mail::put(b, w, Role::Archive);
            }
            mail::look(b, Role::Sent);
            if let Some(w) = find(b, "newsletter", Role::Inbox) {
                mail::put(b, w, Role::Trash);
            }
        })),
        (3.0, None, Box::new(|b| {
            mail::look(b, Role::Archive);
            mail::look(b, Role::Trash);
        })),
        (3.0, Some("m-after"), Box::new(move |b| {
            seen(b, "moved");
            check("archived", find(b, "Köln", Role::Archive).is_some() && find(b, "Köln", Role::Inbox).is_none());
            check("in the trash", find(b, "newsletter", Role::Trash).is_some() && find(b, "newsletter", Role::Inbox).is_none());
            check("sent mail", find(b, "Sent one", Role::Sent).is_some());
            for a in b.mail.accounts.iter().map(|a| a.id).collect::<Vec<_>>() {
                mail::remove(b, a);
            }
            check("the account went", b.mail.accounts.is_empty());
        })),
    ]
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
    let mut steps: Vec<Step> = vec![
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
        // What the main menu had: in the bar, and under the address, New Tab and Settings.
        (0.2, None, Box::new(|b| command::type_text(b, "print"))),
        (0.8, Some("3-bar-does"), Box::new(|b| check("the bar offers to print", command::offers(b, "Print")))),
        (0.6, None, Box::new(|b| {
            command::close(b);
            actions::zoom(b, 1);
            super::ui::page_menu(b);
        })),
        (0.7, Some("4-menu-page"), Box::new(|_| {})),
        (0.6, None, Box::new(|b| {
            check("the address has a menu", super::menu::close());
            actions::zoom(b, 0);
        })),
        (0.5, None, Box::new(super::ui::new_tab_menu)),
        (0.7, Some("4-menu-new"), Box::new(|_| {})),
        (0.6, None, Box::new(|_| check("New Tab has a menu", super::menu::close()))),
        (0.5, None, Box::new(|b| check("F10 is a key", super::keys::act(b, 0xffc7, 0)))),
        (0.7, Some("4-menu-settings"), Box::new(|_| {})),
        (0.6, None, Box::new(|_| check("Settings has a menu", super::menu::close()))),
        (0.5, None, Box::new(find::open)),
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
        (1.2, Some("6-settings"), Box::new(|b| check("Settings starts with how it looks", part(b) == "look"))),
        (0.3, None, Box::new(|b| actions::navigate(b, "volant://settings#privacy"))),
        (0.9, Some("6-settings-privacy"), Box::new(|b| check("an address goes to its part of Settings", part(b) == "privacy"))),
        (0.3, None, Box::new(|b| actions::open_or_switch(b, "volant://settings#general"))),
        (0.9, Some("6-settings-general"), Box::new(|b| check("so does something that opens it", part(b) == "general"))),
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
        (0.12, None, Box::new(|b| {
            let at = super::panel::seen(b);
            println!("the sidebar is there by {at:.2}");
            check("the sidebar is on its way out", !super::theme::lively(b) || at > 0.0 && at < 1.0);
            // Sent back and away again before it's there: it turns round.
            actions::toggle_sidebar(b);
            check("it turns round where it is", super::panel::seen(b) == at && super::panel::is_shown(b));
            actions::toggle_sidebar(b);
        })),
        (0.6, None, Box::new(|b| check("F10 is a key without a sidebar", super::keys::act(b, 0xffc7, 0)))),
        (0.8, Some("8-no-sidebar"), Box::new(|_| {})),
        (0.5, None, Box::new(|b| {
            check("its menu comes from the strip, and the sidebar stays away", super::menu::close() && !b.settings.sidebar);
            actions::toggle_sidebar(b);
        })),
        // ---- the tabs along the top, and back
        (0.8, None, Box::new(|b| {
            check("everything has its place at the side", b.ui.chrome.is_right());
            AT.with(|a| a.set(b.ui.chrome.seen()));
            check("Ctrl+Alt+S is a key", super::keys::act(b, 's' as u32, 4 | 8) && b.settings.top && b.settings.sidebar);
        })),
        (0.14, None, Box::new(|b| {
            let ((was, first), (now, tab)) = (AT.with(|a| a.get()), b.ui.chrome.seen());
            println!("the address: {was:?} to {now:?}; the first tab: {first:?} to {tab:?}");
            check("they fly to the top", !super::theme::lively(b) || b.ui.chrome.flies() && now.w > was.w && now.w < 900.0);
        })),
        (1.4, Some("8-top"), Box::new(|b| {
            check("everything has its place along the top", b.ui.chrome.is_right());
            let all = b.ui.chrome.strip.seen();
            check("the tabs are side by side", all.len() > 1 && all.windows(2).all(|t| t[1].x >= t[0].x + t[0].w && t[1].y == t[0].y));
            check("and there's each of them", super::ui::rows_match(b));
        })),
        (0.1, None, Box::new(|b| {
            ORDER.with(|o| *o.borrow_mut() = b.tabs.here().map(|t| t.id).collect());
            // (Once this step's over: it asks for the browser itself.)
            let (n, pinned) = (b.tabs.here().count(), b.tabs.here().filter(|t| t.pinned).count());
            super::later(move || super::tabs::Strip::try_drag(n - 1, -(((n - 1 - pinned) * 230) as f64)));
        })),
        (0.9, Some("8-top-dragged"), Box::new(|b| {
            let (was, now): (Vec<_>, Vec<_>) = (ORDER.with(|o| o.borrow().clone()), b.tabs.here().map(|t| t.id).collect());
            let pinned = b.tabs.here().filter(|t| t.pinned).count();
            println!("dragged: {was:?} to {now:?}, {pinned} pinned");
            check("a tab goes where it's dragged, and not among the pinned ones", now.len() == was.len() && now.get(pinned) == was.last());
            check("and all have their places again", b.ui.chrome.is_right() && super::ui::rows_match(b));
        })),
        (0.1, None, Box::new(|b| (0..9).for_each(|i| { actions::open_tab(b, ["volant://history", "volant://settings", "volant://bookmarks"][i % 3], false); }))),
        (1.4, Some("8-top-many"), Box::new(|b| {
            let all = b.ui.chrome.strip.seen();
            check("many make room for each other", b.ui.chrome.is_right() && all.windows(2).all(|t| t[1].x >= t[0].x + t[0].w));
        })),
        (0.1, None, Box::new(|b| (0..9).for_each(|_| actions::close_current(b)))),
        (0.9, None, Box::new(|b| check("closed, they close up", b.ui.chrome.is_right() && super::ui::rows_match(b)))),
        (0.1, None, Box::new(actions::toggle_sidebar)),
        (0.12, None, Box::new(|b| {
            let at = super::panel::seen(b);
            check("what's along the top is on its way out", !super::theme::lively(b) || at > 0.0 && at < 1.0);
        })),
        (0.8, Some("8-top-hidden"), Box::new(|b| check("and gone", super::panel::seen(b) == 0.0 && !super::panel::is_shown(b)))),
        (0.1, None, Box::new(|b| super::ui::turn(b, false))),
        (0.9, None, Box::new(|b| check("it comes back at the side when that's chosen", super::panel::seen(b) == 1.0 && b.settings.sidebar && b.ui.chrome.is_right()))),
        // There and back before it's there.
        (0.1, None, Box::new(|b| super::ui::turn(b, true))),
        (0.15, None, Box::new(|b| super::ui::turn(b, false))),
        (0.08, None, Box::new(|b| check("nothing cuts the tabs off on their way", !super::theme::lively(b) || b.ui.chrome.flies() && b.ui.chrome.is_open()))),
        (1.42, Some("8-side-again"), Box::new(|b| {
            check("turned round on the way, everything's back", b.ui.chrome.is_right() && b.ui.chrome.seen() == AT.with(|a| a.get()));
            super::ui::turn(b, true);
        })),
        (1.4, None, Box::new(|b| unsafe { super::ffi::gtk_window_set_default_size(b.window, 480, 800) })),
        (1.2, Some("8-top-narrow"), Box::new(|b| {
            check("it fits in a narrow window, too", b.ui.chrome.is_right());
            super::ui::turn(b, false);
        })),
        (1.0, None, Box::new(|b| {
            check("there the tabs at the side wait outside", !super::panel::is_shown(b));
            unsafe { super::ffi::gtk_window_set_default_size(b.window, 1280, 820) };
        })),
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
        page("settings"),
        (0.9, Some("8-narrow-settings"), Box::new(|b| native(b, "settings"))),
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
        // (The plate takes that long to come to rest, on a busy machine.)
        (1.4, None, Box::new(|b| {
            check("back in Work", switcher::is_right(b));
            let work = b.spaces.list[1].id;
            spaces::go(b, 0);
            spaces::remove(b, work);
        })),
        (0.6, None, Box::new(|b| check("all gone", spaces::places(b).len() == 2 && b.tabs.list.iter().all(|t| t.space == 0) && super::ui::rows_match(b) && switcher::is_right(b)))),
    ];
    // The two halves can be run apart, side by side: "main" and "private".
    if std::env::var("VOLANT_SMOKE_PART").map_or(true, |p| p != "main") {
        steps.extend(private());
    }
    if std::env::var("VOLANT_SMOKE_PART").is_ok_and(|p| p == "private") {
        steps = vec![(2.0, None, Box::new(|b| b.settings.onboarded = true))];
        steps.extend(private());
    }
    match std::env::var("VOLANT_SMOKE_PART").as_deref() {
        Ok("fluid") => steps = fluid(),
        Ok("menus") => steps = every_menu(),
        _ => {}
    }
    if let Ok(server) = std::env::var("VOLANT_SMOKE_IMAP") {
        steps = vec![(2.0, None, Box::new(|b| b.settings.onboarded = true))];
        steps.extend(posted(&server));
    }
    steps.push(
        (1.0, None, Box::new(move |b| {
            let title = TITLE.with(|t| t.take());
            let live = b.webs.values().filter(|w| !web::uri(w).is_empty()).count();
            let rss = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
            let kb = rss.lines().find_map(|l| l.strip_prefix("Pss:")).unwrap_or("?").trim().to_string();
            let missing = MISSING.with(|m| m.take()).join(" ");
            let wrong = WRONG.with(|w| w.take()).join(", ");
            let rows = ROWS.with(|r| r.get());
            // (A part of it has no pages from the web, and no tabs that come and go.)
            let part = std::env::var("VOLANT_SMOKE_PART").is_ok_and(|p| p != "main") || std::env::var("VOLANT_SMOKE_IMAP").is_ok();
            let verdict = if !wrong.is_empty() || !part && (!rows || title.is_empty() || live < 4) || !missing.is_empty() { "FAIL" } else { "PASS" };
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
    );
    next(steps.into_iter(), shot);
}

fn next(mut steps: std::vec::IntoIter<(f64, Option<&'static str>, Box<dyn FnOnce(&mut Browser)>)>, shot: impl Fn(&str) + 'static) {
    let Some((secs, name, f)) = steps.next() else { return };
    super::after(secs * crate::shared::enginetest::pace(), move || {
        with(f);
        if let Some(name) = name {
            shot(name);
        }
        next(steps, shot);
    });
}
