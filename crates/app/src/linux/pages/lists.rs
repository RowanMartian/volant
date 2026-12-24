//! History, Bookmarks and Passwords: long lists with a search field. Only the
//! rows on the screen exist, however many there are.

use super::{News, Page};
use crate::os::ffi::*;
use crate::os::gtk::{self, add, clamp, class, column, confirm, icon_button, label, on_press, row, set_text, show, spring, tip, when, word_button, words, CENTER};
use crate::os::{actions, system, ui, with, Browser};
use crate::shared::pages::handle;
use std::cell::{Cell, RefCell};
use std::ffi::c_uint;
use std::rc::{Rc, Weak};
use volant_core::omnibox;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    History,
    Bookmarks,
    Passwords,
}

/// Something in the list.
#[derive(Clone, Default)]
struct Thing {
    url: String,
    title: String,
    sub: String,
    /// When it was, for history.
    at: String,
    /// What's over the first of them.
    head: String,
    /// What tells Volant which it is.
    key: String,
}

/// A line as it's shown: a heading, or one of the things.
#[derive(Clone, Copy)]
enum Line {
    Head(usize),
    Thing(usize),
}

/// The widgets of one row, which show one line after another as the list scrolls.
struct RowParts {
    head: P,
    body: P,
    icon: ui::SiteIcon,
    title: P,
    sub: P,
    at: P,
    /// The line it's showing now.
    line: Cell<c_uint>,
}

struct List {
    kind: Kind,
    root: P,
    /// The title and what's beside it.
    line: P,
    search: P,
    note: P,
    /// The list, or what's said when it's empty.
    scroll: P,
    empty: P,
    model: P,
    things: RefCell<Vec<Thing>>,
    lines: RefCell<Vec<Line>>,
    rows: RefCell<Vec<Weak<RowParts>>>,
    /// The last press was with Ctrl: open it in a new tab.
    ctrl: Cell<bool>,
    /// Passwords come a moment after the page.
    known: Cell<bool>,
}

impl Page for Rc<List> {
    fn root(&self) -> P {
        self.root
    }
    fn focus(&self) {
        unsafe { gtk_widget_grab_focus(self.search) };
    }
    fn search(&self) -> bool {
        self.focus();
        true
    }
    fn narrow(&self, on: bool) {
        // The search field goes under the title.
        unsafe { gtk_orientable_set_orientation(self.line, on as i32) };
    }
    fn hear(&self, b: &Browser, news: &News) {
        match news {
            News::Logins(all, note) if self.kind == Kind::Passwords => {
                *self.things.borrow_mut() = all
                    .iter()
                    .map(|l| Thing {
                        url: format!("https://{}", l.site),
                        title: l.site.clone(),
                        sub: if l.name.is_empty() { "No name".into() } else { l.name.clone() },
                        key: format!("{}\t{}", l.site, l.name),
                        ..Thing::default()
                    })
                    .collect();
                self.known.set(true);
                self.fill();
                if note.starts_with("Password copied") {
                    ui::say(b, note);
                } else {
                    set_text(self.note, note);
                    show(self.note, !note.is_empty());
                }
            }
            News::Icon(host) => {
                for r in self.rows.borrow().iter().filter_map(Weak::upgrade) {
                    if let Some(t) = self.thing(r.line.get()).filter(|t| omnibox::host(&t.url) == *host) {
                        r.icon.set(b, &t.url);
                    }
                }
            }
            _ => {}
        }
    }
}

impl List {
    fn thing(&self, line: c_uint) -> Option<Thing> {
        match self.lines.borrow().get(line as usize)? {
            Line::Thing(i) => self.things.borrow().get(*i).cloned(),
            Line::Head(_) => None,
        }
    }

    /// Shows what matches the search.
    fn fill(&self) {
        let typed = gtk::entry_text(self.search).to_lowercase();
        let asked: Vec<&str> = typed.split_whitespace().collect();
        let things = self.things.borrow();
        let mut lines = Vec::with_capacity(things.len() + 16);
        let mut head = "";
        for (i, t) in things.iter().enumerate() {
            let text = if asked.is_empty() { String::new() } else { format!("{} {} {} {}", t.url, t.title, t.sub, t.head).to_lowercase() };
            if !asked.iter().all(|w| text.contains(w)) {
                continue;
            }
            if t.head != head {
                head = &t.head;
                lines.push(Line::Head(i));
            }
            lines.push(Line::Thing(i));
        }
        let (icon, title, hint) = match self.kind {
            _ if !things.is_empty() => ("system-search", "No Matches", "Try another word."),
            Kind::History => ("document-open-recent", "No History Yet", "Pages you visit will appear here."),
            Kind::Bookmarks => ("user-bookmarks", "No Bookmarks Yet", "Press Ctrl+Shift+D on a page to bookmark it."),
            Kind::Passwords if !self.known.get() => ("dialog-password", "Opening Your Keyring…", ""),
            Kind::Passwords => ("dialog-password", "No Passwords Yet", "Passwords you save will appear here."),
        };
        let n = lines.len();
        drop(things);
        *self.lines.borrow_mut() = lines;
        unsafe {
            adw_status_page_set_icon_name(self.empty, c(&format!("{icon}-symbolic")).as_ptr());
            adw_status_page_set_title(self.empty, c(title).as_ptr());
            adw_status_page_set_description(self.empty, c(hint).as_ptr());
            show(self.empty, n == 0);
            show(self.scroll, n > 0);
            // GTK is only told how many there are; what they say is looked up as they're shown.
            let mut fresh: Vec<Str> = vec![c"".as_ptr(); n];
            fresh.push(NONE);
            gtk_string_list_splice(self.model, 0, g_list_model_get_n_items(self.model), fresh.as_ptr());
        }
    }

    fn drop_thing(&self, key: &str) {
        self.things.borrow_mut().retain(|t| t.key != key);
        let at = unsafe { gtk_adjustment_get_value(gtk_scrolled_window_get_vadjustment(self.scroll)) };
        self.fill();
        let a = unsafe { gtk_scrolled_window_get_vadjustment(self.scroll) };
        crate::os::later(move || unsafe { gtk_adjustment_set_value(a, at) });
    }
}

// ---------------------------------------------------------------- rows

unsafe extern "C" fn drop_parts(p: P) {
    drop(Box::from_raw(p as *mut Rc<RowParts>));
}

/// GTK wants another row.
unsafe extern "C" fn setup(_: P, item: P, list: P) {
    let list = &*(list as *const Rc<List>);
    let outer = column(0);
    let head = label("");
    class(head, "head heading");
    let body = row(12);
    class(body, "entry big");
    let icon = ui::SiteIcon::new(24);
    let (title, sub, at) = (label(""), label(""), label(""));
    gtk_widget_set_hexpand(at, 0);
    class(at, "caption dim-label numeric");
    class(sub, "dim-label caption");
    let parts = Rc::new(RowParts { head, body, icon, title, sub, at, line: Cell::new(c_uint::MAX) });
    let both = if list.kind == Kind::Passwords {
        let w = column(1);
        gtk_widget_set_valign(w, CENTER);
        w
    } else {
        row(10)
    };
    gtk_widget_set_hexpand(both, 1);
    if list.kind != Kind::Passwords {
        // The title says what it needs to, and the site takes the rest.
        gtk_widget_set_hexpand(title, 0);
    }
    add(both, &[title, sub]);
    add(body, &[parts.icon.root, both, at]);
    let which = {
        let (list, parts) = (list.clone(), Rc::downgrade(&parts));
        move || parts.upgrade().and_then(|p| list.thing(p.line.get()))
    };
    if list.kind == Kind::Passwords {
        let w = which.clone();
        let copy = icon_button(gtk::icon("edit-copy", 16), "Copy Password");
        gtk::when_clicked(copy, move |b| if let Some(t) = w() { handle(b, None, "loginCopy", &t.key) });
        let delete = icon_button(gtk::icon("user-trash", 16), "Delete…");
        gtk::when_clicked(delete, move |b| {
            let Some(t) = which() else { return };
            let body = format!("The password for {} on {} is deleted from your {} too.", t.sub, t.title, system::PASSWORD_STORE);
            confirm(b, "Delete Password?", &body, "Delete", move |b| handle(b, None, "loginRemove", &t.key));
        });
        add(body, &[copy, delete]);
    } else {
        let cmd = if list.kind == Kind::History { "removeHistory" } else { "bookmarkRemove" };
        let (w, l) = (which.clone(), list.clone());
        let remove = icon_button(gtk::icon("window-close", 16), "Remove");
        class(remove, "circular");
        gtk::when_clicked(remove, move |b| {
            if let Some(t) = w() {
                handle(b, None, cmd, &t.key);
                l.drop_thing(&t.key);
            }
        });
        add(body, &[remove]);
        on_press(body, 2, move |b, _, _| if let Some(t) = which() { actions::open_tab(b, &t.url, false); });
        // (Known before the row says it was chosen, which it does on letting go.)
        let l = list.clone();
        on_press(body, 1, move |_, _, held| l.ctrl.set(held & 4 != 0));
    }
    add(outer, &[head, body]);
    gtk_list_item_set_child(item, outer);
    let mut rows = list.rows.borrow_mut();
    rows.retain(|r| r.strong_count() > 0);
    rows.push(Rc::downgrade(&parts));
    g_object_set_data_full(item, c"parts".as_ptr(), Box::into_raw(Box::new(parts)) as P, Some(drop_parts));
}

/// A row is to show another line.
unsafe extern "C" fn bind(_: P, item: P, list: P) {
    let list = &*(list as *const Rc<List>);
    let parts = &*(g_object_get_data(item, c"parts".as_ptr()) as *const Rc<RowParts>);
    let at = gtk_list_item_get_position(item);
    parts.line.set(at);
    let Some(line) = list.lines.borrow().get(at as usize).copied() else { return };
    let head = matches!(line, Line::Head(_));
    show(parts.head, head);
    show(parts.body, !head);
    gtk_list_item_set_activatable(item, !head as i32);
    gtk_list_item_set_focusable(item, !head as i32);
    let things = list.things.borrow();
    match line {
        Line::Head(i) => set_text(parts.head, things.get(i).map_or("", |t| &t.head)),
        Line::Thing(i) => {
            let Some(t) = things.get(i) else { return };
            set_text(parts.title, &t.title);
            set_text(parts.sub, &t.sub);
            set_text(parts.at, &t.at);
            tip(parts.body, &if list.kind == Kind::Passwords { String::new() } else { format!("{}\n{}", t.title, omnibox::display(&t.url)) });
            parts.icon.put(omnibox::host(&t.url), None);
            let (parts, url) = (Rc::downgrade(parts), t.url.clone());
            with(move |b| if let Some(p) = parts.upgrade().filter(|p| p.line.get() == at) { p.icon.set(b, &url) });
        }
    }
}

unsafe extern "C" fn chosen(_: P, at: c_uint, list: P) {
    open(&*(list as *const Rc<List>), at);
}

fn open(list: &Rc<List>, at: c_uint) {
    let list = list.clone();
    crate::os::later(move || {
        with(move |b| {
            let Some(t) = list.thing(at).filter(|_| list.kind != Kind::Passwords) else { return };
            if list.ctrl.take() {
                actions::open_tab(b, &t.url, false);
            } else {
                actions::navigate(b, &t.url);
            }
        })
    });
}

unsafe extern "C" fn drop_list(list: P, _: P) {
    drop(Box::from_raw(list as *mut Rc<List>));
}

// ---------------------------------------------------------------- the pages

pub fn make(b: &mut Browser, name: &str) -> Rc<dyn Page> {
    let kind = match name {
        "history" => Kind::History,
        "bookmarks" => Kind::Bookmarks,
        _ => Kind::Passwords,
    };
    let (title, hint) = match kind {
        Kind::History => ("History", "Search history"),
        Kind::Bookmarks => ("Bookmarks", "Search bookmarks"),
        Kind::Passwords => ("Passwords", "Search passwords"),
    };
    unsafe {
        let root = column(0);
        class(root, "page");
        let search = gtk_search_entry_new();
        gtk_search_entry_set_placeholder_text(search, c(hint).as_ptr());
        gtk_widget_set_valign(search, CENTER);
        gtk_widget_set_size_request(search, 160, -1);
        let line = row(12);
        add(line, &[words(title, "title-1"), spring(), search]);
        match kind {
            Kind::Bookmarks => add(line, &[word_button("Import…", "", |b| actions::navigate(b, "volant://import"))]),
            Kind::Passwords => add(line, &[word_button("Import…", "", |b| {
                gtk::choose_file(b, "Import Passwords", "Passwords exported from a browser", &["csv"], |b, text| handle(b, None, "loginImport", &text));
            })]),
            Kind::History => {}
        }
        let top = column(12);
        class(top, "listhead");
        add(top, &[line]);
        let note = words("", "");
        show(note, false);
        if kind == Kind::Passwords {
            let lead = format!("Kept in your {}, not by Volant. On a sign-in page, press the key beside the address to fill one in. To bring yours along, export them from your other browser as a CSV file and import that.", system::PASSWORD_STORE);
            add(top, &[words(&lead, "dim-label")]);
        }
        add(top, &[note]);

        let model = gtk_string_list_new([NONE].as_ptr());
        let factory = gtk_signal_list_item_factory_new();
        let view = gtk_list_view_new(gtk_no_selection_new(model), factory);
        class(view, "things");
        gtk_list_view_set_single_click_activate(view, (kind != Kind::Passwords) as i32);
        let held = adw_clamp_scrollable_new();
        adw_clamp_scrollable_set_maximum_size(held, 760);
        adw_clamp_scrollable_set_tightening_threshold(held, 760);
        adw_clamp_scrollable_set_child(held, view);
        let scroll = gtk_scrolled_window_new();
        gtk_scrolled_window_set_policy(scroll, 2, 1);
        gtk_scrolled_window_set_child(scroll, held);
        gtk_widget_set_vexpand(scroll, 1);
        let empty = adw_status_page_new();
        gtk_widget_set_vexpand(empty, 1);
        add(root, &[clamp(top, 760), scroll, empty]);

        let list = Rc::new(List {
            kind,
            root,
            line,
            search,
            note,
            scroll,
            empty,
            model,
            things: RefCell::default(),
            lines: RefCell::default(),
            rows: RefCell::default(),
            ctrl: Cell::new(false),
            known: Cell::new(false),
        });
        let data = || Box::into_raw(Box::new(list.clone())) as P;
        for (o, signal, f) in [(factory, c"setup", setup as *const ()), (factory, c"bind", bind as *const ()), (view, c"activate", chosen as *const ())] {
            g_signal_connect_data(o, signal.as_ptr(), f, data(), drop_list as *const () as P, 0);
        }
        let l = list.clone();
        when(search, "search-changed", move |_| l.fill());
        // Enter goes to the first of what's found.
        let l = list.clone();
        when(search, "activate", move |_| {
            l.fill();
            let first = l.lines.borrow().iter().position(|x| matches!(x, Line::Thing(_)));
            if let Some(i) = first.filter(|_| !gtk::entry_text(search).trim().is_empty()) {
                open(&l, i as c_uint);
            }
        });

        *list.things.borrow_mut() = match kind {
            Kind::History => history(b),
            Kind::Bookmarks => bookmarks(b),
            Kind::Passwords => Vec::new(),
        };
        list.fill();
        if kind == Kind::Passwords {
            handle(b, None, "loginList", "");
        }
        Rc::new(list)
    }
}

fn history(b: &Browser) -> Vec<Thing> {
    let clock = Clock::new();
    let today = clock.day(crate::os::now() as i64);
    let yesterday = clock.day(crate::os::now() as i64 - 86_400);
    b.history
        .recent(3000)
        .into_iter()
        .map(|p| {
            let day = clock.day(p.last as i64);
            let head = if day == today { "Today".into() } else if day == yesterday { "Yesterday".into() } else { day };
            let host = omnibox::host(&p.url).to_string();
            Thing { title: if p.title.is_empty() { host.clone() } else { p.title.clone() }, sub: host, at: clock.time(p.last as i64), head, key: p.url.clone(), url: p.url.clone() }
        })
        .collect()
}

fn bookmarks(b: &Browser) -> Vec<Thing> {
    // The ones in no folder first, newest first; then each folder.
    let all = &b.bookmarks.list;
    let mut folders: Vec<&str> = Vec::new();
    for m in all {
        if !m.folder.is_empty() && !folders.contains(&m.folder.as_str()) {
            folders.push(&m.folder);
        }
    }
    let loose = all.iter().rev().filter(|m| m.folder.is_empty());
    let filed = folders.iter().flat_map(|f| all.iter().filter(move |m| m.folder == *f));
    loose
        .chain(filed)
        .map(|m| {
            let host = omnibox::host(&m.url).to_string();
            Thing { title: if m.title.is_empty() { host.clone() } else { m.title.clone() }, sub: host, head: m.folder.clone(), key: m.url.clone(), url: m.url.clone(), at: String::new() }
        })
        .collect()
}

/// Days and times, said as the desktop says them.
pub struct Clock {
    twelve: bool,
}

impl Clock {
    pub fn new() -> Self {
        // GNOME's own setting, where there is one.
        let twelve = unsafe {
            let id = c"org.gnome.desktop.interface".as_ptr();
            let source = g_settings_schema_source_get_default();
            if source.is_null() || g_settings_schema_source_lookup(source, id, 1).is_null() {
                false
            } else {
                let s = Obj::own(g_settings_new(id));
                take_text(g_settings_get_string(s.ptr(), c"clock-format".as_ptr())) == "12h"
            }
        };
        Self { twelve }
    }

    fn say(&self, at: i64, how: &std::ffi::CStr) -> String {
        unsafe {
            let d = g_date_time_new_from_unix_local(at);
            if d.is_null() {
                return String::new();
            }
            let t = take_text(g_date_time_format(d, how.as_ptr()));
            g_date_time_unref(d);
            t.trim().to_string()
        }
    }

    fn day(&self, at: i64) -> String {
        self.say(at, c"%A, %B %-e")
    }

    /// The time if it was today, the day if it was this year, or the month.
    pub fn short(&self, at: i64) -> String {
        let now = crate::os::now() as i64;
        if self.day(at) == self.day(now) && (now - at).abs() < 86_400 {
            self.time(at)
        } else if self.say(at, c"%Y") == self.say(now, c"%Y") {
            self.say(at, c"%b %-e")
        } else {
            self.say(at, c"%b %Y")
        }
    }

    /// All of it.
    pub fn full(&self, at: i64) -> String {
        format!("{}, {}, {}", self.day(at), self.say(at, c"%Y"), self.time(at))
    }

    fn time(&self, at: i64) -> String {
        self.say(at, if self.twelve { c"%-I:%M %p" } else { c"%H:%M" })
    }
}
