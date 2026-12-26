//! Settings.

use super::{ago, blocker_status, sheet, thousands, News, Page, Panes};
use crate::os::ffi::*;
use crate::os::gtk::{self, action_row, add, add_rows, choice_row, confirm, group, icon, set_subtitle, show, switch_row, tag, toast, word_button, CENTER};
use crate::os::{actions, help, later, system, with, Browser};
use crate::shared::pages::handle;
use crate::shared::places::{self, PLACES};
use std::cell::{Cell, RefCell};
use std::ffi::c_int;
use std::rc::Rc;
use volant_core::search::ENGINES;
use volant_core::store::AUTO;

/// The parts of it: what comes after # in the address, and what they're called.
const PARTS: [(&str, &str); 6] = [("general", "General"), ("speed", "Speed"), ("privacy", "Privacy"), ("private", "Mail & Vault"), ("spaces", "Spaces"), ("about", "About")];

const LINKS: &str = "https://github.com/RowanMartian/volant";

struct Settings {
    root: P,
    panes: Panes,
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
    bar: [P; 3],
    looks: super::looks::Looks,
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
            News::Tabs => self.looks.tell(b),
            News::Bar => {
                for (r, on) in self.bar.into_iter().zip(places::shown(b)) {
                    gtk::set_switch(r, on);
                }
            }
            News::Spaces => {
                let me = Rc::downgrade(self);
                later(move || with(move |b| if let Some(me) = me.upgrade() { me.show_spaces(b) }));
            }
            News::DefaultBrowser(yes) => self.show_default(*yes),
            _ => {}
        }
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

pub fn make(b: &mut Browser) -> Rc<dyn Page> {
    let s = b.settings.clone();
    let page = sheet("Settings", 640);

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
        action_row("Bookmarks", "Ctrl+Shift+D bookmarks a page", &[go_to("Bookmarks…", "volant://bookmarks")]),
        action_row("Import from Another Browser", "Your bookmarks and history", &[go_to("Import…", "volant://import")]),
        pick("Appearance", "Auto follows the desktop", "appearance", &[("system", "Auto"), ("light", "Light"), ("dark", "Dark")], s.appearance.as_str().into()),
        toggle("Reopen Tabs at Launch", "Pick up where you left off", "restore_session", s.restore_session),
    ]);

    let tabs = group("Tabs");
    let looks = super::looks::Looks::new(b);
    unsafe {
        adw_preferences_group_set_description(tabs, c"Ctrl+Alt+S changes it anywhere. Ctrl+S hides them, for a page and nothing else.".as_ptr());
        adw_preferences_group_add(tabs, looks.root);
    }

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
        toggle("Jet Over the New Tab Page", "It flies past now and then, every 15 to 60 seconds, each time another way", "jet", s.jet),
        toggle("Fly-By When You Search", "The jet streaks across while your results load", "flyby", s.flyby),
        toggle("Animate the Window", "Tabs, panels and buttons move into place", "motion", s.motion),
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
    let bar = [("Mail in the Bar", "bar_mail", s.bar_mail), ("Notes in the Bar", "bar_notes", s.bar_notes), ("Vault in the Bar", "bar_vault", s.bar_vault)].map(|(words, key, on)| {
        let i = ["bar_mail", "bar_notes", "bar_vault"].iter().position(|k| *k == key).unwrap_or(0);
        toggle(words, &format!("Always at {}", PLACES[i].url), key, on)
    });
    add_rows(private, &[pass, lock_after]);
    let around = group("In the Window");
    add_rows(around, &bar);
    add_rows(around, &[toggle("Load Pictures in Mail", "They tell the sender you’ve opened the message. Off, each message asks.", "mail_pictures", s.mail_pictures)]);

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

    let system = group("Default Browser");
    let make_default = word_button("Make Default", "suggested-action", |b| handle(b, None, "makeDefault", ""));
    let default = action_row("", "Links from other apps open in your default browser", &[make_default]);
    add_rows(system, &[default]);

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

    let panes = Panes::new(&PARTS.map(|p| p.1));
    add(page.column, &[panes.bar, panes.stack]);
    for (part, groups) in panes.parts.iter().zip([vec![general, tabs, motion, system], vec![speed], vec![privacy, kept], vec![private, around], vec![spaces], vec![about]]) {
        add(*part, &groups);
    }
    let settings = Rc::new(Settings { root: page.root, panes, memory, blocking, history, spaces, space_rows: RefCell::default(), new_space: Obj::keep(new_space), looks, pass, pass_words: [set_pass, change_pass, clear_pass, unlock], lock_after, bar, default, make_default, setting: Cell::new(false) });
    *me.borrow_mut() = Some(settings.clone());
    settings.show_spaces(b);
    crate::shared::locker::enter(b);
    settings.show_pass(b);
    settings.show_default(system::is_default());
    handle(b, None, "memory", "");
    Rc::new(settings)
}
