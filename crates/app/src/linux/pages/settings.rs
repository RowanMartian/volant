//! Settings.

use super::looks::{Haves, Looks, Shades};
use super::{ago, blocker_status, sheet, thousands, News, Page, Panes};
use crate::os::board::Board;
use crate::os::ffi::*;
use crate::os::gtk::{self, action_row, add, add_rows, choice_row, class, confirm, group, icon, set_subtitle, show, switch_row, tag, toast, word_button, words, CENTER};
use crate::os::{actions, help, later, system, with, Browser};
use crate::shared::pages::handle;
use std::cell::{Cell, RefCell};
use std::ffi::c_int;
use std::rc::Rc;
use volant_core::search::ENGINES;
use volant_core::store::AUTO;
use volant_core::water::Place;

/// A part of it: what comes after # in the address, what it's called, its icon, and what it's about.
struct Part(&'static str, &'static str, &'static str, &'static str);

const PARTS: [Part; 7] = [
    Part("look", "Look", "applications-graphics", "Make Volant yours"),
    Part("general", "General", "preferences-system", "How you search, and how Volant starts"),
    Part("spaces", "Spaces", "focus-windows", "Keep work and everything else apart"),
    Part("privacy", "Privacy", "security-high", "What sites can do, and what’s kept"),
    Part("private", "Mail & Vault", "system-lock-screen", "Mail, Notes and the Vault, and the pass that locks them"),
    Part("speed", "Speed", "power-profile-performance", "Less memory, quicker pages"),
    Part("about", "About", "help-about", "This version, and newer ones"),
];

/// How wide what's beside the parts is with the gap after it, how wide they are at most,
/// and the least room for both.
const BESIDE: f64 = 232.0;
const WIDE: f64 = 640.0;
const LEAST: f64 = 680.0;

const LINKS: &str = "https://github.com/RowanMartian/volant";

struct Settings {
    root: P,
    panes: Rc<Panes>,
    memory: P,
    blocking: P,
    history: P,
    spaces: P,
    space_rows: RefCell<Vec<P>>,
    /// (Kept, as it's taken out and put back.)
    new_space: Obj,
    /// The private folder's pass: what's said of it, and what can be done.
    pass: P,
    pass_words: [P; 4],
    lock_after: P,
    haves: Haves,
    looks: Looks,
    shades: Shades,
    default: P,
    make_default: P,
    /// Rows are being set to what's so, not by the person.
    setting: Cell<bool>,
}

impl Page for Rc<Settings> {
    fn root(&self) -> P {
        self.root
    }
    fn hear(&self, b: &Browser, news: &News) {
        match news {
            News::Memory { used, limit, tabs, asleep } => {
                let size = |mb: u64| if mb >= 1000 { format!("{:.1} GB", mb as f64 / 1024.0).replace(".0 ", " ") } else { format!("{mb} MB") };
                let mut say = format!("Pages take {} now", size(*used));
                say += &if *limit > 0 { format!(" of {}. Over that, the least needed tabs sleep.", size(*limit)) } else { ".".into() };
                if *asleep > 0 {
                    say += &format!(" {asleep} of {tabs} tabs asleep.");
                }
                set_subtitle(self.memory, &say);
            }
            News::Blocker => {
                set_subtitle(self.blocking, &blocker_line(b));
                self.setting.set(true);
                gtk::set_switch(self.blocking, b.settings.ublock);
                self.setting.set(false);
            }
            News::Locker(_) => self.show_pass(b),
            News::Tabs => {
                self.looks.tell(b);
                self.shades.tell(b);
            }
            News::Look => self.shades.tell(b),
            News::Bar => self.haves.tell(b),
            News::Spaces => {
                let me = Rc::downgrade(self);
                later(move || with(move |b| if let Some(me) = me.upgrade() { me.show_spaces(b) }));
            }
            News::DefaultBrowser(yes) => self.show_default(*yes),
            _ => {}
        }
    }
    fn place(&self) -> &'static str {
        PARTS.get(self.panes.now()).map_or("", |p| p.0)
    }
    fn go(&self, place: &str) {
        if let Some(i) = PARTS.iter().position(|p| p.0 == place) {
            self.panes.show(i);
        }
    }
}

fn blocker_line(b: &Browser) -> String {
    let (sh, s) = (&b.blocking.shield, &b.settings);
    if !s.ublock || !sh.status.is_empty() || !sh.error.is_empty() {
        return blocker_status(b);
    }
    let n = sh.counts();
    format!("Powered by uBlock · {} rules, {} scriptlets · lists updated {}", thousands(n.network), thousands(n.scriptlets), ago(s.lists_updated))
}

impl Settings {
    fn show_default(&self, yes: bool) {
        unsafe { adw_preferences_row_set_title(self.default, if yes { c"Volant Is Your Default Browser" } else { c"Volant Is Not Your Default Browser" }.as_ptr()) };
        show(self.make_default, !yes);
    }

    fn show_pass(&self, b: &Browser) {
        let l = &b.locker;
        let (has, locked) = (l.has_pass(), l.is_locked());
        set_subtitle(self.pass, if l.converting { "One moment: everything is being changed over" } else if locked { "Locked. Unlock it to change the pass." } else if has { "Everything is encrypted (AES-256). If you forget it, nobody can open the folder." } else { "None. Anyone who uses this computer as you can open them." });
        for (w, on) in self.pass_words.into_iter().zip([!has, has && !locked, has && !locked, locked]) {
            show(w, on);
            unsafe { gtk_widget_set_sensitive(w, (!l.converting && !l.busy) as c_int) };
        }
        show(self.lock_after, has);
    }

    fn show_spaces(self: &Rc<Self>, b: &mut Browser) {
        for r in self.space_rows.borrow_mut().drain(..) {
            unsafe { adw_preferences_group_remove(self.spaces, r) };
        }
        unsafe { adw_preferences_group_remove(self.spaces, self.new_space.ptr()) };
        let mut rows = Vec::new();
        for s in &b.spaces.list {
            let (id, name) = (s.id, s.name.clone());
            let r = gtk::entry_row("Name", &name);
            unsafe { adw_entry_row_set_show_apply_button(r, 1) };
            gtk::when(r, "apply", move |b| handle(b, None, "spaceRename", &format!("{id}\t{}", gtk::entry_text(r).trim())));
            if id != 0 {
                let delete = gtk::icon_button(icon("user-trash", 16), "Delete…");
                gtk::when_clicked(delete, move |b| {
                    confirm(b, &format!("Delete “{name}”?"), "Its tabs close, and its sign-ins and site data are deleted.", "Delete", move |b| handle(b, None, "spaceRemove", &id.to_string()));
                });
                unsafe { adw_entry_row_add_suffix(r, delete) };
            }
            rows.push(r);
        }
        add_rows(self.spaces, &rows);
        add_rows(self.spaces, &[self.new_space.ptr()]);
        show(self.new_space.ptr(), b.spaces.list.len() < 8);
        *self.space_rows.borrow_mut() = rows;
    }
}

/// A switch for a setting that's on or off.
pub fn toggle(title: &str, sub: &str, key: &'static str, on: bool) -> P {
    switch_row(title, sub, on, move |b, on| handle(b, None, "set", &format!("{key}={}", on as u8)))
}

/// [`toggle`], for something that's Canard's doing.
fn canards(title: &str, sub: &str, key: &'static str, on: bool) -> P {
    let r = toggle(title, sub, key, on);
    tag(r, title, "Canard");
    r
}

fn go_to(words: &str, url: &'static str) -> P {
    word_button(words, "", move |b| actions::navigate(b, url))
}

/// Rows to choose a number or a word in. `now`, if it's none of `all`, is offered too.
fn pick(title: &str, sub: &str, key: &'static str, all: &[(&str, &str)], now: String) -> P {
    let mut all: Vec<(String, String)> = all.iter().map(|(v, w)| (v.to_string(), w.to_string())).collect();
    if !all.iter().any(|a| a.0 == now) {
        // Set by hand in the settings file.
        all.push((now.clone(), if key == "memory_limit" { format!("{now} MB") } else { format!("After {now} minutes") }));
    }
    let words: Vec<&str> = all.iter().map(|a| a.1.as_str()).collect();
    let at = all.iter().position(|a| a.0 == now).unwrap_or(0);
    let values: Vec<String> = all.iter().map(|a| a.0.clone()).collect();
    choice_row(title, sub, &words, at, move |b, i| if let Some(v) = values.get(i) { handle(b, None, "set", &format!("{key}={v}")) })
}

/// Puts what there is to choose from beside what's in it, both in the middle; or in a
/// row over it, where there isn't the room.
fn frame(scroll: P, beside: P, title: P, panes: Rc<Panes>, heads: Vec<P>) -> P {
    let side = gtk::column(18);
    let name = words("Settings", "title-2");
    unsafe {
        gtk_widget_set_margin_start(name, 12);
        gtk_widget_set_margin_top(side, 48);
    }
    add(side, &[name, beside]);
    let board = Board::new();
    board.add(scroll);
    board.add(side);
    board.ask(340.0, 200.0);
    let (was, clamp) = (Cell::new(None), unsafe { gtk_scrolled_window_get_child(scroll) });
    board.plan(move |b, w, h| {
        let both = w >= LEAST;
        b.put(scroll, Place::new(0.0, 0.0, w, h));
        let left = ((w - BESIDE - WIDE) / 2.0).max(0.0);
        b.put(side, Place::new(left + 18.0, 0.0, BESIDE - 28.0, h));
        if was.replace(Some(both)) != Some(both) {
            let (panes, heads, me) = (panes.clone(), heads.clone(), b.root);
            // (Not while places are given out.)
            later(move || unsafe {
                show(side, both);
                [title, panes.bar].into_iter().for_each(|w| show(w, !both));
                heads.iter().for_each(|w| show(*w, both));
                gtk_widget_set_margin_start(clamp, if both { BESIDE as c_int } else { 0 });
                panes.slide(!both);
                // It needs what the parts do, in a narrow window.
                let mut least = 0;
                gtk_widget_measure(scroll, 0, -1, &mut least, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
                if let Some(b) = Board::of(me) {
                    b.ask(least as f64 - if both { BESIDE } else { 0.0 }, 200.0);
                }
            });
        }
    });
    class(board.root, "page");
    board.root
}

pub fn make(b: &mut Browser) -> Rc<dyn Page> {
    let s = b.settings.clone();
    let page = sheet("", WIDE as c_int);

    let general = group("");
    let engines: Vec<(&str, &str)> = ENGINES.iter().map(|e| (e.id, e.name)).collect();
    let limit = if s.memory_limit == AUTO { "auto".into() } else { s.memory_limit.to_string() };
    let memory = pick(
        "Memory Limit",
        "When pages go over it, the tabs you’d miss least go to sleep.",
        "memory_limit",
        &[("auto", "Automatic"), ("1024", "1 GB"), ("2048", "2 GB"), ("3072", "3 GB"), ("4096", "4 GB"), ("8192", "8 GB"), ("0", "No limit")],
        limit,
    );
    tag(memory, "Memory Limit", "Canard");
    add_rows(general, &[
        pick("Search Engine", "Used for anything that isn’t an address", "engine", &engines, volant_core::search::engine(&s.engine).id.into()),
        toggle("Reopen Tabs at Launch", "Pick up where you left off", "restore_session", s.restore_session),
    ]);
    let bookmarks = group("Bookmarks");
    add_rows(bookmarks, &[
        action_row("Your Bookmarks", "Ctrl+Shift+D bookmarks a page", &[go_to("Bookmarks…", "volant://bookmarks")]),
        action_row("From Another Browser", "Bring your bookmarks and history over", &[go_to("Import…", "volant://import")]),
    ]);

    let (looks, shades, haves) = (Looks::new(b), Shades::new(b), Haves::new(b));
    let look = [
        ("Tabs", looks.root, "Ctrl+Alt+S switches at any time. Ctrl+S hides them, for a page and nothing else."),
        ("Light or Dark", shades.root, ""),
        ("Buttons Beside Settings", haves.root, "Without a button, each is still at its address, such as volant://mail."),
    ].map(|(name, w, says)| {
        let g = group(name);
        unsafe { adw_preferences_group_add(g, w) };
        if !says.is_empty() {
            let l = words(says, "caption dim-label");
            unsafe { gtk_widget_set_margin_top(l, 8) };
            unsafe { adw_preferences_group_add(g, l) };
        }
        g
    });

    let speed = group("");
    add_rows(speed, &[
        pick(
            "Sleep Background Tabs",
            "Frees memory. They come back as you left them.",
            "suspend_minutes",
            &[("5", "After 5 minutes"), ("10", "After 10 minutes"), ("20", "After 20 minutes"), ("60", "After 1 hour"), ("0", "Never")],
            s.suspend_minutes.to_string(),
        ),
        memory,
        canards("Instant Pages", "Loads a site you open often while you’re still typing its address, so it’s there when you press Enter.", "instant", s.instant),
        canards("Speed Up Pages", "Connects to a link’s site as you point at it, and lets pages use scheduling features that keep scrolling smooth.", "canard", s.canard),
    ]);

    let motion = group("Motion");
    unsafe { adw_preferences_group_set_description(motion, c"When the desktop is set to reduce animation, all of it keeps still.".as_ptr()) };
    add_rows(motion, &[
        toggle("Animate the Window", "Tabs, panels and buttons move into place", "motion", s.motion),
        toggle("Jet Over the New Tab Page", "It flies past now and then, each time another way", "jet", s.jet),
        toggle("Fly-By When You Search", "The jet streaks across while your results load", "flyby", s.flyby),
    ]);

    let privacy = group("On Websites");
    let me: Rc<RefCell<Option<Rc<Settings>>>> = Rc::default();
    let m = me.clone();
    let blocking = switch_row("Block Ads and Trackers", &blocker_line(b), s.ublock, move |b, on| {
        if !m.borrow().as_ref().is_some_and(|m| m.setting.get()) && b.settings.ublock != on {
            handle(b, None, "set", &format!("ublock={}", on as u8));
        }
    });
    let count = |b: &Browser| if b.history.is_empty() { "Nothing remembered yet".to_string() } else { format!("{} remembered", super::count(b.history.len(), "page")) };
    let m = me.clone();
    let history = action_row("Browsing History", &count(b), &[go_to("View", "volant://history"), word_button("Clear History…", "", move |b| {
        let m = m.clone();
        confirm(b, "Clear All Browsing History?", "Volant forgets every page you’ve visited.", "Clear History", move |b| {
            handle(b, None, "clearHistory", "");
            if let Some(m) = m.borrow().as_ref() {
                set_subtitle(m.history, "Nothing remembered yet");
            }
            toast(b, "History cleared");
        });
    })]);
    add_rows(privacy, &[
        blocking,
        action_row("Filter Lists, My Filters and Trusted Sites", "uBlock Origin’s lists and settings", &[go_to("Blocker Settings…", "volant://blocker")]),
        canards("Click to Load Embeds", "YouTube, maps, music and posts inside other sites wait until you press them. Pages load faster, and those sites don’t learn you were there.", "embeds", s.embeds),
        canards("Clean Links", "Takes tracking codes such as utm_source and fbclid off addresses", "clean_links", s.clean_links),
    ]);
    let kept = group("Kept on This Computer");
    add_rows(kept, &[
        toggle("Offer to Save Passwords", "In the system’s own password store, and only when you say so", "passwords", s.passwords),
        action_row("Saved Passwords", "See, copy, import or delete them", &[go_to("Passwords…", "volant://passwords")]),
        history,
        action_row("Cookies and Website Data", "Signs you out of websites", &[word_button("Clear Data…", "", |b| {
            confirm(b, "Remove All Cookies and Website Data?", "You will be signed out of websites.", "Clear Data", |b| {
                handle(b, None, "clearData", "");
                toast(b, "Website data cleared");
            });
        })]),
    ]);

    let private = group("Private Folder");
    unsafe { adw_preferences_group_set_description(private, c"Mail, Notes and the Vault share a private folder on this computer. With a pass, everything in it is encrypted.".as_ptr()) };
    let set_pass = word_button("Set a Pass…", "suggested-action", |b| super::private::ask_pass(b, super::private::Ask::Set));
    let change_pass = word_button("Change…", "", |b| super::private::ask_pass(b, super::private::Ask::Change));
    let clear_pass = word_button("Remove…", "", |b| super::private::ask_pass(b, super::private::Ask::Clear));
    let unlock = word_button("Unlock…", "", |b| actions::navigate(b, "volant://vault"));
    let pass = action_row("Pass", "", &[set_pass, change_pass, clear_pass, unlock]);
    let lock_after = pick("Lock Again", "When none of them has been used for a while", "lock_minutes", &[("5", "After 5 minutes"), ("10", "After 10 minutes"), ("30", "After 30 minutes"), ("60", "After 1 hour"), ("0", "When Volant closes")], s.lock_minutes.to_string());
    add_rows(private, &[pass, lock_after]);
    let mail = group("Mail");
    add_rows(mail, &[toggle("Load Pictures in Mail", "They tell the sender you’ve opened the message. Off, each message asks.", "mail_pictures", s.mail_pictures)]);

    let spaces = group("");
    unsafe { adw_preferences_group_set_description(spaces, c"Each space has its own tabs, sign-ins and site data, so you can be signed in to a site twice. History and favourites are shared.".as_ptr()) };
    let new_space = gtk::entry_row("New space, such as Work", "");
    unsafe { adw_entry_row_set_show_apply_button(new_space, 1) };
    gtk::when(new_space, "apply", move |b| {
        let name = gtk::entry_text(new_space).trim().to_string();
        if !name.is_empty() {
            gtk::set_entry(new_space, "");
            handle(b, None, "spaceAdd", &name);
            toast(b, "Space added. It’s next to your others.");
        }
    });
    add_rows(spaces, &[new_space]);

    let make_default = word_button("Make Default", "suggested-action", |b| handle(b, None, "makeDefault", ""));
    let default = action_row("", "Links from other apps open in your default browser", &[make_default]);
    add_rows(general, &[default]);

    let about = group("");
    let version = format!("Version {}{}", crate::VERSION, crate::COMMIT.map(|c| format!(" ({})", &c[..c.len().min(7)])).unwrap_or_default());
    let source = word_button("View", "", |b| actions::navigate(b, LINKS));
    let more = word_button("About…", "", help::about);
    let volant = action_row("Volant", &version, &[more]);
    // The installer puts a program for it beside Volant's own.
    let ours = std::env::current_exe().is_ok_and(|p| p.with_file_name("volant-update").exists());
    let updates = if ours { "Run volant-update in a terminal, and it gets the newest build" } else { "They come from where you installed Volant" };
    unsafe {
        let logo = gtk_image_new_from_icon_name(c(crate::os::APP_ID).as_ptr());
        gtk_image_set_pixel_size(logo, 32);
        gtk_widget_set_valign(logo, CENTER);
        adw_action_row_add_prefix(volant, logo);
    }
    add_rows(about, &[volant, action_row("Keyboard Shortcuts", "Everything the keyboard can do", &[word_button("View", "", help::shortcuts)]), action_row("Source Code", "Free and open, under the MIT licence", &[source]), action_row("Updates", updates, &[])]);

    let (panes, beside) = Panes::beside(&[0, 1, 2, 3, 4, 5, 6].map(|i| (PARTS[i].1, PARTS[i].2)));
    let title = words("Settings", "title-1");
    add(page.column, &[title, panes.bar, panes.stack]);
    let [tabs, shade, buttons] = look;
    let heads: Vec<P> = PARTS.iter().zip(&panes.parts).zip([vec![tabs, shade, buttons, motion], vec![general, bookmarks], vec![spaces], vec![privacy, kept], vec![private, mail], vec![speed], vec![about]]).map(|((part, col), groups)| {
        let head = gtk::column(2);
        add(head, &[words(part.1, "title-2"), words(part.3, "dim-label")]);
        add(*col, &[head]);
        add(*col, &groups);
        head
    }).collect();
    let root = frame(page.root, beside, title, panes.clone(), heads);
    let settings = Rc::new(Settings { root, panes, memory, blocking, history, spaces, space_rows: RefCell::default(), new_space: Obj::keep(new_space), looks, shades, haves, pass, pass_words: [set_pass, change_pass, clear_pass, unlock], lock_after, default, make_default, setting: Cell::new(false) });
    *me.borrow_mut() = Some(settings.clone());
    settings.show_spaces(b);
    crate::shared::locker::enter(b);
    settings.show_pass(b);
    settings.show_default(system::is_default());
    handle(b, None, "memory", "");
    Rc::new(settings)
}
