//! Notes: a list, and a page to write and draw on.

use super::lists::Clock;
use super::private::{self, Head};
use super::{News, Page};
use crate::os::ffi::*;
use crate::os::gtk::{self, add, class, column, icon, icon_button, label, row, set_class, show, tip, when, when_clicked, START};
use crate::os::water::{self, Ink};
use crate::os::{later, with, Browser};
use crate::shared::notes;
use std::cell::{Cell, RefCell};
use std::ffi::{c_double, c_int, c_uint};
use std::rc::Rc;
use volant_core::notes::{sorted, Stroke, Tool, COLORS, MARKER, NIBS, PALETTE, WIDTH};

#[derive(Clone, Copy, PartialEq)]
enum Hand {
    Type,
    Pen,
    Marker,
    Eraser,
}
const HANDS: [(Hand, &str, &str); 4] = [
    (Hand::Type, "M3 3.5V2.5H13V3.5M8 2.5V13.5M6 13.5H10", "Write"),
    (Hand::Pen, "M2.5 13.5L3.4 10L11.2 2.2A1.4 1.4 0 0 1 13.8 4.8L6 12.6Z M9.8 3.6L12.4 6.2", "Pen"),
    (Hand::Marker, "M5.5 9.5L11 2.5L14 5L8 11.2Z M5.5 9.5L4 12L5.6 13L8 11.2 M2.5 14H8", "Marker"),
    (Hand::Eraser, "M6 13.5L2.6 10.1A1 1 0 0 1 2.6 8.7L8.7 2.6A1 1 0 0 1 10.1 2.6L13.4 5.9A1 1 0 0 1 13.4 7.3L7.2 13.5Z M5.6 5.7L10.3 10.4 M6 13.5H13.5", "Eraser"),
];

/// What a row says: its note, title, line, day, and whether it's pinned.
type Said = (u64, String, String, String, bool);

struct Notes {
    root: P,
    head: Head,
    side: P,
    search: P,
    list: P,
    said: RefCell<Vec<Said>>,
    rows: RefCell<Vec<P>>,
    /// The page, or what's there when there are no notes.
    desk: P,
    empty: P,
    back: P,
    tools: P,
    hands: [P; 4],
    pots: P,
    pots_all: Vec<P>,
    nibs: [P; 3],
    pin: P,
    copy: P,
    undo: P,
    redo: P,
    scroll: P,
    sheet: P,
    view: P,
    hint: P,
    /// What's drawn, and what's being drawn.
    dry: P,
    wet: P,
    id: Cell<u64>,
    hand: Cell<Hand>,
    color: Cell<u8>,
    nib: Cell<usize>,
    ink: RefCell<Vec<Stroke>>,
    now: RefCell<Option<Stroke>>,
    from: Cell<(f64, f64)>,
    erased: Cell<bool>,
    past: RefCell<Vec<Vec<Stroke>>>,
    future: RefCell<Vec<Vec<Stroke>>>,
    /// It's being filled in, not written in.
    filling: Cell<bool>,
    narrow: Cell<bool>,
}

impl Page for Rc<Notes> {
    fn root(&self) -> P {
        self.root
    }
    fn focus(&self) {
        unsafe { gtk_widget_grab_focus(if self.id.get() == 0 { self.list } else { self.view }) };
    }
    fn hear(&self, b: &Browser, news: &News) {
        match news {
            News::Notes => self.fill(b),
            News::NoteAdded(id) => {
                self.fill(b);
                self.show(b, *id);
                unsafe { gtk_widget_grab_focus(self.view) };
            }
            News::Motion => unsafe { gtk_widget_queue_draw(self.dry) },
            News::Locker(_) => self.head.look(b),
            _ => {}
        }
    }
    fn narrow(&self, on: bool) {
        self.narrow.set(on);
        self.fit();
        self.arrange(self.id.get() != 0 && !on);
    }
    fn search(&self) -> bool {
        unsafe { gtk_widget_grab_focus(self.search) };
        true
    }
    fn go(&self, place: &str) {
        if place == "draw" {
            let me = self.clone();
            later(move || with(move |b| {
                let open = Some(me.id.get()).filter(|i| *i != 0);
                if let Some(id) = open.or_else(|| b.notes.all.iter().max_by_key(|n| n.edited).map(|n| n.id)) {
                    me.show(b, id);
                }
                me.choose(b, Hand::Pen);
            }));
        }
    }
    fn key(&self, b: &mut Browser, mods: c_uint, key: c_uint) -> bool {
        let ch = char::from_u32(key).unwrap_or(' ').to_ascii_lowercase();
        // (Writing has its own.)
        if self.hand.get() != Hand::Type && ch == 'z' && (mods == 4 || mods == 5) {
            self.step(b, mods == 4);
            return true;
        }
        false
    }
}

impl Notes {
    /// In a narrow window there's the list, or the page.
    fn arrange(&self, page: bool) {
        let narrow = self.narrow.get();
        show(self.side, !narrow || !page);
        show(self.desk, !narrow || page);
        show(self.back, narrow);
        set_class(self.side, "alone", narrow);
        unsafe { gtk_widget_set_hexpand(self.side, narrow as c_int) };
    }

    fn fill(self: &Rc<Self>, b: &Browser) {
        let clock = Clock::new();
        let typed = gtk::entry_text(self.search);
        let all: Vec<Said> = sorted(&b.notes.all, &typed).iter().map(|n| (n.id, n.title(), n.more(), clock.short(n.edited as i64), n.pinned)).collect();
        if *self.said.borrow() != all {
            unsafe {
                for r in self.rows.borrow_mut().drain(..) {
                    gtk_list_box_remove(self.list, r);
                }
                for (_, title, more, day, pinned) in &all {
                    let r = gtk_list_box_row_new();
                    let (top, under) = (row(6), row(6));
                    let t = label(title);
                    class(t, "heading");
                    add(top, &[t]);
                    if *pinned {
                        add(top, &[icon("view-pin", 12)]);
                    }
                    let (d, m) = (label(day), label(more));
                    gtk_widget_set_hexpand(d, 0);
                    class(d, "caption");
                    class(m, "caption dim-label");
                    add(under, &[d, m]);
                    let col = column(2);
                    class(col, "thing");
                    add(col, &[top, under]);
                    gtk_list_box_row_set_child(r, col);
                    gtk_list_box_insert(self.list, r, -1);
                    self.rows.borrow_mut().push(r);
                }
            }
            *self.said.borrow_mut() = all;
        }
        let here = notes::get(b, self.id.get()).is_some();
        if !here && self.id.replace(0) != 0 {
            self.arrange(false);
        }
        // The newest is open to begin with.
        if self.id.get() == 0 && !self.narrow.get() && typed.is_empty() {
            let first = self.said.borrow().first().map(|s| s.0);
            if let Some(id) = first {
                self.show(b, id);
            }
        }
        self.mark(b);
        let any = self.id.get() != 0;
        show(self.scroll, any);
        show(self.tools, any);
        show(self.empty, !any && b.notes.loaded);
    }

    /// Which row is chosen, and what can be done.
    fn mark(&self, b: &Browser) {
        let at = self.said.borrow().iter().position(|s| s.0 == self.id.get());
        let pinned = notes::get(b, self.id.get()).is_some_and(|n| n.pinned);
        unsafe {
            gtk_list_box_select_row(self.list, at.and_then(|i| self.rows.borrow().get(i).copied()).unwrap_or(NULL));
            set_class(self.pin, "on", pinned);
            tip(self.pin, if pinned { "Unpin" } else { "Pin to the Top" });
            let drawing = self.hand.get() != Hand::Type;
            show(self.undo, drawing);
            show(self.redo, drawing);
            gtk_widget_set_sensitive(self.undo, !self.past.borrow().is_empty() as c_int);
            gtk_widget_set_sensitive(self.redo, !self.future.borrow().is_empty() as c_int);
        }
        self.fit();
    }

    /// In a narrow window there's no room for every tool while drawing.
    fn fit(&self) {
        let room = self.hand.get() == Hand::Type || !self.narrow.get();
        show(self.pin, room);
        show(self.copy, room);
    }

    fn show(&self, b: &Browser, id: u64) {
        let Some(n) = notes::get(b, id) else { return };
        if self.id.replace(id) != id {
            self.filling.set(true);
            unsafe { gtk_text_buffer_set_text(gtk_text_view_get_buffer(self.view), c(&n.text).as_ptr(), -1) };
            self.filling.set(false);
            *self.ink.borrow_mut() = n.ink.clone();
            self.past.borrow_mut().clear();
            self.future.borrow_mut().clear();
            show(self.hint, n.is_empty());
            unsafe {
                gtk_adjustment_set_value(gtk_scrolled_window_get_vadjustment(self.scroll), 0.0);
                gtk_widget_queue_draw(self.dry);
            }
            self.stretch();
        }
        show(self.scroll, true);
        show(self.tools, true);
        show(self.empty, false);
        self.arrange(true);
        self.mark(b);
    }

    /// The page is as long as what's on it, and always has room for more.
    fn stretch(&self) {
        let ink = self.ink.borrow().iter().fold(0.0, |m: f64, s| m.max(s.bottom()));
        unsafe { gtk_widget_set_size_request(self.sheet, WIDTH as c_int, (ink + 320.0).max(if ink > 0.0 { 900.0 } else { 0.0 }) as c_int) };
    }

    fn choose(&self, b: &Browser, hand: Hand) {
        self.hand.set(hand);
        for (i, h) in HANDS.iter().enumerate() {
            set_class(self.hands[i], "on", h.0 == hand);
        }
        let draws = matches!(hand, Hand::Pen | Hand::Marker);
        if draws && gtk::is_shown(self.pots) {
            // (It's there already.)
        } else if draws {
            gtk::open_up(self.pots);
        } else {
            show(self.pots, false);
        }
        unsafe {
            gtk_widget_set_can_target(self.wet, (hand != Hand::Type) as c_int);
            gtk_widget_set_cursor_from_name(self.wet, if hand == Hand::Eraser { c"cell".as_ptr() } else { c"crosshair".as_ptr() });
            if hand == Hand::Type {
                gtk_widget_grab_focus(self.view);
            } else {
                gtk_widget_grab_focus(self.hands[1]);
            }
        }
        self.mark(b);
    }

    fn dip(&self, color: u8, nib: usize) {
        self.color.set(color);
        self.nib.set(nib);
        for (i, p) in self.pots_all.iter().enumerate() {
            set_class(*p, "on", i == color as usize);
        }
        for (i, n) in self.nibs.iter().enumerate() {
            set_class(*n, "on", i == nib);
        }
    }

    fn remember(&self) {
        let mut past = self.past.borrow_mut();
        past.push(self.ink.borrow().clone());
        if past.len() > 80 {
            past.remove(0);
        }
        self.future.borrow_mut().clear();
    }

    fn step(&self, b: &mut Browser, back: bool) {
        let (from, to) = if back { (&self.past, &self.future) } else { (&self.future, &self.past) };
        let Some(was) = from.borrow_mut().pop() else { return };
        to.borrow_mut().push(self.ink.replace(was));
        self.inked(b);
    }

    /// What's drawn has changed.
    fn inked(&self, b: &mut Browser) {
        unsafe { gtk_widget_queue_draw(self.dry) };
        self.stretch();
        show(self.hint, false);
        notes::write(b, self.id.get(), None, Some(self.ink.borrow().clone()));
        self.mark(b);
    }

    fn written(&self, b: &mut Browser) {
        if self.filling.get() || self.id.get() == 0 {
            return;
        }
        let text = unsafe {
            let mut t = std::ptr::null_mut();
            g_object_get(gtk_text_view_get_buffer(self.view), c"text".as_ptr(), &mut t as *mut *mut std::ffi::c_char, NONE);
            take_text(t)
        };
        show(self.hint, text.is_empty() && self.ink.borrow().is_empty());
        notes::write(b, self.id.get(), Some(text), None);
    }

    fn rub(&self, x: f64, y: f64) {
        let mut ink = self.ink.borrow_mut();
        if !ink.iter().any(|s| s.is_at(x, y, 7.0)) {
            return;
        }
        if !self.erased.replace(true) {
            drop(ink);
            self.remember();
            ink = self.ink.borrow_mut();
        }
        ink.retain(|s| !s.is_at(x, y, 7.0));
        unsafe { gtk_widget_queue_draw(self.dry) };
    }
}

// ---------------------------------------------------------------- drawing

/// How hard a pen is pressed. (Fingers and mice press alike.)
unsafe fn pressure(g: P) -> f64 {
    let e = gtk_event_controller_get_current_event(g);
    let mut p: c_double = 0.0;
    if !e.is_null() && gdk_event_get_axis(e, 5, &mut p) != 0 && p > 0.0 { p.clamp(0.0, 1.0) } else { 0.5 }
}

unsafe extern "C" fn began(g: P, x: c_double, y: c_double, me: P) {
    let me = &*(me as *const Rc<Notes>);
    gtk_gesture_set_state(g, 1);
    me.from.set((x, y));
    me.erased.set(false);
    if me.hand.get() == Hand::Eraser {
        return me.rub(x, y);
    }
    let tool = if me.hand.get() == Hand::Marker { Tool::Marker } else { Tool::Pen };
    let width = NIBS[me.nib.get()] * if tool == Tool::Marker { MARKER } else { 1.0 };
    me.now.replace(Some(Stroke { tool, color: me.color.get(), width, points: vec![[x, y, pressure(g)]] }));
    gtk_widget_queue_draw(me.wet);
}

unsafe extern "C" fn goes(g: P, dx: c_double, dy: c_double, me: P) {
    let me = &*(me as *const Rc<Notes>);
    let (x, y) = (me.from.get().0 + dx, me.from.get().1 + dy);
    if me.hand.get() == Hand::Eraser {
        return me.rub(x, y);
    }
    if let Some(s) = me.now.borrow_mut().as_mut() {
        s.points.push([x, y, pressure(g)]);
    }
    gtk_widget_queue_draw(me.wet);
}

unsafe extern "C" fn ended(_: P, _: c_double, _: c_double, me: P) {
    let me = (*(me as *const Rc<Notes>)).clone();
    if let Some(mut s) = me.now.take() {
        s.tidy();
        me.remember();
        me.ink.borrow_mut().push(s);
        gtk_widget_queue_draw(me.wet);
    } else if !me.erased.get() {
        return;
    }
    later(move || with(move |b| me.inked(b)));
}

unsafe extern "C" fn draw_dry(_: P, cr: P, _: c_int, _: c_int, me: P) {
    let me = &*(me as *const Rc<Notes>);
    let (mut a, mut top, mut z, mut bottom) = (0.0, 0.0, 0.0, 0.0);
    cairo_clip_extents(cr, &mut a, &mut top, &mut z, &mut bottom);
    let dark = private::is_dark();
    for s in me.ink.borrow().iter() {
        if s.bottom() >= top && s.points.iter().any(|p| p[1] - s.width <= bottom) {
            stroke(cr, s, dark);
        }
    }
}

unsafe extern "C" fn draw_wet(_: P, cr: P, _: c_int, _: c_int, me: P) {
    let me = &*(me as *const Rc<Notes>);
    if let Some(s) = me.now.borrow().as_ref() {
        stroke(cr, s, private::is_dark());
    }
}

/// A line, smooth through the middles of where it went.
unsafe fn stroke(cr: P, s: &Stroke, dark: bool) {
    let hex = u32::from_str_radix(&PALETTE[s.color as usize % PALETTE.len()][dark as usize][1..], 16).unwrap_or(0);
    let part = |n: u32| (hex >> n & 255) as f64 / 255.0;
    cairo_set_source_rgba(cr, part(16), part(8), part(0), if s.tool == Tool::Marker { 0.38 } else { 1.0 });
    cairo_set_line_cap(cr, 1);
    cairo_set_line_join(cr, 1);
    cairo_new_path(cr);
    let p = &s.points;
    let even = s.tool == Tool::Marker || p.iter().all(|q| (q[2] - p[0][2]).abs() < 0.02);
    cairo_set_line_width(cr, s.width_at(p[0][2]));
    cairo_move_to(cr, p[0][0], p[0][1]);
    if p.len() == 1 {
        cairo_line_to(cr, p[0][0], p[0][1] + 0.01);
    }
    let mut at = (p[0][0], p[0][1]);
    for i in 1..p.len() {
        let last = i + 1 == p.len();
        let to = if last { (p[i][0], p[i][1]) } else { ((p[i][0] + p[i + 1][0]) / 2.0, (p[i][1] + p[i + 1][1]) / 2.0) };
        let bend = (p[i][0], p[i][1]);
        // (Cairo's curves have two bends, WebKit's quadratic ones have one.)
        let two = |a: f64, m: f64| a + (m - a) * 2.0 / 3.0;
        cairo_curve_to(cr, two(at.0, bend.0), two(at.1, bend.1), two(to.0, bend.0), two(to.1, bend.1), to.0, to.1);
        at = to;
        if !even {
            cairo_set_line_width(cr, s.width_at(p[i][2]));
            cairo_stroke(cr);
            cairo_move_to(cr, at.0, at.1);
        }
    }
    cairo_stroke(cr);
}

unsafe extern "C" fn drop_me(me: P) {
    drop(Box::from_raw(me as *mut Rc<Notes>));
}
unsafe extern "C" fn drop_me2(me: P, _: P) {
    drop_me(me);
}

unsafe extern "C" fn row_chosen(_: P, r: P, me: P) {
    let me = (*(me as *const Rc<Notes>)).clone();
    let at = gtk_list_box_row_get_index(r);
    later(move || {
        with(move |b| {
            let id = me.said.borrow().get(at as usize).map(|s| s.0);
            if let Some(id) = id {
                me.show(b, id);
            }
        })
    });
}

// ---------------------------------------------------------------- the page

pub fn make(b: &Browser) -> Rc<dyn Page> {
    unsafe {
        let root = column(0);
        let search = gtk_search_entry_new();
        gtk_search_entry_set_placeholder_text(search, c"Search notes".as_ptr());
        gtk_widget_set_valign(search, 3);
        let new = icon_button(icon("list-add", 16), "New Note");
        when_clicked(new, |b| notes::handle(b, "noteAdd", ""));
        let head = private::head(b, "Notes", &[gtk::spring(), new]);

        let list = gtk_list_box_new();
        class(list, "navigation-sidebar notes");
        let held = gtk_scrolled_window_new();
        gtk_scrolled_window_set_policy(held, 2, 1);
        gtk_scrolled_window_set_child(held, water::under_list(list, 10.0).root);
        gtk_widget_set_vexpand(held, 1);
        let side = column(8);
        class(side, "side");
        gtk_widget_set_size_request(side, 230, -1);
        add(side, &[search, held]);

        // ---- the tools
        let back = icon_button(icon("go-previous", 16), "All Notes");
        let hands = HANDS.map(|h| icon_button(gtk::drawn(h.1, 16), h.2));
        let hold = water::marked_row(2, Ink::Raised, 7.0).root;
        class(hold, "hold");
        add(hold, &hands);
        let pots = row(8);
        class(pots, "pots");
        gtk_widget_set_halign(pots, 3);
        gtk_widget_set_valign(pots, 2);
        let pots_all: Vec<P> = (0..COLORS)
            .map(|i| {
                let dot = row(0);
                class(dot, &format!("pot pot{i}"));
                gtk_widget_set_halign(dot, 3);
                gtk_widget_set_valign(dot, 3);
                let w = gtk::button(dot, ["Black", "Blue", "Red", "Green", "Orange", "Purple"][i as usize]);
                class(w, "flat dip");
                w
            })
            .collect();
        let nibs = [4, 7, 11].map(|px| {
            let dot = row(0);
            class(dot, "nib");
            gtk_widget_set_size_request(dot, px, px);
            gtk_widget_set_halign(dot, 3);
            gtk_widget_set_valign(dot, 3);
            let w = gtk::button(dot, match px { 4 => "Fine", 7 => "Medium", _ => "Broad" });
            class(w, "flat dip");
            w
        });
        let colors = row(0);
        add(colors, &pots_all);
        let widths = row(0);
        add(widths, &nibs);
        add(pots, &[colors, widths]);
        let undo = icon_button(icon("edit-undo", 16), "Undo (Ctrl+Z)");
        let redo = icon_button(icon("edit-redo", 16), "Redo (Ctrl+Shift+Z)");
        let pin = icon_button(icon("view-pin", 16), "Pin to the Top");
        let copy = icon_button(icon("edit-copy", 16), "Copy the Text");
        let delete = icon_button(icon("user-trash", 16), "Delete…");
        let tools = row(2);
        add(tools, &[back, hold, gtk::spring(), water::buttons(2, 9.0, &[undo, redo, pin, copy, delete])]);
        class(tools, "tools");

        // ---- the page
        let sheet = gtk_overlay_new();
        gtk_widget_set_halign(sheet, 3);
        gtk_widget_set_vexpand(sheet, 1);
        gtk_widget_set_size_request(sheet, WIDTH as c_int, -1);
        let view = gtk_text_view_new();
        class(view, "paper");
        gtk_text_view_set_wrap_mode(view, 3);
        gtk_text_view_set_left_margin(view, 40);
        gtk_text_view_set_right_margin(view, 40);
        gtk_text_view_set_top_margin(view, 28);
        gtk_text_view_set_bottom_margin(view, 60);
        gtk_text_view_set_pixels_below_lines(view, 4);
        gtk_overlay_set_child(sheet, view);
        let hint = gtk::words("Write something, or take a pen and draw", "dim-label hint");
        gtk_widget_set_halign(hint, START);
        gtk_widget_set_valign(hint, START);
        gtk_widget_set_margin_start(hint, 41);
        gtk_widget_set_margin_top(hint, 28);
        gtk_widget_set_can_target(hint, 0);
        gtk_overlay_add_overlay(sheet, hint);
        let (dry, wet) = (gtk_drawing_area_new(), gtk_drawing_area_new());
        gtk_widget_set_can_target(dry, 0);
        gtk_overlay_add_overlay(sheet, dry);
        gtk_overlay_add_overlay(sheet, wet);
        let scroll = gtk_scrolled_window_new();
        gtk_scrolled_window_set_policy(scroll, 1, 1);
        gtk_scrolled_window_set_child(scroll, sheet);
        gtk_widget_set_vexpand(scroll, 1);
        gtk_widget_set_hexpand(scroll, 1);
        let empty = adw_status_page_new();
        adw_status_page_set_icon_name(empty, c"document-edit-symbolic".as_ptr());
        adw_status_page_set_title(empty, c"No Notes Yet".as_ptr());
        adw_status_page_set_description(empty, c"Write, draw, or both on the same page.".as_ptr());
        let first = gtk::word_button("New Note", "suggested-action pill", |b| notes::handle(b, "noteAdd", ""));
        gtk_widget_set_halign(first, 3);
        adw_status_page_set_child(empty, first);
        gtk_widget_set_vexpand(empty, 1);
        gtk_widget_set_hexpand(empty, 1);
        show(empty, false);
        let desk = column(0);
        // The colours are where the hand is: over the foot of the page.
        let page = gtk_overlay_new();
        gtk_overlay_set_child(page, scroll);
        gtk_overlay_add_overlay(page, pots);
        add(desk, &[tools, page, empty]);
        let both = row(0);
        gtk_widget_set_vexpand(both, 1);
        add(both, &[side, desk]);
        add(root, &[head.root, both]);

        let me = Rc::new(Notes {
            root,
            head,
            side,
            search,
            list,
            said: RefCell::default(),
            rows: RefCell::default(),
            desk,
            empty,
            back,
            tools,
            hands,
            pots,
            pots_all,
            nibs,
            pin,
            copy,
            undo,
            redo,
            scroll,
            sheet,
            view,
            hint,
            dry,
            wet,
            id: Cell::new(0),
            hand: Cell::new(Hand::Type),
            color: Cell::new(0),
            nib: Cell::new(1),
            ink: RefCell::default(),
            now: RefCell::default(),
            from: Cell::default(),
            erased: Cell::new(false),
            past: RefCell::default(),
            future: RefCell::default(),
            filling: Cell::new(false),
            narrow: Cell::new(false),
        });
        let data = || Box::into_raw(Box::new(me.clone())) as P;
        gtk_drawing_area_set_draw_func(dry, draw_dry, data(), Some(drop_me));
        gtk_drawing_area_set_draw_func(wet, draw_wet, data(), Some(drop_me));
        let drag = gtk_gesture_drag_new();
        for (signal, f) in [(c"drag-begin", began as *const ()), (c"drag-update", goes as *const ()), (c"drag-end", ended as *const ())] {
            g_signal_connect_data(drag, signal.as_ptr(), f, data(), drop_me2 as *const () as P, 0);
        }
        gtk_widget_add_controller(wet, drag);
        g_signal_connect_data(list, c"row-activated".as_ptr(), row_chosen as *const (), data(), drop_me2 as *const () as P, 0);

        let m = me.clone();
        when(gtk_text_view_get_buffer(view), "changed", move |b| m.written(b));
        let m = me.clone();
        when(search, "search-changed", move |b| m.fill(b));
        for (i, h) in HANDS.iter().enumerate() {
            let (m, hand) = (me.clone(), h.0);
            when(hands[i], "clicked", move |b| m.choose(b, hand));
        }
        for (i, w) in me.pots_all.iter().enumerate() {
            let m = me.clone();
            when(*w, "clicked", move |_| m.dip(i as u8, m.nib.get()));
        }
        for (i, w) in me.nibs.iter().enumerate() {
            let m = me.clone();
            when(*w, "clicked", move |_| m.dip(m.color.get(), i));
        }
        let m = me.clone();
        when(back, "clicked", move |_| m.arrange(false));
        let m = me.clone();
        when(undo, "clicked", move |b| m.step(b, true));
        let m = me.clone();
        when(redo, "clicked", move |b| m.step(b, false));
        let m = me.clone();
        when_clicked(pin, move |b| {
            let id = m.id.get();
            let on = notes::get(b, id).is_some_and(|n| n.pinned);
            notes::pin(b, id, !on);
        });
        let m = me.clone();
        when_clicked(copy, move |b| notes::handle(b, "noteCopy", &m.id.get().to_string()));
        let m = me.clone();
        when_clicked(delete, move |b| {
            let id = m.id.get();
            let Some(title) = notes::get(b, id).map(|n| n.title()) else { return };
            gtk::confirm(b, &format!("Delete “{title}”?"), "It can’t be brought back.", "Delete", move |b| notes::remove(b, id));
        });
        me.dip(0, 1);
        me.choose(b, Hand::Type);
        me.fill(b);
        Rc::new(me)
    }
}

