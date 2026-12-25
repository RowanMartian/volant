//! Mail: every account's messages in one list, and the one that's open beside it.

use super::lists::Clock;
use super::private::{self, frame, Head};
use super::{News, Page};
use crate::os::ffi::*;
use crate::os::gtk::{self, add, class, column, icon, icon_button, label, row, set_class, set_icon, set_text, show, tip, when, when_clicked, word_button, words, CENTER};
use crate::os::{actions, later, menu, water, with, Browser};
use crate::shared::mail::{self, Health, Which, SERVICES};
use crate::shared::menus::{Icon, Item};
use crate::shared::palette::tile;
use std::cell::{Cell, RefCell};
use std::ffi::{c_int, c_uint};
use std::rc::Rc;
use std::sync::Arc;
use volant_core::imap::{Role, ROLES};
use volant_core::mime::Message;
use volant_core::shelf;

/// A row's widgets, and which message it is.
struct Line {
    which: Which,
    root: P,
    from: P,
    at: P,
    subject: P,
    preview: P,
    dot: P,
    star: P,
    clip: P,
}

struct Mail {
    root: P,
    head: Head,
    /// Mail, or the form for an account.
    body: P,
    both: P,
    side: P,
    folder: P,
    whose: P,
    new_only: P,
    search: P,
    state: P,
    list: P,
    more: P,
    none: P,
    lines: RefCell<Vec<Line>>,
    desk: P,
    empty: P,
    letter: P,
    back: P,
    subject: P,
    face: P,
    from: P,
    to: P,
    at: P,
    seen: P,
    star: P,
    pictures: P,
    held: P,
    view: Obj,
    clips: P,
    // ---- the form
    form: P,
    welcome: P,
    services: Vec<P>,
    fields: P,
    how: P,
    link: P,
    email: P,
    pass: P,
    server: P,
    wrong: P,
    add: P,
    cancel: P,
    service: Cell<usize>,

    role: Cell<Role>,
    account: Cell<Option<u32>>,
    unread: Cell<bool>,
    open: Cell<Option<Which>>,
    /// The person wants this one's pictures.
    loads: Cell<Option<Which>>,
    narrow: Cell<bool>,
}

impl Page for Rc<Mail> {
    fn root(&self) -> P {
        self.root
    }
    fn focus(&self) {
        unsafe { gtk_widget_grab_focus(if self.is_adding() { self.email } else { self.list }) };
    }
    fn hear(&self, b: &Browser, news: &News) {
        match news {
            News::Mail(role) => {
                self.look(b);
                if role.is_none_or(|r| r == self.role.get()) || b.mail.found.is_some() {
                    self.fill(b);
                }
            }
            News::MailAdded("ok") => {
                for e in [self.email, self.pass, self.server] {
                    gtk::set_entry(e, "");
                }
                set_text(self.wrong, "");
                self.account.set(None);
                self.show_form(b, false);
            }
            News::MailAdded(why) => {
                let busy = b.mail.adding;
                set_text(self.wrong, if busy { "Signing in…" } else { why });
                set_class(self.wrong, "error", !busy && !why.is_empty());
                show(self.wrong, busy || !why.is_empty());
                unsafe { gtk_widget_set_sensitive(self.add, !busy as c_int) };
            }
            News::MailOpen(w, got) if self.open.get() == Some(*w) => match got {
                Ok(m) => self.put(b, *w, m),
                Err(why) => set_text(self.state, why),
            },
            News::Motion => {
                if let Some((w, m)) = b.mail.open.as_ref().filter(|o| self.open.get() == Some(o.0)) {
                    self.put(b, *w, m);
                }
            }
            News::Locker(_) => self.head.look(b),
            _ => {}
        }
    }
    fn narrow(&self, on: bool) {
        self.narrow.set(on);
        self.arrange();
    }
    fn search(&self) -> bool {
        unsafe { gtk_widget_grab_focus(self.search) };
        true
    }
    fn go(&self, place: &str) {
        if place == "first" {
            let me = self.clone();
            later(move || with(move |b| me.step(b, 0)));
        }
    }
    fn key(&self, b: &mut Browser, mods: c_uint, key: c_uint) -> bool {
        // The arrows go from message to message, unless something's being typed.
        let typing = unsafe {
            let f = gtk_window_get_focus(b.window);
            !f.is_null() && (gtk_widget_is_ancestor(f, self.search) != 0 || gtk_widget_is_ancestor(f, self.form) != 0 || f == self.search)
        };
        if mods != 0 || typing || self.is_adding() {
            return false;
        }
        match key {
            0xff52 => self.step(b, -1),
            0xff54 => self.step(b, 1),
            0xffff => self.move_to(b, Role::Trash),
            0xff1b if self.narrow.get() && self.open.get().is_some() => {
                self.open.set(None);
                self.arrange();
            }
            _ => return false,
        }
        true
    }
}

/// The tile behind a sender's first letter.
fn face(l: P, name: &str) {
    let ch = name.chars().find(|c| c.is_alphanumeric()).map_or("•".into(), |c| c.to_uppercase().to_string());
    set_text(l, &ch);
    for i in 0..8 {
        set_class(l, &format!("tile{i}"), i == tile(name));
    }
}

impl Mail {
    fn is_adding(&self) -> bool {
        unsafe { gtk_stack_get_visible_child(self.body) == self.form }
    }

    fn arrange(&self) {
        let (narrow, open) = (self.narrow.get(), self.open.get().is_some());
        show(self.side, !narrow || !open);
        show(self.desk, !narrow || open);
        show(self.back, narrow);
        set_class(self.side, "alone", narrow);
        unsafe { gtk_widget_set_hexpand(self.side, narrow as c_int) };
    }

    fn show_form(&self, b: &Browser, on: bool) {
        let first = b.mail.accounts.is_empty();
        show(self.cancel, !first);
        show(self.welcome, first);
        unsafe { gtk_stack_set_visible_child(self.body, if on { self.form } else { self.both }) };
        for w in [self.folder, self.whose, self.new_only, self.search] {
            show(w, !on);
        }
        show(self.whose, !on && b.mail.accounts.len() > 1);
    }

    /// The folder and account that are shown, and how things are.
    fn look(&self, b: &Browser) {
        if !b.mail.loaded {
            return;
        }
        let first = b.mail.accounts.is_empty();
        if first || self.is_adding() && !b.mail.adding && gtk::entry_text(self.email).is_empty() && !gtk::is_shown(self.cancel) {
            self.show_form(b, first);
        }
        if self.account.get().is_some_and(|id| b.mail.accounts.iter().all(|a| a.id != id)) {
            self.account.set(None);
        }
        let new = mail::unread(b, self.account.get());
        let role = self.role.get();
        set_label(self.folder, &if role == Role::Inbox && new > 0 { format!("Inbox  {new}") } else { role.title().into() });
        set_label(self.whose, self.account.get().and_then(|id| b.mail.accounts.iter().find(|a| a.id == id)).map_or("All accounts", |a| &a.email));
        show(self.whose, b.mail.accounts.len() > 1 && !self.is_adding());
        set_class(self.new_only, "on", self.unread.get());
        let bad: Vec<String> = b.mail.accounts.iter().filter_map(|a| match b.mail.health.get(&a.id) {
            Some(Health::Bad(why)) => Some(format!("{}: {why}", a.email)),
            _ => None,
        }).collect();
        let busy = b.mail.health.values().any(|h| *h == Health::Busy);
        let says = if !bad.is_empty() { bad.join("\n") } else if busy { "Checking…".into() } else { String::new() };
        set_text(self.state, &says);
        set_class(self.state, "error", !bad.is_empty());
        show(self.state, !says.is_empty());
    }

    fn fill(self: &Rc<Self>, b: &Browser) {
        let typed = gtk::entry_text(self.search);
        let found = b.mail.found.as_ref().filter(|f| f.0 == typed.trim());
        let all: Vec<(u32, Role, &mail::Head)> = match found {
            Some((_, all)) => all.iter().filter(|f| self.account.get().is_none_or(|a| a == f.0)).map(|f| (f.0, f.1, &f.2)).collect(),
            None => mail::list(b, self.role.get(), self.account.get(), &typed, self.unread.get()),
        };
        let clock = Clock::new();
        let same = {
            let lines = self.lines.borrow();
            lines.len() == all.len() && lines.iter().zip(&all).all(|(l, m)| l.which == (m.0, m.1, m.2.uid))
        };
        if !same {
            unsafe {
                for l in self.lines.borrow_mut().drain(..) {
                    gtk_list_box_remove(self.list, l.root);
                }
                for m in &all {
                    let l = line((m.0, m.1, m.2.uid));
                    gtk_list_box_insert(self.list, l.root, -1);
                    self.lines.borrow_mut().push(l);
                }
            }
        }
        for (l, (account, role, h)) in self.lines.borrow().iter().zip(&all) {
            let sent = *role == Role::Sent;
            set_text(l.from, &if sent { format!("To {}", h.to) } else { h.from.shown().to_string() });
            set_text(l.at, &clock.short(h.date as i64));
            set_text(l.subject, if h.subject.is_empty() { "No subject" } else { &h.subject });
            let preview = h.preview.as_deref().unwrap_or("");
            set_text(l.preview, preview);
            show(l.preview, !preview.is_empty());
            set_class(l.root, "new", !h.seen);
            show(l.dot, !h.seen);
            show(l.star, h.flagged);
            show(l.clip, h.attached);
            let whose = b.mail.accounts.iter().find(|a| a.id == *account).map_or("", |a| &a.email);
            tip(l.root, if b.mail.accounts.len() > 1 { whose } else { "" });
        }
        let at = self.open.get().and_then(|w| self.lines.borrow().iter().find(|l| l.which == w).map(|l| l.root));
        unsafe { gtk_list_box_select_row(self.list, at.unwrap_or(NULL)) };
        let searching = !typed.trim().is_empty();
        let busy = b.mail.health.values().any(|h| *h == Health::Busy);
        set_text(self.none, if busy { "" } else if searching { "Nothing found" } else if self.unread.get() { "Everything’s been read" } else { "Nothing here" });
        show(self.none, all.is_empty());
        show(self.more, searching && found.is_none() || !searching && mail::has_more(b, self.role.get(), self.account.get()));
        unsafe { gtk_button_set_label(self.more, if searching { c"Search All Mail".as_ptr() } else { c"Older Messages".as_ptr() }) };
        // The one that's open may have been changed, or gone.
        match self.open.get().and_then(|w| Some((w, mail::head(b, w)?))) {
            Some((_, h)) => self.marks(h),
            None if self.open.take().is_some() => self.shut(),
            None => {}
        }
    }

    fn marks(&self, h: &mail::Head) {
        set_class(self.star, "on", h.flagged);
        tip(self.star, if h.flagged { "Remove the Star" } else { "Star" });
        tip(self.seen, if h.seen { "Mark as Unread" } else { "Mark as Read" });
        unsafe { set_icon(gtk_button_get_child(self.seen), if h.seen { "mail-unread" } else { "mail-read" }) };
    }

    fn shut(&self) {
        show(self.letter, false);
        show(self.empty, true);
        unsafe { webkit_web_view_load_alternate_html(self.view.ptr(), c"".as_ptr(), c"about:blank".as_ptr(), NONE) };
        self.arrange();
    }

    fn open(self: &Rc<Self>, b: &mut Browser, w: Which) {
        self.open.set(Some(w));
        self.arrange();
        for l in self.lines.borrow().iter().filter(|l| l.which == w) {
            unsafe { gtk_list_box_select_row(self.list, l.root) };
        }
        mail::open(b, w);
    }

    /// Shows a message.
    fn put(&self, b: &Browser, w: Which, m: &Arc<Message>) {
        let clock = Clock::new();
        let from = m.from.shown().to_string();
        set_text(self.subject, if m.subject.is_empty() { "No subject" } else { &m.subject });
        face(self.face, &from);
        set_text(self.from, &if m.from.name.is_empty() { from } else { format!("{}  ·  {}", m.from.name, m.from.email) });
        let to: Vec<&str> = m.to.iter().chain(&m.cc).map(|p| p.shown()).collect();
        set_text(self.to, &if to.is_empty() { String::new() } else { format!("To {}", to.join(", ")) });
        show(self.to, !to.is_empty());
        let date = mail::head(b, w).map_or(m.date, |h| h.date);
        set_text(self.at, &clock.full(date as i64));
        let pictures = b.settings.mail_pictures || self.loads.get() == Some(w);
        show(self.pictures, !pictures && mail::calls_out(m));
        let page = mail::page(m, pictures, private::is_dark());
        set_class(self.held, "white", m.html.is_some());
        unsafe {
            let clear = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
            webkit_web_view_set_background_color(self.view.ptr(), &clear);
            webkit_web_view_load_alternate_html(self.view.ptr(), c(&page).as_ptr(), c"about:blank".as_ptr(), NONE);
            while !gtk_widget_get_first_child(self.clips).is_null() {
                gtk_flow_box_remove(self.clips, gtk_widget_get_first_child(self.clips));
            }
            for (i, a) in m.attachments.iter().enumerate() {
                let chip = row(8);
                let (name, size) = (label(&a.name), label(&shelf::size(a.data.len() as u64)));
                gtk_label_set_max_width_chars(name, 22);
                gtk_widget_set_hexpand(size, 0);
                class(size, "caption dim-label");
                let mark = match shelf::kind(&a.name).0 {
                    shelf::Kind::Photo => "image-x-generic",
                    shelf::Kind::Video => "video-x-generic",
                    shelf::Kind::Audio => "audio-x-generic",
                    shelf::Kind::Pdf | shelf::Kind::Text => "x-office-document",
                    shelf::Kind::Other => "mail-attachment",
                };
                add(chip, &[icon(mark, 16), name, size]);
                let press = gtk::button(chip, &a.name);
                class(press, "clip");
                when(press, "clicked", move |b| {
                    menu::list(b, press, vec![vec![Item::new("Save to Downloads", SAVE, move |b| mail::save(b, i, false)), Item::new("Keep in the Vault", KEEP, move |b| mail::save(b, i, true))]]);
                });
                gtk_flow_box_append(self.clips, press);
            }
        }
        show(self.clips, !m.attachments.is_empty());
        show(self.empty, false);
        show(self.letter, true);
    }

    fn step(self: &Rc<Self>, b: &mut Browser, by: i32) {
        let to = {
            let lines = self.lines.borrow();
            let at = self.open.get().and_then(|w| lines.iter().position(|l| l.which == w));
            let to = at.map_or(0, |i| (i as i32 + by).clamp(0, lines.len() as i32 - 1)) as usize;
            lines.get(to).map(|l| (l.which, l.root))
        };
        if let Some((w, r)) = to {
            unsafe { gtk_widget_grab_focus(r) };
            self.open(b, w);
        }
    }

    /// Puts the message that's open away, and opens the next.
    fn move_to(self: &Rc<Self>, b: &mut Browser, to: Role) {
        let Some(w) = self.open.get() else { return };
        let next = {
            let lines = self.lines.borrow();
            let at = lines.iter().position(|l| l.which == w);
            at.and_then(|i| lines.get(i + 1).or_else(|| lines.get(i.wrapping_sub(1)))).map(|l| l.which)
        };
        self.open.set(None);
        mail::put(b, w, to);
        gtk::toast(b, if to == Role::Trash { "Moved to the trash" } else { "Archived" });
        match next.filter(|_| !self.narrow.get()) {
            Some(n) => self.open(b, n),
            None => self.shut(),
        }
    }

    fn pick(&self, i: usize) {
        let s = &SERVICES[i];
        self.service.set(i);
        for (n, w) in self.services.iter().enumerate() {
            set_class(*w, "on", n == i);
        }
        set_text(self.how, s.how);
        show(self.how, true);
        show(self.link, !s.at.is_empty());
        unsafe { gtk_button_set_label(self.link, c(match s.id { "proton" => "Get Bridge", "outlook" => "Open Outlook", _ => "Make One" }).as_ptr()) };
        show(self.server, s.id == "other");
        show(self.fields, s.id != "outlook");
        show(self.wrong, false);
    }

    fn sign_in(&self, b: &mut Browser) {
        let t = |e| gtk::entry_text(e);
        let s = &SERVICES[self.service.get()];
        let server = if s.id == "other" { t(self.server) } else { String::new() };
        mail::add(b, s.id, &t(self.email), &t(self.pass), &server);
    }
}

fn set_label(b: P, t: &str) {
    unsafe { set_text(gtk_widget_get_first_child(gtk_button_get_child(b)), t) };
}

const SAVE: Icon = Icon("folder-download", "square.and.arrow.down");
const KEEP: Icon = Icon("system-lock-screen", "lock");
const ONE: Icon = Icon("avatar-default", "person");
const ALL: Icon = Icon("system-users", "person.2");
const ADD: Icon = Icon("list-add", "plus");
const REMOVE: Icon = Icon("user-trash", "trash");

fn picture_of(r: Role) -> Icon {
    match r {
        Role::Inbox => Icon("mail-unread", "tray"),
        Role::Sent => Icon("mail-send", "paperplane"),
        Role::Archive => Icon("package-x-generic", "archivebox"),
        Role::Junk => Icon("mail-mark-junk", "xmark.bin"),
        Role::Trash => REMOVE,
    }
}

/// A button that opens a menu: a word, and an arrow.
fn chooser(hint: &str) -> P {
    let inner = row(6);
    let l = label("");
    unsafe {
        gtk_label_set_max_width_chars(l, 22);
        gtk_widget_set_hexpand(l, 0);
    }
    add(inner, &[l, icon("pan-down", 12)]);
    let b = gtk::button(inner, hint);
    class(b, "chooser");
    b
}

fn line(which: Which) -> Line {
    unsafe {
        let root = gtk_list_box_row_new();
        let (from, at, subject, preview) = (label(""), label(""), label(""), label(""));
        class(from, "from");
        class(at, "caption dim-label numeric");
        gtk_widget_set_hexpand(at, 0);
        class(subject, "subject");
        class(preview, "caption dim-label");
        let dot = row(0);
        class(dot, "dot");
        gtk_widget_set_valign(dot, CENTER);
        gtk_widget_set_valign(at, CENTER);
        let (star, clip) = (icon("starred", 12), icon("mail-attachment", 12));
        class(star, "star");
        class(clip, "dim-label");
        let (top, mid) = (row(8), row(6));
        add(top, &[dot, from, at]);
        add(mid, &[subject, clip, star]);
        let col = column(2);
        class(col, "message");
        add(col, &[top, mid, preview]);
        gtk_list_box_row_set_child(root, col);
        Line { which, root, from, at, subject, preview, dot, star, clip }
    }
}

unsafe extern "C" fn chosen(_: P, r: P, me: P) {
    let me = (*(me as *const Rc<Mail>)).clone();
    let at = gtk_list_box_row_get_index(r) as usize;
    later(move || with(move |b| {
        let w = me.lines.borrow().get(at).map(|l| l.which);
        if let Some(w) = w {
            me.open(b, w);
        }
    }));
}
unsafe extern "C" fn drop_me(me: P, _: P) {
    drop(Box::from_raw(me as *mut Rc<Mail>));
}

pub fn make(b: &Browser) -> Rc<dyn Page> {
    unsafe {
        let root = column(0);
        let folder = chooser("Which folder");
        let whose = chooser("Whose mail");
        let new_only = gtk::word_button("Unread", "chooser", |_| {});
        let search = gtk_search_entry_new();
        gtk_search_entry_set_placeholder_text(search, c"Search mail".as_ptr());
        gtk_widget_set_valign(search, CENTER);
        let check = icon_button(icon("view-refresh", 16), "Check for Mail");
        when_clicked(check, mail::check);
        let more_of = icon_button(icon("view-more", 16), "Accounts");
        let head = private::head(b, "Mail", &[gtk::spring(), water::buttons(2, 9.0, &[check, more_of])]);

        // ---- the list
        let filters = row(6);
        add(filters, &[folder, whose, gtk::spring(), new_only]);
        let list = gtk_list_box_new();
        class(list, "navigation-sidebar mail");
        gtk_list_box_set_activate_on_single_click(list, 1);
        let none = words("", "dim-label");
        gtk_widget_set_halign(none, CENTER);
        gtk_widget_set_margin_top(none, 40);
        let more = word_button("Older Messages", "flat more", |_| {});
        gtk_widget_set_halign(more, CENTER);
        let col = column(6);
        add(col, &[none, water::under_list(list, 10.0).root, more]);
        let scroll = gtk_scrolled_window_new();
        gtk_scrolled_window_set_policy(scroll, 2, 1);
        gtk_scrolled_window_set_child(scroll, col);
        gtk_widget_set_vexpand(scroll, 1);
        let state = words("", "caption state");
        let side = column(8);
        class(side, "side");
        gtk_widget_set_size_request(side, 290, -1);
        add(side, &[filters, search, state, scroll]);

        // ---- the message
        let back = icon_button(icon("go-previous", 16), "All Messages");
        let seen = icon_button(icon("mail-unread", 16), "");
        let star = icon_button(icon("starred", 16), "");
        class(star, "starry");
        let archive = icon_button(icon("folder-download", 16), "Archive");
        let trash = icon_button(icon("user-trash", 16), "Move to the Trash (Delete)");
        let tools = row(2);
        class(tools, "tools");
        add(tools, &[back, gtk::spring(), water::buttons(2, 9.0, &[seen, star, archive, trash])]);
        let subject = words("", "title-3");
        gtk_label_set_selectable(subject, 1);
        let face_ = gtk_label_new(c"".as_ptr());
        class(face_, "letter face");
        gtk_widget_set_valign(face_, CENTER);
        let (from, to, at) = (label(""), label(""), label(""));
        class(from, "heading");
        class(to, "caption dim-label");
        class(at, "caption dim-label");
        let names = column(2);
        add(names, &[from, to, at]);
        let who = row(12);
        add(who, &[face_, names]);
        let pictures = row(10);
        class(pictures, "offer");
        let says = words("This message has pictures on other servers. Loading them tells the sender you’ve opened it.", "");
        gtk_widget_set_hexpand(says, 1);
        let load = word_button("Load Pictures", "", |_| {});
        add(pictures, &[says, load]);
        let view = frame(false);
        let held = row(0);
        class(held, "letterpaper");
        gtk_widget_set_overflow(held, 1);
        add(held, &[view.ptr()]);
        let clips = gtk_flow_box_new();
        gtk_flow_box_set_selection_mode(clips, 0);
        gtk_flow_box_set_max_children_per_line(clips, 6);
        gtk_flow_box_set_column_spacing(clips, 6);
        gtk_flow_box_set_row_spacing(clips, 6);
        let letter = column(12);
        class(letter, "letterbox");
        add(letter, &[tools, subject, who, pictures, held, clips]);
        let empty = adw_status_page_new();
        adw_status_page_set_icon_name(empty, c"mail-unread-symbolic".as_ptr());
        adw_status_page_set_title(empty, c"Pick a Message".as_ptr());
        class(empty, "compact");
        gtk_widget_set_vexpand(empty, 1);
        gtk_widget_set_hexpand(empty, 1);
        show(letter, false);
        let desk = column(0);
        gtk_widget_set_hexpand(desk, 1);
        add(desk, &[letter, empty]);
        let both = row(0);
        add(both, &[side, desk]);

        // ---- another account
        let title = words("Add an Account", "title-2");
        let welcome = words("Gmail, iCloud, Proton Mail and any other service with IMAP, in one list. Mail goes straight from their servers to this computer.", "dim-label");
        let kinds = gtk_flow_box_new();
        class(kinds, "services");
        gtk_flow_box_set_selection_mode(kinds, 0);
        gtk_flow_box_set_max_children_per_line(kinds, 4);
        gtk_flow_box_set_homogeneous(kinds, 1);
        gtk_flow_box_set_column_spacing(kinds, 8);
        gtk_flow_box_set_row_spacing(kinds, 8);
        let services: Vec<P> = SERVICES.iter().map(|s| {
            let l = gtk_label_new(c"".as_ptr());
            class(l, "letter face");
            face(l, s.name);
            gtk_widget_set_halign(l, CENTER);
            let col = column(6);
            add(col, &[l, gtk_label_new(c(s.name).as_ptr())]);
            let w = gtk::button(col, "");
            class(w, "service");
            gtk_flow_box_append(kinds, w);
            w
        }).collect();
        let how = words("", "");
        gtk_widget_set_hexpand(how, 1);
        let link = word_button("Make One", "", |_| {});
        let tell = row(12);
        class(tell, "offer");
        add(tell, &[how, link]);
        let field = |hint: &str| {
            let e = gtk_entry_new();
            gtk_entry_set_placeholder_text(e, c(hint).as_ptr());
            gtk_widget_set_size_request(e, -1, 40);
            e
        };
        let (email, server) = (field("Email address"), field("IMAP server, such as imap.example.com"));
        let pass = gtk_password_entry_new();
        gtk_password_entry_set_show_peek_icon(pass, 1);
        g_object_set(pass, c"placeholder-text".as_ptr(), c"App password".as_ptr(), NONE);
        gtk_widget_set_size_request(pass, -1, 40);
        let wrong = words("", "");
        let add_ = word_button("Add Account", "suggested-action", |_| {});
        let cancel = word_button("Cancel", "", |_| {});
        let ends = row(8);
        add(ends, &[gtk::spring(), cancel, add_]);
        let fields = column(8);
        let kept = words("The password is kept in your keyring, not by Volant.", "caption dim-label");
        add(fields, &[email, pass, server, kept, wrong]);
        let col = column(16);
        class(col, "sheet");
        add(col, &[title, welcome, kinds, tell, fields, ends]);
        let form = gtk_scrolled_window_new();
        gtk_scrolled_window_set_policy(form, 2, 1);
        gtk_scrolled_window_set_child(form, gtk::clamp(col, 560));

        let body = gtk_stack_new();
        gtk_stack_set_hhomogeneous(body, 0);
        gtk_widget_set_vexpand(body, 1);
        gtk_stack_add_child(body, both);
        gtk_stack_add_child(body, form);
        add(root, &[head.root, body]);

        let me = Rc::new(Mail {
            root, head, body, both, side, folder, whose, new_only, search, state, list, more, none, lines: RefCell::default(), desk, empty, letter, back, subject, face: face_, from, to, at, seen, star, pictures, held, view, clips,
            form, welcome, services, fields, how, link, email, pass, server, wrong, add: add_, cancel, service: Cell::new(0),
            role: Cell::new(Role::Inbox), account: Cell::new(None), unread: Cell::new(false), open: Cell::new(None), loads: Cell::new(None), narrow: Cell::new(false),
        });
        g_signal_connect_data(list, c"row-activated".as_ptr(), chosen as *const (), Box::into_raw(Box::new(me.clone())) as P, drop_me as *const () as P, 0);

        let m = me.clone();
        when(folder, "clicked", move |b| {
            let now = m.role.get();
            let items = ROLES.map(|r| {
                let m = m.clone();
                Item::new(r.title(), picture_of(r), move |b| {
                    m.role.set(r);
                    m.open.set(None);
                    m.shut();
                    gtk::set_entry(m.search, "");
                    mail::look(b, r);
                    m.look(b);
                    m.fill(b);
                }).ticked(r == now)
            });
            menu::list(b, m.folder, vec![items.into()]);
        });
        let m = me.clone();
        when(whose, "clicked", move |b| {
            let all = std::iter::once((None, "All accounts".to_string())).chain(b.mail.accounts.iter().map(|a| (Some(a.id), a.email.clone())));
            let items = all.map(|(id, name)| {
                let to = m.clone();
                let unread = mail::unread(b, id);
                Item::new(name, if id.is_some() { ONE } else { ALL }, move |b| {
                    to.account.set(id);
                    to.look(b);
                    to.fill(b);
                }).note(if unread > 0 { unread.to_string() } else { String::new() }).ticked(m.account.get() == id)
            });
            menu::list(b, m.whose, vec![items.collect()]);
        });
        let m = me.clone();
        when_clicked(new_only, move |b| {
            m.unread.set(!m.unread.get());
            m.look(b);
            m.fill(b);
        });
        let m = me.clone();
        when(more_of, "clicked", move |b| {
            let to = m.clone();
            let mut all = vec![vec![Item::new("Add Account…", ADD, move |b| {
                to.show_form(b, true);
                to.pick(0);
            })]];
            all.push(b.mail.accounts.iter().map(|a| {
                let (id, email) = (a.id, a.email.clone());
                Item::new(format!("Remove {}…", a.email), REMOVE, move |b| {
                    gtk::confirm(b, &format!("Remove {email}?"), "Its mail stays on its servers. What Volant kept of it here is deleted, and so is its password.", "Remove", move |b| mail::remove(b, id));
                }).danger()
            }).collect());
            menu::list(b, more_of, all);
        });
        let m = me.clone();
        when(search, "search-changed", move |b| m.fill(b));
        let m = me.clone();
        when(search, "activate", move |b| mail::search(b, &gtk::entry_text(m.search)));
        when(search, "stop-search", move |_| gtk::set_entry(search, ""));
        let m = me.clone();
        when_clicked(more, move |b| {
            let typed = gtk::entry_text(m.search);
            if typed.trim().is_empty() { mail::more(b, m.role.get()) } else { mail::search(b, &typed) }
        });
        let m = me.clone();
        when_clicked(back, move |_| {
            m.open.set(None);
            m.arrange();
        });
        let m = me.clone();
        when_clicked(seen, move |b| {
            if let Some((w, on)) = m.open.get().and_then(|w| Some((w, mail::head(b, w)?.seen))) {
                mail::mark(b, w, "seen", !on);
            }
        });
        let m = me.clone();
        when_clicked(star, move |b| {
            if let Some((w, on)) = m.open.get().and_then(|w| Some((w, mail::head(b, w)?.flagged))) {
                mail::mark(b, w, "flagged", !on);
            }
        });
        let m = me.clone();
        when_clicked(archive, move |b| m.move_to(b, Role::Archive));
        let m = me.clone();
        when_clicked(trash, move |b| m.move_to(b, Role::Trash));
        let m = me.clone();
        when_clicked(load, move |b| {
            if let Some((w, letter)) = b.mail.open.clone().filter(|o| m.open.get() == Some(o.0)) {
                m.loads.set(Some(w));
                m.put(b, w, &letter);
            }
        });
        for (i, w) in me.services.iter().enumerate() {
            let m = me.clone();
            when(*w, "clicked", move |_| m.pick(i));
        }
        // The address says whose it is.
        let m = me.clone();
        when(email, "changed", move |_| {
            let s = mail::service_of(&gtk::entry_text(m.email));
            if let Some(i) = SERVICES.iter().position(|x| x.id == s.id && x.id != "other").filter(|i| *i != m.service.get()) {
                m.pick(i);
            }
        });
        let m = me.clone();
        when_clicked(link, move |b| {
            actions::open_tab(b, SERVICES[m.service.get()].at, true);
        });
        let m = me.clone();
        when_clicked(add_, move |b| m.sign_in(b));
        for e in [pass, server, email] {
            let m = me.clone();
            when(e, "activate", move |b| m.sign_in(b));
        }
        let m = me.clone();
        when_clicked(cancel, move |b| m.show_form(b, false));

        me.pick(0);
        me.arrange();
        me.look(b);
        me.fill(b);
        if let Some((w, m)) = b.mail.open.clone() {
            me.open.set(Some(w));
            me.role.set(w.1);
            me.fill(b);
            me.put(b, w, &m);
        }
        private::look_at(me.role.get());
        Rc::new(me)
    }
}
