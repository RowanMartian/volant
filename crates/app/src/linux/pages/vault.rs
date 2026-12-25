//! The Vault: photos in rows by month, files in a list with what's in them
//! beside it, and either one filling the page.

use super::lists::Clock;
use super::private::{self, frame, Head};
use super::{count, News, Page};
use crate::os::ffi::*;
use crate::os::gtk::{self, add, class, column, icon, icon_button, label, row, set_class, set_icon, set_text, show, tip, when, when_changed, when_clicked, word_button, CENTER, END, START};
use crate::os::water::{self, Ink};
use crate::os::{after, images, later, menu, on_main, system, with, Browser};
use crate::shared::locker::Store;
use crate::shared::menus::{self, Icon};
use crate::shared::stash;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::ffi::{c_double, c_int, c_uint};
use std::rc::{Rc, Weak};
use std::sync::{Arc, Condvar, Mutex};
use volant_core::shelf::{day, rows, size, By, Item, Kind, MONTHS};

const GAP: c_int = 6;
/// Small pictures kept at hand, and big ones.
const SMALL_KEPT: usize = 500;
const FULL_KEPT: usize = 5;
/// The longest a photo's side is when it fills the page.
const FULL: u32 = 4096;
/// More of a text than this isn't shown.
const TEXT: usize = 256 << 10;

const SORTS: [(&str, Icon, By); 3] = [
    ("Newest First", Icon("document-open-recent", "clock"), By::Newest),
    ("By Name", Icon("view-sort-ascending", "textformat"), By::Name),
    ("Biggest First", Icon("drive-harddisk", "internaldrive"), By::Size),
];

// ---------------------------------------------------------------- pictures, read elsewhere

#[derive(Default)]
struct Wanted {
    /// The last one asked for is first: it's the one being looked at.
    ids: Vec<(u64, bool)>,
    over: bool,
}

/// Threads that read pictures for as long as the page is there.
struct Loader(Arc<(Mutex<Wanted>, Condvar)>);

impl Loader {
    fn new(store: Arc<Store>) -> Self {
        let shared: Arc<(Mutex<Wanted>, Condvar)> = Arc::default();
        for _ in 0..3 {
            let (shared, store) = (shared.clone(), store.clone());
            std::thread::spawn(move || loop {
                let next = {
                    let mut w = shared.0.lock().unwrap();
                    while w.ids.is_empty() && !w.over {
                        w = shared.1.wait(w).unwrap();
                    }
                    if w.over {
                        return;
                    }
                    w.ids.pop()
                };
                let Some((id, full)) = next else { continue };
                let data = if full { stash::bytes_of(&store, id) } else { stash::thumb_of(&store, id) };
                let got = data.and_then(|d| images::texture(&d, if full { FULL } else { 640 }));
                on_main(move || got_picture(id, full, got));
            });
        }
        Self(shared)
    }

    fn want(&self, id: u64, full: bool) {
        let mut w = self.0 .0.lock().unwrap();
        w.ids.retain(|x| *x != (id, full));
        w.ids.push((id, full));
        // (Nobody waits for what was scrolled past long ago.)
        if w.ids.len() > 200 {
            w.ids.remove(0);
        }
        self.0 .1.notify_one();
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.0 .0.lock().unwrap().over = true;
        self.0 .1.notify_all();
    }
}

thread_local!(static OPEN: RefCell<Vec<Weak<Vault>>> = const { RefCell::new(Vec::new()) });

fn got_picture(id: u64, full: bool, got: Option<images::Texture>) {
    let all: Vec<Rc<Vault>> = OPEN.with(|o| {
        o.borrow_mut().retain(|w| w.strong_count() > 0);
        o.borrow().iter().filter_map(Weak::upgrade).collect()
    });
    for v in all {
        v.arrived(id, full, got.as_ref().map(|t| t.0.clone()));
    }
}

/// The pictures that were used last.
#[derive(Default)]
struct Kept {
    all: HashMap<u64, Obj>,
    order: VecDeque<u64>,
}

impl Kept {
    fn put(&mut self, id: u64, t: Obj, most: usize) {
        if self.all.insert(id, t).is_none() {
            self.order.push_back(id);
        }
        while self.order.len() > most {
            if let Some(old) = self.order.pop_front() {
                self.all.remove(&old);
            }
        }
    }
}

// ---------------------------------------------------------------- the page

enum Line {
    Head(String),
    /// Photos, and how wide each is; and how high they all are.
    Row(Vec<(u64, c_int)>, c_int),
}

/// What's shown of a file, beside the list or filling the page.
struct Look {
    root: P,
    scroll: P,
    picture: P,
    player: Obj,
    text: P,
    text_scroll: P,
    other: P,
    other_icon: P,
    /// Which one is in it.
    id: Cell<u64>,
    zoom: Cell<f64>,
}

struct Vault {
    root: P,
    head: Head,
    tabs: [P; 2],
    search: P,
    starred: P,
    smaller: P,
    larger: P,
    sort: P,
    select: P,
    bar: P,
    bar_text: P,
    bar_star: P,
    bar_out: P,
    bar_remove: P,
    originals: P,
    /// Photos, files, or that there are none.
    body: P,
    photos: P,
    model: P,
    files: P,
    file_side: P,
    file_desk: P,
    file_back: P,
    file_model: P,
    choice: P,
    empty: P,
    first: P,
    look: Look,
    name: P,
    about: P,
    // ---- filling the page
    viewer: P,
    big: Look,
    title: P,
    under: P,
    big_star: P,
    play: P,
    strip: P,

    loader: RefCell<Option<Loader>>,
    small: RefCell<Kept>,
    full: RefCell<Kept>,
    lines: RefCell<Vec<Line>>,
    listed: RefCell<Vec<Item>>,
    /// The pictures on the screen, by the row they're in.
    shots: RefCell<HashMap<usize, Vec<(u64, P, P)>>>,
    /// The same, of the strip and the list of files.
    others: RefCell<Vec<(usize, u64, P)>>,
    chosen: RefCell<BTreeSet<u64>>,
    choosing: Cell<bool>,
    of_photos: Cell<bool>,
    only_starred: Cell<bool>,
    by: Cell<By>,
    high: Cell<f64>,
    wide: Cell<c_int>,
    playing: Cell<u32>,
    narrow: Cell<bool>,
    file_open: Cell<bool>,
    filling: Cell<bool>,
}

impl Page for Rc<Vault> {
    fn root(&self) -> P {
        self.root
    }
    fn focus(&self) {
        unsafe { gtk_widget_grab_focus(if self.of_photos.get() { self.photos } else { self.files }) };
    }
    fn hear(&self, b: &Browser, news: &News) {
        match news {
            News::Shelf => self.fill(b),
            News::Added(n) => {
                set_text(self.bar_text, &format!("{} added", count(*n, "file")));
                self.look_bar(b);
            }
            News::Locker(_) => {
                self.head.look(b);
                self.loader.replace(b.locker.store.clone().map(Loader::new));
            }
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
        if place == "files" {
            let me = self.clone();
            later(move || with(move |b| me.turn(b, false)));
        } else if place == "first" {
            let (me, first) = (self.clone(), self.listed.borrow().first().map(|i| i.id));
            later(move || with(move |b| first.into_iter().for_each(|id| me.view(b, id))));
        }
    }
    fn key(&self, b: &mut Browser, mods: c_uint, key: c_uint) -> bool {
        const LEFT: c_uint = 0xff51;
        const UP: c_uint = 0xff52;
        const RIGHT: c_uint = 0xff53;
        const DOWN: c_uint = 0xff54;
        let ch = char::from_u32(key).unwrap_or(' ').to_ascii_lowercase();
        let typing = unsafe {
            let f = gtk_window_get_focus(b.window);
            !f.is_null() && (f == self.search || gtk_widget_is_ancestor(f, self.search) != 0)
        };
        if self.is_viewing() {
            match (mods, key, ch) {
                (0, LEFT | UP, _) => self.step(b, -1),
                (0, RIGHT | DOWN, _) => self.step(b, 1),
                (0, 0xff1b, _) => self.close(),
                (0, 0xffff, _) => self.ask_remove(b, vec![self.big.id.get()]),
                (0 | 1 | 4 | 5, _, '+' | '=') => self.big.zoom_to(self.big.zoom.get() * 1.4),
                (0 | 4, _, '-') => self.big.zoom_to(self.big.zoom.get() / 1.4),
                (0 | 4, _, '0') => self.big.zoom_to(1.0),
                (0, _, 's') => self.star_big(b),
                (0, _, ' ') if !matches!(b.stash.shelf.get(self.big.id.get()).map(Item::kind), Some(Kind::Video | Kind::Audio)) => self.start(b, self.playing.get() == 0),
                _ => return false,
            }
            return true;
        }
        match key {
            0xff1b if self.choosing.get() => self.choose(b, false),
            0xffff if !typing && !self.of_photos.get() && self.look.id.get() != 0 => self.ask_remove(b, vec![self.look.id.get()]),
            0x20 if !typing && !self.of_photos.get() && mods == 0 && self.look.id.get() != 0 => self.view(b, self.look.id.get()),
            _ => return false,
        }
        true
    }
}

impl Look {
    fn new(player: Obj) -> Self {
        unsafe {
            let root = gtk_overlay_new();
            gtk_widget_set_vexpand(root, 1);
            gtk_widget_set_hexpand(root, 1);
            let picture = gtk_picture_new();
            gtk_picture_set_can_shrink(picture, 1);
            gtk_picture_set_content_fit(picture, 1);
            let scroll = gtk_scrolled_window_new();
            gtk_scrolled_window_set_policy(scroll, 1, 1);
            gtk_scrolled_window_set_child(scroll, picture);
            gtk_overlay_set_child(root, scroll);
            gtk_widget_set_size_request(player.ptr(), 120, 60);
            gtk_overlay_add_overlay(root, player.ptr());
            let text = gtk_text_view_new();
            gtk_text_view_set_monospace(text, 1);
            gtk_text_view_set_wrap_mode(text, 3);
            g_object_set(text, c"editable".as_ptr(), 0 as c_int, c"cursor-visible".as_ptr(), 0 as c_int, NONE);
            for f in [gtk_text_view_set_left_margin, gtk_text_view_set_right_margin, gtk_text_view_set_top_margin, gtk_text_view_set_bottom_margin] {
                f(text, 16);
            }
            let text_scroll = gtk_scrolled_window_new();
            class(text_scroll, "reading");
            gtk_scrolled_window_set_child(text_scroll, text);
            gtk_overlay_add_overlay(root, text_scroll);
            let other = row(0);
            class(other, "emblem");
            gtk_widget_set_halign(other, CENTER);
            gtk_widget_set_valign(other, CENTER);
            let other_icon = icon("text-x-generic", 48);
            add(other, &[other_icon]);
            gtk_overlay_add_overlay(root, other);
            let l = Self { root, scroll, picture, player, text, text_scroll, other, other_icon, id: Cell::new(0), zoom: Cell::new(1.0) };
            l.only(NULL);
            l
        }
    }

    fn only(&self, w: P) {
        for x in [self.scroll, self.player.ptr(), self.text_scroll, self.other] {
            show(x, x == w);
        }
    }

    fn clear(&self) {
        if self.id.replace(0) != 0 {
            self.only(NULL);
            unsafe {
                gtk_picture_set_paintable(self.picture, NULL);
                gtk_text_buffer_set_text(gtk_text_view_get_buffer(self.text), c"".as_ptr(), 0);
                webkit_web_view_load_uri(self.player.ptr(), c"about:blank".as_ptr());
            }
        }
    }

    fn zoom_to(&self, z: f64) {
        let z = if z < 1.05 { 1.0 } else { z.min(12.0) };
        let was = self.zoom.replace(z);
        unsafe {
            let t = gtk_picture_get_paintable(self.picture);
            if t.is_null() || was == z {
                return;
            }
            if z == 1.0 {
                return gtk_widget_set_size_request(self.picture, -1, -1);
            }
            let (w, h) = (gtk_widget_get_width(self.scroll) as f64, gtk_widget_get_height(self.scroll) as f64);
            let (pw, ph) = (gdk_paintable_get_intrinsic_width(t).max(1) as f64, gdk_paintable_get_intrinsic_height(t).max(1) as f64);
            let k = (w / pw).min(h / ph) * z;
            // What's in the middle stays there.
            let mids = [gtk_scrolled_window_get_hadjustment(self.scroll), gtk_scrolled_window_get_vadjustment(self.scroll)].map(|a| (a, (gtk_adjustment_get_value(a) + gtk_adjustment_get_page_size(a) / 2.0) / gtk_adjustment_get_upper(a).max(1.0)));
            gtk_widget_set_size_request(self.picture, (pw * k) as c_int, (ph * k) as c_int);
            let me = Obj::keep(self.scroll);
            after(0.02, move || {
                let _here = &me;
                for (a, m) in mids {
                    gtk_adjustment_set_value(a, m * gtk_adjustment_get_upper(a) - gtk_adjustment_get_page_size(a) / 2.0);
                }
            });
        }
    }
}

fn month(t: u64) -> String {
    let (y, m, _) = day(t);
    format!("{} {y}", MONTHS[(m as usize - 1).min(11)])
}

fn icon_of(k: Kind) -> &'static str {
    match k {
        Kind::Photo => "image-x-generic",
        Kind::Video => "video-x-generic",
        Kind::Audio => "audio-x-generic",
        Kind::Pdf | Kind::Text => "x-office-document",
        Kind::Other => "text-x-generic",
    }
}

impl Vault {
    fn arrange(&self) {
        let (narrow, open) = (self.narrow.get(), self.file_open.get());
        show(self.file_side, !narrow || !open);
        show(self.file_desk, !narrow || open);
        show(self.file_back, narrow);
        set_class(self.file_side, "alone", narrow);
        unsafe { gtk_widget_set_hexpand(self.file_side, narrow as c_int) };
    }

    fn turn(self: &Rc<Self>, b: &mut Browser, photos: bool) {
        self.of_photos.set(photos);
        self.choose(b, false);
        self.fill(b);
    }

    fn fill(self: &Rc<Self>, b: &Browser) {
        let photos = self.of_photos.get();
        for (w, on) in self.tabs.iter().zip([photos, !photos]) {
            set_class(*w, "on", on);
        }
        set_class(self.starred, "on", self.only_starred.get());
        for (w, on) in [(self.smaller, photos), (self.larger, photos), (self.sort, !photos)] {
            show(w, on);
        }
        let typed = gtk::entry_text(self.search);
        let shelf = &b.stash.shelf;
        let all: Vec<Item> = shelf.list(photos, self.only_starred.get(), &typed, self.by.get()).into_iter().cloned().collect();
        self.chosen.borrow_mut().retain(|id| shelf.get(*id).is_some());
        let changed = *self.listed.borrow() != all;
        *self.listed.borrow_mut() = all;
        let none = self.listed.borrow().is_empty();
        unsafe {
            if photos {
                self.lay_out(changed);
            } else if changed {
                self.list_files();
            }
            let (title, hint) = if !b.stash.loaded {
                ("", "")
            } else if shelf.items.is_empty() {
                ("Nothing Here Yet", "Drop photos and files here, or add them. They’re copied into your private folder.")
            } else if none {
                ("Nothing Found", if photos && typed.is_empty() && !self.only_starred.get() { "There are no photos or videos yet. The rest is under Files." } else { "" })
            } else {
                ("", "")
            };
            if none {
                adw_status_page_set_title(self.empty, c(title).as_ptr());
                adw_status_page_set_description(self.empty, c(hint).as_ptr());
                adw_status_page_set_icon_name(self.empty, if title.is_empty() { NONE } else { c"emblem-photos-symbolic".as_ptr() });
                show(self.first, shelf.items.is_empty() && b.stash.loaded);
            }
            let nth = if none { self.empty } else if photos { gtk_widget_get_parent(self.photos) } else { gtk_widget_get_parent(self.file_side) };
            gtk_stack_set_visible_child(self.body, nth);
        }
        if let Some(i) = shelf.get(self.look.id.get()) {
            self.say_file(i);
        } else if self.look.id.get() != 0 {
            self.look.clear();
        }
        if self.is_viewing() {
            match shelf.get(self.big.id.get()) {
                Some(i) => self.say_big(i),
                None => self.close(),
            }
        }
        self.look_bar(b);
    }

    /// Sorts the photos into rows that are as wide as the page.
    fn lay_out(&self, changed: bool) {
        let wide = self.wide.get() - 48;
        if wide < 100 {
            return;
        }
        let listed = self.listed.borrow();
        let mut lines = Vec::new();
        let mut from = 0;
        while from < listed.len() {
            let name = month(listed[from].taken);
            let n = listed[from..].iter().take_while(|i| month(i.taken) == name).count();
            lines.push(Line::Head(name));
            let some = &listed[from..from + n];
            let shapes: Vec<f64> = some.iter().map(|i| i.aspect()).collect();
            let mut at = 0;
            for (n, high) in rows(&shapes, wide as f64, self.high.get(), GAP as f64) {
                lines.push(Line::Row((at..at + n).map(|i| (some[i].id, (shapes[i] * high) as c_int)).collect(), high as c_int));
                at += n;
            }
            from += n;
        }
        let n = lines.len();
        *self.lines.borrow_mut() = lines;
        unsafe {
            let a = gtk_scrolled_window_get_vadjustment(gtk_widget_get_parent(self.photos));
            let at = gtk_adjustment_get_value(a);
            splice(self.model, n);
            if changed || at > 0.0 {
                later(move || gtk_adjustment_set_value(a, at));
            }
        }
    }

    unsafe fn list_files(self: &Rc<Self>) {
        self.filling.set(true);
        let keep = self.look.id.get();
        splice(self.file_model, self.listed.borrow().len());
        let at = self.listed.borrow().iter().position(|i| i.id == keep);
        gtk_single_selection_set_selected(self.choice, at.map_or(c_uint::MAX, |i| i as c_uint));
        self.filling.set(false);
        if at.is_none() && !self.narrow.get() && !self.listed.borrow().is_empty() {
            // The first one, so there's something to see.
            let me = self.clone();
            later(move || with(move |b| {
                if me.look.id.get() == 0 && !me.of_photos.get() {
                    gtk_single_selection_set_selected(me.choice, 0);
                    me.picked(b);
                }
            }));
        }
        if at.is_none() {
            self.look.clear();
            set_text(self.name, "");
            set_text(self.about, "");
        }
    }

    /// Asks for a small picture, or gives it if it's at hand.
    fn small_of(&self, id: u64) -> Option<P> {
        if let Some(t) = self.small.borrow().all.get(&id) {
            return Some(t.ptr());
        }
        if let Some(l) = self.loader.borrow().as_ref() {
            l.want(id, false);
        }
        None
    }

    fn arrived(&self, id: u64, full: bool, got: Option<Obj>) {
        let Some(t) = got else {
            // It can't be shown: the small one will have to do, or a sign.
            for l in [&self.look, &self.big] {
                if full && l.id.get() == id && !self.small.borrow().all.contains_key(&id) {
                    set_icon(l.other_icon, "image-x-generic");
                    l.only(l.other);
                }
            }
            return;
        };
        unsafe {
            if full {
                for l in [&self.look, &self.big] {
                    if l.id.get() == id {
                        gtk_picture_set_paintable(l.picture, t.ptr());
                    }
                }
                return self.full.borrow_mut().put(id, t, FULL_KEPT);
            }
            for (_, p, _) in self.shots.borrow().values().flatten().filter(|s| s.0 == id) {
                gtk_picture_set_paintable(*p, t.ptr());
                set_class(*p, "in", true);
            }
            for (_, _, p) in self.others.borrow().iter().filter(|s| s.1 == id) {
                gtk_picture_set_paintable(*p, t.ptr());
            }
            for l in [&self.look, &self.big] {
                if l.id.get() == id && gtk_picture_get_paintable(l.picture).is_null() {
                    gtk_picture_set_paintable(l.picture, t.ptr());
                }
            }
        }
        self.small.borrow_mut().put(id, t, SMALL_KEPT);
    }

    /// Shows what's in a file.
    fn show_in(self: &Rc<Self>, b: &Browser, l: &Look, i: &Item) {
        if l.id.replace(i.id) == i.id {
            return;
        }
        l.zoom.set(1.0);
        unsafe {
            gtk_widget_set_size_request(l.picture, -1, -1);
            webkit_web_view_load_uri(l.player.ptr(), c"about:blank".as_ptr());
            match i.kind() {
                Kind::Photo => {
                    l.only(l.scroll);
                    let full = self.full.borrow().all.get(&i.id).map(|t| t.ptr());
                    let small = if full.is_none() && i.thumb { self.small_of(i.id) } else { None };
                    gtk_picture_set_paintable(l.picture, full.or(small).unwrap_or(NULL));
                    if full.is_none() {
                        if let Some(loader) = self.loader.borrow().as_ref() {
                            loader.want(i.id, true);
                        }
                    }
                }
                Kind::Video | Kind::Audio | Kind::Pdf => {
                    l.only(l.player.ptr());
                    let clear = Color::default();
                    webkit_web_view_set_background_color(l.player.ptr(), &clear);
                    let starts = i.kind() == Kind::Video && std::ptr::eq(l, &self.big);
                    let how = if i.kind() == Kind::Pdf { "file" } else if starts { "start" } else { "play" };
                    webkit_web_view_load_uri(l.player.ptr(), c(&format!("volant://vault/{how}/{}", i.id)).as_ptr());
                }
                Kind::Text => {
                    l.only(l.text_scroll);
                    let (id, me, big) = (i.id, Rc::downgrade(self), std::ptr::eq(l, &self.big));
                    READING.with(|r| r.replace(Some((me, big))));
                    crate::shared::locker::work(b, move |s| stash::bytes_of(s, id), move |_, got| {
                        let Some((me, big)) = READING.with(|r| r.take()).and_then(|(m, big)| Some((m.upgrade()?, big))) else { return };
                        let l = if big { &me.big } else { &me.look };
                        if l.id.get() == id {
                            let got = got.unwrap_or_default();
                            let text = String::from_utf8_lossy(&got[..got.len().min(TEXT)]).replace('\0', "");
                            gtk_text_buffer_set_text(gtk_text_view_get_buffer(l.text), c(&text).as_ptr(), -1);
                        }
                    });
                }
                Kind::Other => {
                    set_icon(l.other_icon, icon_of(Kind::Other));
                    l.only(l.other);
                }
            }
        }
    }

    fn say_file(&self, i: &Item) {
        set_text(self.name, &i.name);
        set_text(self.about, &about(i));
    }

    /// A file was chosen in the list.
    fn picked(self: &Rc<Self>, b: &Browser) {
        if self.filling.get() {
            return;
        }
        let at = unsafe { gtk_single_selection_get_selected(self.choice) } as usize;
        let Some(i) = self.listed.borrow().get(at).cloned() else { return };
        self.show_in(b, &self.look, &i);
        self.say_file(&i);
    }

    // ---- filling the page

    fn is_viewing(&self) -> bool {
        self.big.id.get() != 0
    }

    fn view(self: &Rc<Self>, b: &Browser, id: u64) {
        let Some(i) = b.stash.shelf.get(id).cloned() else { return };
        if !self.is_viewing() {
            gtk::open_up(self.viewer);
        }
        self.show_in(b, &self.big, &i);
        self.say_big(&i);
        self.fill_strip();
        // The next one will be there when it's asked for.
        let next = self.beside(1).filter(|n| b.stash.shelf.get(*n).is_some_and(|i| i.kind() == Kind::Photo) && !self.full.borrow().all.contains_key(n));
        if let (Some(n), Some(l)) = (next, self.loader.borrow().as_ref()) {
            l.want(n, true);
            if i.kind() == Kind::Photo {
                l.want(id, true);
            }
        }
    }

    fn say_big(&self, i: &Item) {
        set_text(self.title, &i.name);
        set_text(self.under, &about(i));
        set_class(self.big_star, "on", i.starred);
        tip(self.big_star, if i.starred { "Remove the Star (S)" } else { "Star (S)" });
    }

    fn close(&self) {
        self.playing.set(0);
        set_icon_of(self.play, "media-playback-start");
        self.big.clear();
        show(self.viewer, false);
        self.others.borrow_mut().retain(|o| o.0 != 0);
        self.focus_list();
    }

    fn focus_list(&self) {
        unsafe { gtk_widget_grab_focus(if self.of_photos.get() { self.photos } else { self.files }) };
    }

    /// The one that's so many further on.
    fn beside(&self, by: i64) -> Option<u64> {
        let l = self.listed.borrow();
        let at = l.iter().position(|i| i.id == self.big.id.get())? as i64 + by;
        usize::try_from(at).ok().and_then(|i| l.get(i)).map(|i| i.id)
    }

    fn step(self: &Rc<Self>, b: &Browser, by: i64) {
        if let Some(id) = self.beside(by) {
            self.view(b, id);
        }
    }

    fn star_big(&self, b: &mut Browser) {
        let id = self.big.id.get();
        let on = b.stash.shelf.get(id).is_some_and(|i| i.starred);
        stash::star(b, &[id], !on);
    }

    /// Goes from one to the next by itself.
    fn start(self: &Rc<Self>, _: &Browser, on: bool) {
        thread_local!(static RUN: Cell<u32> = const { Cell::new(0) });
        let run = RUN.with(|r| r.replace(r.get().wrapping_add(1))).wrapping_add(1).max(1);
        self.playing.set(if on { run } else { 0 });
        set_icon_of(self.play, if on { "media-playback-pause" } else { "media-playback-start" });
        fn next(me: Weak<Vault>, run: u32) {
            after(4.0, move || with(move |b| {
                let Some(v) = me.upgrade().filter(|v| v.playing.get() == run && v.is_viewing()) else { return };
                match v.beside(1).or_else(|| v.listed.borrow().first().map(|i| i.id)) {
                    Some(id) => v.view(b, id),
                    None => return,
                }
                next(me, run);
            }));
        }
        if on {
            next(Rc::downgrade(self), run);
        }
    }

    fn fill_strip(self: &Rc<Self>) {
        self.others.borrow_mut().retain(|o| o.0 != 0);
        unsafe {
            while !gtk_widget_get_first_child(self.strip).is_null() {
                gtk_box_remove(self.strip, gtk_widget_get_first_child(self.strip));
            }
            for by in -6..=6 {
                let Some(id) = self.beside(by) else { continue };
                let (cell, picture) = shot(52, 40);
                let i = self.listed.borrow().iter().find(|i| i.id == id).cloned().unwrap_or_default();
                if i.thumb {
                    gtk_picture_set_paintable(picture, self.small_of(id).unwrap_or(NULL));
                    self.others.borrow_mut().push((0, id, picture));
                } else {
                    let w = icon(icon_of(i.kind()), 16);
                    gtk_overlay_add_overlay(cell, w);
                }
                let w = gtk::button(cell, "");
                class(w, if by == 0 { "shot on" } else { "shot" });
                show(w, !self.narrow.get() || (-2..=2).contains(&by));
                let me = self.clone();
                when_clicked(w, move |b| me.view(b, id));
                add(self.strip, &[w]);
            }
        }
    }

    // ---- choosing some

    fn choose(self: &Rc<Self>, b: &Browser, on: bool) {
        self.choosing.set(on);
        self.chosen.borrow_mut().clear();
        set_class(self.select, "on", on);
        set_class(self.root, "choosing", on);
        self.mark_chosen();
        self.look_bar(b);
    }

    fn mark_chosen(&self) {
        let chosen = self.chosen.borrow();
        for (id, _, w) in self.shots.borrow().values().flatten() {
            set_class(*w, "chosen", chosen.contains(id));
        }
    }

    fn pressed(self: &Rc<Self>, b: &Browser, id: u64) {
        if !self.choosing.get() {
            return self.view(b, id);
        }
        let had = self.chosen.borrow_mut().remove(&id);
        if !had {
            self.chosen.borrow_mut().insert(id);
        }
        self.mark_chosen();
        self.look_bar(b);
    }

    /// The line at the foot: what's going on, or what can be done with what's chosen.
    fn look_bar(&self, b: &Browser) {
        let (choosing, n) = (self.choosing.get(), self.chosen.borrow().len());
        let left = b.stash.originals.len();
        if let Some((done, of)) = b.stash.adding {
            set_text(self.bar_text, &if of == 0 { "Adding…".into() } else { format!("Adding {} of {of}", (done + 1).min(of)) });
        } else if choosing {
            set_text(self.bar_text, &if n == 0 { "Pick the ones you mean".into() } else { format!("{n} chosen") });
        } else if left > 0 {
            set_text(self.bar_text, &format!("{} copied in. The originals are still where they were.", count(left, "file")));
        }
        let idle = b.stash.adding.is_none();
        show(self.originals, idle && !choosing && left > 0);
        for w in [self.bar_star, self.bar_out, self.bar_remove] {
            show(w, idle && choosing && n > 0);
        }
        show(self.bar, !idle || choosing || left > 0);
    }

    fn chosen_ids(&self) -> Vec<u64> {
        self.chosen.borrow().iter().copied().collect()
    }

    fn ask_remove(self: &Rc<Self>, b: &Browser, ids: Vec<u64>) {
        let what = match &ids[..] {
            [id] => b.stash.shelf.get(*id).map_or("this file".into(), |i| format!("“{}”", i.name)),
            all => count(all.len(), "file"),
        };
        let me = self.clone();
        gtk::confirm(b, &format!("Delete {what}?"), "It’s deleted from the Vault for good, not moved to the trash.", "Delete", move |b| {
            // The next one takes its place.
            if me.is_viewing() {
                if let Some(id) = me.beside(1).or_else(|| me.beside(-1)) {
                    me.view(b, id);
                }
            }
            stash::remove(b, &ids);
            me.choose(b, false);
        });
    }
}

thread_local!(static READING: RefCell<Option<(Weak<Vault>, bool)>> = const { RefCell::new(None) });

fn about(i: &Item) -> String {
    let clock = Clock::new();
    let mut all = vec![clock.full(if i.is_seen() { i.taken } else { i.added } as i64), size(i.size)];
    if i.wide > 0 && i.kind() == Kind::Photo {
        all.push(format!("{} × {}", i.wide, i.high));
    }
    all.join("  ·  ")
}

fn set_icon_of(button: P, name: &str) {
    unsafe { set_icon(gtk_button_get_child(button), name) };
}

unsafe fn splice(model: P, n: usize) {
    let mut fresh: Vec<Str> = vec![c"".as_ptr(); n];
    fresh.push(NONE);
    gtk_string_list_splice(model, 0, g_list_model_get_n_items(model), fresh.as_ptr());
}

/// A picture that takes this much room whatever's in it.
fn shot(w: c_int, h: c_int) -> (P, P) {
    unsafe {
        let cell = gtk_overlay_new();
        gtk_widget_set_overflow(cell, 1);
        class(cell, "cell");
        let room = row(0);
        gtk_widget_set_size_request(room, w, h);
        gtk_overlay_set_child(cell, room);
        let picture = gtk_picture_new();
        gtk_picture_set_can_shrink(picture, 1);
        gtk_picture_set_content_fit(picture, 2);
        gtk_overlay_add_overlay(cell, picture);
        (cell, picture)
    }
}

// ---------------------------------------------------------------- rows

unsafe extern "C" fn photo_row(_: P, item: P, _: P) {
    let line = row(GAP);
    class(line, "shots");
    gtk_list_item_set_child(item, line);
    gtk_list_item_set_activatable(item, 0);
    gtk_list_item_set_focusable(item, 0);
}

unsafe extern "C" fn photo_bind(_: P, item: P, me: P) {
    let me = &*(me as *const Rc<Vault>);
    let line = gtk_list_item_get_child(item);
    while !gtk_widget_get_first_child(line).is_null() {
        gtk_box_remove(line, gtk_widget_get_first_child(line));
    }
    let lines = me.lines.borrow();
    let mut here = Vec::new();
    match lines.get(gtk_list_item_get_position(item) as usize) {
        Some(Line::Head(name)) => {
            let l = label(name);
            class(l, "heading month");
            add(line, &[l]);
        }
        Some(Line::Row(all, high)) => {
            for (id, wide) in all {
                let (cell, picture) = shot(*wide, *high);
                let i = me.listed.borrow().iter().find(|i| i.id == *id).cloned().unwrap_or_default();
                if i.thumb {
                    if let Some(t) = me.small_of(*id) {
                        gtk_picture_set_paintable(picture, t);
                    }
                } else {
                    let sign = icon(icon_of(i.kind()), 32);
                    class(sign, "dim-label");
                    gtk_overlay_add_overlay(cell, sign);
                }
                for (on, name, side) in [(i.kind() == Kind::Video, "media-playback-start", START), (i.starred, "starred", END)] {
                    if on {
                        let badge = icon(name, 14);
                        class(badge, "badge");
                        gtk_widget_set_halign(badge, side);
                        gtk_widget_set_valign(badge, END);
                        gtk_overlay_add_overlay(cell, badge);
                    }
                }
                let tick = icon("object-select", 14);
                class(tick, "tick");
                gtk_widget_set_halign(tick, END);
                gtk_widget_set_valign(tick, START);
                gtk_overlay_add_overlay(cell, tick);
                let w = gtk::button(cell, &i.name);
                class(w, "shot");
                set_class(w, "chosen", me.chosen.borrow().contains(id));
                let (m, id) = (me.clone(), *id);
                when_clicked(w, move |b| m.pressed(b, id));
                add(line, &[w]);
                here.push((id, picture, w));
            }
        }
        None => {}
    }
    drop(lines);
    me.shots.borrow_mut().insert(item as usize, here);
}

unsafe extern "C" fn photo_gone(_: P, item: P, me: P) {
    let me = &*(me as *const Rc<Vault>);
    me.shots.borrow_mut().remove(&(item as usize));
}

unsafe extern "C" fn file_row(_: P, item: P, _: P) {
    let line = row(12);
    class(line, "file");
    let (cell, picture) = shot(36, 36);
    let sign = icon("text-x-generic", 16);
    gtk_overlay_add_overlay(cell, sign);
    gtk_widget_set_valign(cell, CENTER);
    let (name, sub) = (label(""), label(""));
    class(sub, "caption dim-label");
    let col = column(1);
    gtk_widget_set_valign(col, CENTER);
    gtk_widget_set_hexpand(col, 1);
    add(col, &[name, sub]);
    let star = icon("starred", 12);
    class(star, "star");
    add(line, &[cell, col, star]);
    gtk_list_item_set_child(item, line);
    for (key, w) in [(c"picture", picture), (c"sign", sign), (c"name", name), (c"sub", sub), (c"star", star)] {
        g_object_set_data_full(item, key.as_ptr(), w, None);
    }
}

unsafe extern "C" fn file_bind(_: P, item: P, me: P) {
    let me = &*(me as *const Rc<Vault>);
    let Some(i) = me.listed.borrow().get(gtk_list_item_get_position(item) as usize).cloned() else { return };
    let part = |key: &std::ffi::CStr| g_object_get_data(item, key.as_ptr());
    set_text(part(c"name"), &i.name);
    set_text(part(c"sub"), &format!("{}  ·  {}", size(i.size), Clock::new().short(i.added as i64)));
    show(part(c"star"), i.starred);
    set_icon(part(c"sign"), icon_of(i.kind()));
    show(part(c"sign"), !i.thumb);
    let picture = part(c"picture");
    gtk_picture_set_paintable(picture, if i.thumb { me.small_of(i.id).unwrap_or(NULL) } else { NULL });
    let mut others = me.others.borrow_mut();
    others.retain(|o| o.0 != item as usize);
    others.push((item as usize, i.id, picture));
}

unsafe extern "C" fn file_gone(_: P, item: P, me: P) {
    let me = &*(me as *const Rc<Vault>);
    me.others.borrow_mut().retain(|o| o.0 != item as usize);
}

unsafe extern "C" fn file_activated(_: P, at: c_uint, me: P) {
    let me = (*(me as *const Rc<Vault>)).clone();
    later(move || with(move |b| {
        let id = me.listed.borrow().get(at as usize).map(|i| i.id);
        if me.narrow.get() {
            me.file_open.set(true);
            me.arrange();
        } else if let Some(id) = id {
            me.view(b, id);
        }
    }));
}

unsafe extern "C" fn drop_me(me: P, _: P) {
    drop(Box::from_raw(me as *mut Rc<Vault>));
}

/// The page became wider, or narrower.
unsafe extern "C" fn sized(_: P, w: c_int, _: c_int, me: P) {
    let me = (*(me as *const Rc<Vault>)).clone();
    if me.wide.replace(w) != w {
        after(0.05, move || {
            if me.wide.get() == w && me.of_photos.get() {
                me.lay_out(false);
            }
        });
    }
}

/// Files were let go of over the page.
unsafe extern "C" fn dropped(_: P, value: P, _: c_double, _: c_double, _: P) -> c_int {
    #[repr(C)]
    struct List {
        data: P,
        next: *mut List,
    }
    let all = g_value_get_boxed(value);
    if all.is_null() {
        return 0;
    }
    let mut at = gdk_file_list_get_files(all) as *mut List;
    let first = at;
    let mut paths = Vec::new();
    while !at.is_null() {
        paths.push(std::path::PathBuf::from(take_text(g_file_get_path((*at).data))));
        at = (*at).next;
    }
    g_slist_free(first as P);
    paths.retain(|p| !p.as_os_str().is_empty());
    later(move || with(move |b| stash::add(b, paths)));
    1
}

/// Ctrl and the wheel make a photo bigger.
unsafe extern "C" fn wheeled(c: P, _: c_double, dy: c_double, me: P) -> c_int {
    let me = &*(me as *const Rc<Vault>);
    if gtk_event_controller_get_current_event_state(c) & 4 == 0 {
        return 0;
    }
    me.big.zoom_to(me.big.zoom.get() * (-dy * 0.25).exp());
    1
}

/// Two presses make it bigger, or as it was.
unsafe extern "C" fn twice(_: P, n: c_int, _: c_double, _: c_double, me: P) {
    let me = &*(me as *const Rc<Vault>);
    if n == 2 {
        me.big.zoom_to(if me.big.zoom.get() > 1.0 { 1.0 } else { 2.5 });
    }
}

pub fn make(b: &Browser) -> Rc<dyn Page> {
    unsafe {
        let tabs = ["Photos", "Files"].map(|t| word_button(t, "", |_| {}));
        let hold = water::marked_row(2, Ink::Raised, 7.0).root;
        class(hold, "hold");
        gtk_widget_set_valign(hold, CENTER);
        add(hold, &tabs);
        let search = gtk_search_entry_new();
        gtk_search_entry_set_placeholder_text(search, c"Search".as_ptr());
        gtk_widget_set_valign(search, CENTER);
        gtk_widget_set_hexpand(search, 1);
        let starred = icon_button(icon("starred", 16), "Only Starred");
        class(starred, "starry");
        let (smaller, larger) = (icon_button(icon("zoom-out", 16), "Smaller"), icon_button(icon("zoom-in", 16), "Larger"));
        let sort = icon_button(icon("view-sort-descending", 16), "Sort");
        let select = icon_button(icon("object-select", 16), "Choose Some");
        let more = word_button("Add…", "suggested-action", |b| system::choose_files(b, stash::add));
        let head = private::head(b, "Vault", &[gtk::spring(), more]);
        let tools = row(2);
        class(tools, "tools");
        add(tools, &[hold, search, water::buttons(2, 9.0, &[starred, smaller, larger, sort, select])]);

        // ---- photos
        let model = gtk_string_list_new([NONE].as_ptr());
        let factory = gtk_signal_list_item_factory_new();
        let photos = gtk_list_view_new(gtk_no_selection_new(model), factory);
        class(photos, "photos");
        let photo_scroll = gtk_scrolled_window_new();
        gtk_scrolled_window_set_policy(photo_scroll, 2, 1);
        gtk_scrolled_window_set_child(photo_scroll, photos);

        // ---- files
        let file_model = gtk_string_list_new([NONE].as_ptr());
        let choice = gtk_single_selection_new(file_model);
        gtk_single_selection_set_autoselect(choice, 0);
        gtk_single_selection_set_can_unselect(choice, 1);
        let file_factory = gtk_signal_list_item_factory_new();
        let files = gtk_list_view_new(choice, file_factory);
        class(files, "navigation-sidebar files");
        let file_scroll = gtk_scrolled_window_new();
        gtk_scrolled_window_set_policy(file_scroll, 2, 1);
        gtk_scrolled_window_set_child(file_scroll, files);
        gtk_widget_set_vexpand(file_scroll, 1);
        let file_side = column(0);
        class(file_side, "side");
        gtk_widget_set_size_request(file_side, 280, -1);
        add(file_side, &[file_scroll]);
        let look = Look::new(frame(true));
        let file_back = icon_button(icon("go-previous", 16), "All Files");
        let (name, about) = (label(""), label(""));
        class(name, "heading");
        class(about, "caption dim-label");
        let names = column(2);
        gtk_widget_set_hexpand(names, 1);
        add(names, &[name, about]);
        let file_menu = icon_button(icon("view-more", 16), "More");
        let foot = row(8);
        class(foot, "filefoot");
        add(foot, &[file_back, names, file_menu]);
        let file_desk = column(0);
        gtk_widget_set_hexpand(file_desk, 1);
        class(file_desk, "filedesk");
        add(file_desk, &[look.root, foot]);
        let file_both = row(0);
        add(file_both, &[file_side, file_desk]);

        let empty = adw_status_page_new();
        let first = word_button("Add Files…", "suggested-action pill", |b| system::choose_files(b, stash::add));
        gtk_widget_set_halign(first, CENTER);
        adw_status_page_set_child(empty, first);
        let body = gtk_stack_new();
        gtk_widget_set_vexpand(body, 1);
        gtk_stack_set_hhomogeneous(body, 0);
        for w in [empty, photo_scroll, file_both] {
            gtk_stack_add_child(body, w);
        }

        // ---- the line at the foot
        let bar_text = label("");
        let bar_star = word_button("Star", "", |_| {});
        let bar_out = word_button("Save Copies", "", |_| {});
        let bar_remove = word_button("Delete…", "destructive-action", |_| {});
        let originals = row(8);
        add(originals, &[
            word_button("Keep Them", "", |b| stash::handle(b, "vaultKeep", "")),
            word_button("Move Originals to Trash", "suggested-action", stash::trash_originals),
        ]);
        let bar = row(8);
        class(bar, "footbar");
        add(bar, &[bar_text, bar_star, bar_out, bar_remove, originals]);

        let ruler = gtk_drawing_area_new();
        let page = column(0);
        add(page, &[head.root, tools, ruler, body, bar]);

        // ---- filling the page
        let big = Look::new(frame(true));
        let close = icon_button(icon("go-previous", 16), "Back (Esc)");
        let (title, under) = (label(""), label(""));
        class(title, "heading");
        class(under, "caption dim-label");
        let names = column(1);
        gtk_widget_set_hexpand(names, 1);
        add(names, &[title, under]);
        let play = icon_button(icon("media-playback-start", 16), "Slideshow (Space)");
        let big_star = icon_button(icon("starred", 16), "");
        class(big_star, "starry");
        let big_menu = icon_button(icon("view-more", 16), "More");
        let top = row(6);
        class(top, "top");
        add(top, &[close, names, play, big_star, big_menu]);
        let stage = gtk_overlay_new();
        gtk_widget_set_vexpand(stage, 1);
        gtk_overlay_set_child(stage, big.root);
        let arrows = [("go-previous", START, "Previous (Left)"), ("go-next", END, "Next (Right)")].map(|(i, side, hint)| {
            let w = icon_button(icon(i, 16), hint);
            class(w, "circular arrow");
            gtk_widget_set_halign(w, side);
            gtk_overlay_add_overlay(stage, w);
            w
        });
        let strip = row(4);
        class(strip, "strip");
        gtk_widget_set_halign(strip, CENTER);
        let viewer = column(0);
        class(viewer, "viewer");
        add(viewer, &[top, stage, strip]);
        show(viewer, false);
        let root = gtk_overlay_new();
        class(root, "vault");
        class(empty, "compact");
        gtk_overlay_set_child(root, page);
        gtk_overlay_add_overlay(root, viewer);

        let me = Rc::new(Vault {
            root, head, tabs, search, starred, smaller, larger, sort, select, bar, bar_text, bar_star, bar_out, bar_remove, originals, body, photos, model, files, file_side, file_desk, file_back, file_model, choice, empty, first, look, name, about,
            viewer, big, title, under, big_star, play, strip,
            loader: RefCell::new(b.locker.store.clone().map(Loader::new)), small: RefCell::default(), full: RefCell::default(), lines: RefCell::default(), listed: RefCell::default(), shots: RefCell::default(), others: RefCell::default(), chosen: RefCell::default(),
            choosing: Cell::new(false), of_photos: Cell::new(true), only_starred: Cell::new(false), by: Cell::new(By::Newest), high: Cell::new(190.0), wide: Cell::new(0), playing: Cell::new(0), narrow: Cell::new(false), file_open: Cell::new(false), filling: Cell::new(false),
        });
        OPEN.with(|o| o.borrow_mut().push(Rc::downgrade(&me)));
        let hook = |o: P, signal: &std::ffi::CStr, f: *const ()| {
            g_signal_connect_data(o, signal.as_ptr(), f, Box::into_raw(Box::new(me.clone())) as P, drop_me as *const () as P, 0);
        };
        hook(factory, c"setup", photo_row as *const ());
        hook(factory, c"bind", photo_bind as *const ());
        hook(factory, c"unbind", photo_gone as *const ());
        hook(file_factory, c"setup", file_row as *const ());
        hook(file_factory, c"bind", file_bind as *const ());
        hook(file_factory, c"unbind", file_gone as *const ());
        hook(files, c"activate", file_activated as *const ());
        hook(ruler, c"resize", sized as *const ());
        let wheel = gtk_event_controller_scroll_new(1);
        gtk_event_controller_set_propagation_phase(wheel, 1);
        hook(wheel, c"scroll", wheeled as *const ());
        gtk_widget_add_controller(stage, wheel);
        let click = gtk_gesture_click_new();
        hook(click, c"pressed", twice as *const ());
        gtk_widget_add_controller(me.big.scroll, click);
        let target = gtk_drop_target_new(gdk_file_list_get_type(), 1);
        hook(target, c"drop", dropped as *const ());
        gtk_widget_add_controller(root, target);

        let m = me.clone();
        when_changed(choice, "selected", move |b| m.picked(b));
        for (i, w) in tabs.into_iter().enumerate() {
            let m = me.clone();
            when_clicked(w, move |b| m.turn(b, i == 0));
        }
        let m = me.clone();
        when(search, "search-changed", move |b| m.fill(b));
        when(search, "stop-search", move |_| gtk::set_entry(search, ""));
        let m = me.clone();
        when_clicked(starred, move |b| {
            m.only_starred.set(!m.only_starred.get());
            m.fill(b);
        });
        for (w, by) in [(smaller, 1.0 / 1.3), (larger, 1.3)] {
            let m = me.clone();
            when_clicked(w, move |_| {
                m.high.set((m.high.get() * by).clamp(90.0, 460.0));
                m.lay_out(false);
            });
        }
        let m = me.clone();
        when(sort, "clicked", move |b| {
            let all = SORTS.map(|(words, icon, by)| {
                let to = m.clone();
                menus::Item::new(words, icon, move |b| {
                    to.by.set(by);
                    to.fill(b);
                }).ticked(m.by.get() == by)
            });
            menu::list(b, sort, vec![all.into()]);
        });
        let m = me.clone();
        when_clicked(select, move |b| {
            let on = !m.choosing.get();
            if on && !m.of_photos.get() {
                // Choosing many is done among pictures and signs.
                gtk::toast(b, "Choose files one at a time here, or several under Photos");
                return;
            }
            m.choose(b, on);
        });
        let m = me.clone();
        when_clicked(bar_star, move |b| {
            let ids = m.chosen_ids();
            stash::star(b, &ids, true);
            m.choose(b, false);
        });
        let m = me.clone();
        when_clicked(bar_out, move |b| {
            stash::take_out(b, &m.chosen_ids());
            m.choose(b, false);
        });
        let m = me.clone();
        when_clicked(bar_remove, move |b| m.ask_remove(b, m.chosen_ids()));
        let m = me.clone();
        when_clicked(file_back, move |_| {
            m.file_open.set(false);
            m.arrange();
        });
        for (w, big) in [(file_menu, false), (big_menu, true)] {
            let m = me.clone();
            when(w, "clicked", move |b| {
                let id = if big { m.big.id.get() } else { m.look.id.get() };
                let Some(i) = b.stash.shelf.get(id).cloned() else { return };
                let (m1, m2) = (m.clone(), m.clone());
                let sub = format!("{} · {}", ["Photo", "Video", "Sound", "PDF", "Text", "File"][i.kind() as usize], size(i.size));
                let mut row = vec![
                    menus::Item::new(if i.starred { "Starred" } else { "Star" }, if i.starred { Icon("starred", "star.fill") } else { Icon("non-starred", "star") }, move |b| stash::star(b, &[id], !i.starred)).ticked(i.starred),
                    menus::Item::new("Rename", Icon("document-edit", "pencil"), move |b| ask_name(b, id)),
                    menus::Item::new("Copy Out", Icon("folder-download", "square.and.arrow.down"), move |b| stash::take_out(b, &[id])),
                ];
                if !big {
                    row.insert(0, menus::Item::new("View", Icon("view-fullscreen", "arrow.up.left.and.arrow.down.right"), move |b| m1.view(b, id)));
                }
                let head = menus::Head { title: i.name, sub, url: String::new(), icon: Some(Icon("folder-documents", "doc")) };
                let gone = menus::Item::new("Delete…", Icon("user-trash", "trash"), move |b| m2.ask_remove(b, vec![id])).danger();
                menu::open(b, w, menus::Menu { head: Some(head), parts: vec![vec![menus::Line::Row(row)], vec![menus::Line::Do(gone)]] });
            });
        }
        let m = me.clone();
        when_clicked(close, move |_| m.close());
        for (w, by) in arrows.into_iter().zip([-1, 1]) {
            let m = me.clone();
            when_clicked(w, move |b| m.step(b, by));
        }
        let m = me.clone();
        when_clicked(big_star, move |b| m.star_big(b));
        let m = me.clone();
        when_clicked(play, move |b| m.start(b, m.playing.get() == 0));
        me.arrange();
        me.fill(b);
        Rc::new(me)
    }
}

/// Asks for another name.
fn ask_name(b: &Browser, id: u64) {
    unsafe extern "C" fn answered(_: P, answer: Str, f: P) {
        if text(answer) == "yes" {
            (*(f as *const Box<dyn Fn()>))();
        }
    }
    unsafe extern "C" fn gone(f: P, _: P) {
        drop(Box::from_raw(f as *mut Box<dyn Fn()>));
    }
    let Some(name) = b.stash.shelf.get(id).map(|i| i.name.clone()) else { return };
    unsafe {
        let d = adw_alert_dialog_new(c"Rename".as_ptr(), NONE);
        let e = gtk_entry_new();
        gtk::set_entry(e, &name);
        g_object_set(e, c"activates-default".as_ptr(), 1 as c_int, NONE);
        adw_alert_dialog_set_extra_child(d, e);
        adw_alert_dialog_add_response(d, c"no".as_ptr(), c"Cancel".as_ptr());
        adw_alert_dialog_add_response(d, c"yes".as_ptr(), c"Rename".as_ptr());
        adw_alert_dialog_set_response_appearance(d, c"yes".as_ptr(), 1);
        adw_alert_dialog_set_default_response(d, c"yes".as_ptr());
        adw_alert_dialog_set_close_response(d, c"no".as_ptr());
        let done: Box<dyn Fn()> = Box::new(move || {
            let t = gtk::entry_text(e);
            later(move || with(move |b| stash::rename(b, id, &t)));
        });
        g_signal_connect_data(d, c"response".as_ptr(), answered as *const (), Box::into_raw(Box::new(done)) as P, gone as *const () as P, 0);
        let window = b.window;
        later(move || {
            adw_dialog_present(d, window);
            gtk_widget_grab_focus(e);
            // (Not the ending.)
            gtk_editable_select_region(e, 0, name.rsplit_once('.').map_or(-1, |(s, _)| s.chars().count() as c_int));
        });
    }
}
