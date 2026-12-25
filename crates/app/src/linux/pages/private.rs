//! What Mail, Notes and the Vault share: they're behind the private folder's
//! pass, if it has one, and are there only while it's open.

use super::{News, Page};
use crate::os::ffi::*;
use crate::os::water;
use crate::os::gtk::{self, add, class, column, icon, icon_button, label, row, set_text, show, tip, when, when_clicked, word_button, words, CENTER};
use crate::os::{later, with, Browser};
use crate::shared::pages::handle;
use crate::shared::{locker, mail};
use std::cell::{Cell, RefCell};
use std::ffi::{c_int, c_uint};
use std::rc::Rc;
use std::time::Instant;
use volant_core::imap::Role;

type Make = fn(&Browser) -> Rc<dyn Page>;

/// One of the three, or what's there instead while it's locked.
struct Private {
    root: P,
    lock: P,
    entry: P,
    open: P,
    note: P,
    make: Make,
    inner: RefCell<Option<Rc<dyn Page>>>,
    narrow: Cell<bool>,
    place: RefCell<String>,
}

impl Page for Rc<Private> {
    fn root(&self) -> P {
        self.root
    }
    fn focus(&self) {
        match self.inner.borrow().as_ref() {
            Some(p) => p.focus(),
            None => unsafe {
                gtk_widget_grab_focus(self.entry);
            },
        }
    }
    fn hear(&self, b: &Browser, news: &News) {
        if let News::Locker(note) = news {
            self.look(b);
            set_text(self.note, if b.locker.busy { "Opening…" } else { note });
            unsafe {
                gtk_widget_set_sensitive(self.open, !b.locker.busy as c_int);
                gtk_widget_set_sensitive(self.entry, !b.locker.busy as c_int);
                if b.locker.is_locked() && !b.locker.busy && !note.is_empty() {
                    // It wasn't that one: try again.
                    gtk::set_entry(self.entry, "");
                    gtk_widget_grab_focus(self.entry);
                }
            }
        }
        if let Some(p) = self.inner.borrow().as_ref() {
            p.hear(b, news);
        }
    }
    fn narrow(&self, on: bool) {
        self.narrow.set(on);
        if let Some(p) = self.inner.borrow().as_ref() {
            p.narrow(on);
        }
    }
    fn unsaved(&self) -> bool {
        false
    }
    fn search(&self) -> bool {
        self.inner.borrow().as_ref().is_some_and(|p| p.search())
    }
    fn go(&self, place: &str) {
        // (For when it's unlocked, if it isn't yet.)
        match self.inner.borrow().as_ref() {
            Some(p) => p.go(place),
            None => {
                self.place.replace(place.into());
            }
        }
    }
    fn key(&self, b: &mut Browser, mods: c_uint, key: c_uint) -> bool {
        let inner = self.inner.borrow().clone();
        inner.is_some_and(|p| p.key(b, mods, key))
    }
}

impl Private {
    /// Has there what should be there.
    fn look(&self, b: &Browser) {
        let is_open = b.locker.store.is_some();
        let had = self.inner.borrow().is_some();
        if is_open && !had {
            let p = (self.make)(b);
            p.narrow(self.narrow.get());
            unsafe {
                gtk_stack_add_child(self.root, p.root());
                gtk_stack_set_visible_child(self.root, p.root());
            }
            p.go(&self.place.take());
            self.inner.replace(Some(p.clone()));
            gtk::set_entry(self.entry, "");
            later(move || p.focus());
        } else if !is_open && had {
            let gone = self.inner.take();
            unsafe { gtk_stack_set_visible_child(self.root, self.lock) };
            let root = self.root;
            // (Not while something in it is being clicked.)
            later(move || {
                if let Some(p) = gone {
                    unsafe { gtk_stack_remove(root, p.root()) };
                }
            });
        }
    }
}

thread_local!(static LAST: Cell<Option<Instant>> = const { Cell::new(None) });

/// Someone's here: the folder isn't to lock for now. (Once every so often will do.)
fn here() {
    let now = Instant::now();
    if LAST.with(|l| l.get().is_none_or(|t| now.duration_since(t).as_secs() >= 20)) {
        LAST.with(|l| l.set(Some(now)));
        later(|| with(locker::touch));
    }
}
unsafe extern "C" fn moved(_: P, _: f64, _: f64, _: P) {
    here();
}
unsafe extern "C" fn typed(_: P, _: c_uint, _: c_uint, _: c_uint, _: P) -> c_int {
    here();
    0
}

pub fn make(b: &mut Browser, make: Make) -> Rc<dyn Page> {
    locker::enter(b);
    unsafe {
        let root = gtk_stack_new();
        class(root, "page private");
        gtk_stack_set_hhomogeneous(root, 0);
        gtk_stack_set_vhomogeneous(root, 0);

        let lock = column(14);
        class(lock, "lock");
        gtk_widget_set_halign(lock, CENTER);
        gtk_widget_set_valign(lock, CENTER);
        let plate = row(0);
        class(plate, "emblem");
        gtk_widget_set_halign(plate, CENTER);
        add(plate, &[icon("system-lock-screen", 32)]);
        let title = words("Your Private Folder Is Locked", "title-2");
        gtk_label_set_justify(title, 2);
        gtk_label_set_xalign(title, 0.5);
        let entry = gtk_password_entry_new();
        gtk_password_entry_set_show_peek_icon(entry, 1);
        g_object_set(entry, c"placeholder-text".as_ptr(), c"Pass".as_ptr(), NONE);
        gtk_widget_set_size_request(entry, 260, 40);
        let open = word_button("Unlock", "suggested-action", move |b| {
            let pass = gtk::entry_text(entry);
            if !pass.is_empty() {
                handle(b, None, "lockerUnlock", &pass);
            }
        });
        gtk_widget_set_size_request(open, -1, 38);
        when(entry, "activate", move |b| {
            let pass = gtk::entry_text(entry);
            if !pass.is_empty() {
                handle(b, None, "lockerUnlock", &pass);
            }
        });
        let note = words("", "dim-label");
        gtk_label_set_xalign(note, 0.5);
        gtk_label_set_justify(note, 2);
        add(lock, &[plate, title, entry, open, note]);
        gtk_stack_add_child(root, lock);

        let motion = gtk_event_controller_motion_new();
        gtk_event_controller_set_propagation_phase(motion, 1);
        on(motion, "motion", moved as *const (), 0);
        gtk_widget_add_controller(root, motion);
        let keys = gtk_event_controller_key_new();
        gtk_event_controller_set_propagation_phase(keys, 1);
        on(keys, "key-pressed", typed as *const (), 0);
        gtk_widget_add_controller(root, keys);

        let me = Rc::new(Private { root, lock, entry, open, note, make, inner: RefCell::default(), narrow: Cell::new(false), place: RefCell::default() });
        me.look(b);
        Rc::new(me)
    }
}

// ---------------------------------------------------------------- the top of each

/// The line across the top of a private page: its name, what it brings, and the lock.
pub struct Head {
    pub root: P,
    lock: P,
    set: P,
    offer: P,
}

pub fn head(b: &Browser, title: &str, more: &[P]) -> Head {
    unsafe {
        let line = row(8);
        class(line, "head");
        let name = gtk_label_new(c(title).as_ptr());
        class(name, "title-2");
        add(line, &[name]);
        add(line, more);
        let lock = icon_button(icon("system-lock-screen", 16), "Lock Now");
        when_clicked(lock, locker::lock);
        let set = icon_button(icon("changes-allow", 16), "Set a Pass…");
        when_clicked(set, |b| ask_pass(b, Ask::Set));
        add(line, &[water::buttons(2, 9.0, &[lock, set])]);
        // Suggested once, and never again.
        let offer = row(10);
        class(offer, "offer");
        let close = icon_button(icon("window-close", 16), "Not Now");
        when_clicked(close, |b| {
            handle(b, None, "set", "pass_offered=1");
            handle(b, None, "lockerSaid", "");
        });
        let says = words("Mail, Notes and the Vault share one private folder. Give it a pass, and everything in it is encrypted.", "");
        gtk_widget_set_hexpand(says, 1);
        add(offer, &[icon("system-lock-screen", 16), says, word_button("Set a Pass…", "suggested-action", |b| ask_pass(b, Ask::Set)), close]);
        let root = column(0);
        add(root, &[line, offer]);
        let h = Head { root, lock, set, offer };
        h.look(b);
        h
    }
}

impl Head {
    pub fn look(&self, b: &Browser) {
        let has = b.locker.has_pass();
        show(self.lock, has);
        show(self.set, !has);
        show(self.offer, !has && !b.settings.pass_offered);
        tip(self.lock, if b.locker.converting { "One moment: everything is being encrypted" } else { "Lock Now" });
        unsafe { gtk_widget_set_sensitive(self.lock, !b.locker.converting as c_int) };
    }
}

// ---------------------------------------------------------------- setting a pass

#[derive(Clone, Copy, PartialEq)]
pub enum Ask {
    Set,
    Change,
    Clear,
}

/// Asks for a new pass, or the old one, or both.
pub fn ask_pass(b: &Browser, what: Ask) {
    unsafe extern "C" fn answered(_: P, answer: Str, f: P) {
        if text(answer) == "yes" {
            let f = &*(f as *const Box<dyn Fn()>);
            f();
        }
    }
    unsafe extern "C" fn gone(f: P, _: P) {
        drop(Box::from_raw(f as *mut Box<dyn Fn()>));
    }
    let (title, says, word) = match what {
        Ask::Set => ("Set a Pass", "Everything in Mail, Notes and the Vault is encrypted with it. If you forget it, nobody can open them again, Volant included.", "Set Pass"),
        Ask::Change => ("Change the Pass", "If you forget the new one, nobody can open your private folder again, Volant included.", "Change"),
        Ask::Clear => ("Remove the Pass", "Everything in the private folder is decrypted, and anyone who uses this computer as you can open it.", "Remove"),
    };
    unsafe {
        let d = adw_alert_dialog_new(c(title).as_ptr(), c(says).as_ptr());
        let field = |hint: &str| {
            let e = gtk_password_entry_new();
            gtk_password_entry_set_show_peek_icon(e, 1);
            g_object_set(e, c"placeholder-text".as_ptr(), c(hint).as_ptr(), NONE);
            gtk_widget_set_size_request(e, -1, 40);
            g_object_set(e, c"activates-default".as_ptr(), 1 as c_int, NONE);
            e
        };
        let (old, new, again, note) = (field("The pass you have now"), field("New pass"), field("New pass, once more"), label(""));
        class(note, "caption dim-label");
        show(old, what != Ask::Set);
        show(new, what != Ask::Clear);
        show(again, what != Ask::Clear);
        let all = column(8);
        add(all, &[old, new, again, note]);
        adw_alert_dialog_set_extra_child(d, all);
        adw_alert_dialog_add_response(d, c"no".as_ptr(), c"Cancel".as_ptr());
        adw_alert_dialog_add_response(d, c"yes".as_ptr(), c(word).as_ptr());
        adw_alert_dialog_set_response_appearance(d, c"yes".as_ptr(), if what == Ask::Clear { 2 } else { 1 });
        adw_alert_dialog_set_default_response(d, c"yes".as_ptr());
        adw_alert_dialog_set_close_response(d, c"no".as_ptr());
        let look = move || {
            let (o, n, a) = (gtk::entry_text(old), gtk::entry_text(new), gtk::entry_text(again));
            let (fine, says) = match what {
                Ask::Clear => (!o.is_empty(), ""),
                _ if n.is_empty() => (false, "At least 6 characters. A few words are easier to remember, and harder to guess."),
                _ if n.chars().count() < locker::SHORTEST => (false, "At least 6 characters"),
                _ if !a.is_empty() && !n.starts_with(&a) => (false, "These two aren’t the same"),
                _ => (n == a && (what == Ask::Set || !o.is_empty()), ["Easy to guess", "Easy to guess", "Fair", "Good", "Strong"][volant_core::seal::strength(&n).min(4) as usize]),
            };
            set_text(note, says);
            show(note, !says.is_empty());
            adw_alert_dialog_set_response_enabled(d, c"yes".as_ptr(), fine as c_int);
        };
        for e in [old, new, again] {
            when(e, "changed", move |_| look());
        }
        look();
        let done: Box<dyn Fn()> = Box::new(move || {
            let (o, n) = (gtk::entry_text(old), gtk::entry_text(new));
            later(move || {
                with(move |b| match what {
                    Ask::Clear => handle(b, None, "lockerClear", &o),
                    _ => handle(b, None, "lockerSet", &format!("{o}\n{n}")),
                })
            });
        });
        g_signal_connect_data(d, c"response".as_ptr(), answered as *const (), Box::into_raw(Box::new(done)) as P, gone as *const () as P, 0);
        let window = b.window;
        later(move || {
            adw_dialog_present(d, window);
            gtk_widget_grab_focus(if what == Ask::Set { new } else { old });
        });
    }
}

// ---------------------------------------------------------------- views of WebKit's

const PLAYER: &std::ffi::CStr = c"player";

/// Whether this is a view made to show what's in the vault.
pub fn is_player(view: P) -> bool {
    !view.is_null() && unsafe { !g_object_get_data(view, PLAYER.as_ptr()).is_null() }
}

/// A view for a message, or for something in the vault. It has nothing to do
/// with the tabs: no cookies, no history, nothing kept.
pub fn frame(scripts: bool) -> Obj {
    unsafe extern "C" fn decide(_: P, d: P, kind: c_int, _: P) -> c_int {
        if kind > 1 {
            return 0;
        }
        let action = webkit_navigation_policy_decision_get_navigation_action(d);
        let url = text(webkit_uri_request_get_uri(webkit_navigation_action_get_request(action)));
        let link = webkit_navigation_action_get_navigation_type(action) == 0 || kind == 1;
        if !link && (url.starts_with("about:") || url.starts_with("volant://vault/")) {
            return 0;
        }
        webkit_policy_decision_ignore(d);
        // Where a link goes is for a tab to show.
        if link && (url.starts_with("https://") || url.starts_with("http://")) {
            later(move || with(move |b| {
                crate::os::actions::open_tab(b, &url, true);
            }));
        }
        1
    }
    unsafe {
        let session = Obj::own(webkit_network_session_new_ephemeral());
        let settings = Obj::own(webkit_settings_new());
        g_object_set(settings.ptr(), c"enable-javascript".as_ptr(), scripts as c_int, c"enable-page-cache".as_ptr(), 0 as c_int, c"enable-html5-local-storage".as_ptr(), 0 as c_int, NONE);
        // (What's played was asked for.)
        let policies = Obj::own(webkit_website_policies_new_with_policies(c"autoplay".as_ptr(), 0 as c_int, NONE));
        let view = g_object_new(webkit_web_view_get_type(), c"website-policies".as_ptr(), policies.ptr(), c"network-session".as_ptr(), session.ptr(), c"settings".as_ptr(), settings.ptr(), NONE);
        gtk_widget_set_vexpand(view, 1);
        gtk_widget_set_hexpand(view, 1);
        // (The files in the vault are for these, and nothing else.)
        if scripts {
            g_object_set_data_full(view, PLAYER.as_ptr(), view, None);
        }
        on(view, "decide-policy", decide as *const (), 0);
        Obj::keep(view)
    }
}

pub fn is_dark() -> bool {
    unsafe { adw_style_manager_get_dark(adw_style_manager_get_default()) != 0 }
}

/// Starts looking at a folder of mail, once whatever's going on is done.
pub fn look_at(role: Role) {
    later(move || with(move |b| mail::look(b, role)));
}
