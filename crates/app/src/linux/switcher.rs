//! The switcher above the tabs: a button for each space, one for private tabs,
//! and a plus. The one in front has a lighter plate behind it, which slides over
//! to another when that's pressed. A two-finger swipe over the sidebar goes to
//! the one beside it.

use super::ffi::*;
use super::gtk::{self, add, class, icon, icon_button, label, on_press, row, set_class, set_text, show, tip, when, when_clicked, CENTER, START};
use super::{theme, Browser};
use crate::shared::spaces;
use std::cell::{Cell, RefCell};
use std::ffi::{c_double, c_int};
use std::time::Instant;
use volant_core::tabs::{SpaceId, PRIVATE};

/// The room for the places, and between the edge and them.
const ROOM: f64 = super::ui::SIDEBAR_W - 16.0;
const PLUS: f64 = 34.0;
const IN: f64 = 2.0;

/// A place's button.
struct Part {
    id: SpaceId,
    root: P,
    name: P,
    /// Private tabs have a picture for when there's no room for the word, and a dot while there are any.
    icon: Option<(P, P)>,
}

pub struct Switcher {
    /// All of it.
    pub root: P,
    /// The places, and behind them the plate.
    places: P,
    row: P,
    plate: P,
    plus: P,
    field: P,
    parts: RefCell<Vec<Part>>,
    /// What's being named: a new one, or this one again.
    whose: Cell<Option<Option<SpaceId>>>,
    /// Where the plate is and how wide, and where it's going.
    now: Cell<(f64, f64)>,
    to: Cell<(f64, f64)>,
    last: Cell<Option<Instant>>,
}

impl Switcher {
    pub fn new() -> Self {
        unsafe {
            let root = row(4);
            class(root, "switcher");
            let places = gtk_overlay_new();
            gtk_widget_set_hexpand(places, 1);
            let track = row(0);
            class(track, "track");
            let plate = row(0);
            class(plate, "plate");
            gtk_widget_set_halign(plate, START);
            add(track, &[plate]);
            gtk_overlay_set_child(places, track);
            let line = row(0);
            gtk_widget_set_margin_start(line, IN as c_int);
            gtk_overlay_add_overlay(places, line);
            let plus = icon_button(icon("list-add", 16), "New Space");
            class(plus, "plus");
            when_clicked(plus, |b| name(b, None));
            let field = gtk_entry_new();
            gtk_entry_set_placeholder_text(field, c"Name it, such as Work".as_ptr());
            gtk_widget_set_hexpand(field, 1);
            show(field, false);
            when(field, "activate", |_| super::later(|| super::with(finish)));
            // Something else was clicked.
            let focus = gtk_event_controller_focus_new();
            when(focus, "leave", |_| super::later(|| super::with(named)));
            gtk_widget_add_controller(field, focus);
            add(root, &[places, plus, field]);
            Self { root, places, row: line, plate, plus, field, parts: RefCell::default(), whose: Cell::new(None), now: Cell::default(), to: Cell::default(), last: Cell::new(None) }
        }
    }
}

fn make_part(p: &spaces::Place) -> Part {
    let id = p.id;
    let inner = row(5);
    let name = label("");
    let mut all = vec![name];
    unsafe {
        gtk_widget_set_halign(inner, CENTER);
        gtk_widget_set_hexpand(name, 0);
    }
    let icon = (id == PRIVATE).then(|| {
        let (img, dot) = (icon("view-conceal", 14), row(0));
        class(dot, "dot");
        unsafe { gtk_widget_set_valign(dot, CENTER) };
        all.extend([img, dot]);
        (img, dot)
    });
    add(inner, &all);
    let root = gtk::button(inner, &spaces::hint(p));
    class(root, "flat place");
    when_clicked(root, move |b| spaces::go(b, id));
    on_press(root, 3, move |b, _, _| menu(b, id));
    Part { id, root, name, icon }
}

/// Shows the places there are, and which is in front.
pub fn update(b: &Browser) {
    let s = &b.ui.switcher;
    let all = spaces::places(b);
    let mut parts = s.parts.borrow_mut();
    let fresh = !parts.iter().map(|p| p.id).eq(all.iter().map(|p| p.id));
    if fresh {
        for p in parts.drain(..) {
            unsafe { gtk_box_remove(s.row, p.root) };
        }
        *parts = all.iter().map(make_part).collect();
        for p in parts.iter() {
            unsafe { gtk_box_append(s.row, p.root) };
        }
    }
    let more = spaces::can_add(b);
    show(s.plus, more && s.whose.get().is_none());
    let front = all.iter().position(|p| p.id == b.tabs.space()).unwrap_or(0);
    let wide: Vec<f64> = parts
        .iter()
        .zip(&all)
        .map(|(part, p)| {
            set_text(part.name, &p.name);
            show(part.name, true);
            let mut natural = 0;
            unsafe { gtk_widget_measure(part.name, 0, -1, std::ptr::null_mut(), &mut natural, std::ptr::null_mut(), std::ptr::null_mut()) };
            natural as f64 + if p.open { 26.0 } else { 16.0 }
        })
        .collect();
    let room = ROOM - if more { PLUS } else { 0.0 };
    let mut x = IN;
    for (i, ((part, p), (w, whole))) in parts.iter().zip(&all).zip(spaces::fit(&wide, front, room - IN * 2.0, 22.0)).enumerate() {
        // (Whole pixels, that add up.)
        let w = (x + w).round() - x.round();
        unsafe { gtk_widget_set_size_request(part.root, w as c_int, -1) };
        tip(part.root, &spaces::hint(p));
        set_class(part.root, "on", i == front);
        if !whole {
            set_text(part.name, &spaces::initial(&p.name));
        }
        if let Some((img, dot)) = part.icon {
            show(img, !whole);
            show(part.name, whole);
            show(dot, p.open && i != front);
        }
        if i == front {
            slide(b, (x.round() - IN, w), fresh);
        }
        x += w;
    }
}

/// The plate goes there.
fn slide(b: &Browser, to: (f64, f64), at_once: bool) {
    let s = &b.ui.switcher;
    s.to.set(to);
    if at_once || !theme::lively(b) {
        s.now.set(to);
        put(s);
    } else if s.now.get() != to && s.last.get().is_none() {
        s.last.set(Some(Instant::now()));
        unsafe { gtk_widget_add_tick_callback(s.plate, moved, NULL, None) };
    }
}

fn put(s: &Switcher) {
    let (x, w) = s.now.get();
    unsafe {
        gtk_widget_set_margin_start(s.plate, x.round() as c_int);
        gtk_widget_set_size_request(s.plate, w.round() as c_int, -1);
    }
}

unsafe extern "C" fn moved(_: P, _: P, _: P) -> c_int {
    super::try_with(|b| {
        let s = &b.ui.switcher;
        let now = Instant::now();
        let dt = s.last.replace(Some(now)).map_or(0.0, |l| now.duration_since(l).as_secs_f64());
        let ((x, w), (tx, tw)) = (s.now.get(), s.to.get());
        let left = (-18.0 * dt).exp();
        let there = (tx - x).abs() < 0.6 && (tw - w).abs() < 0.6;
        s.now.set(if there { (tx, tw) } else { (tx - (tx - x) * left, tw - (tw - w) * left) });
        put(s);
        if there {
            s.last.set(None);
        }
        !there as c_int
    })
    .unwrap_or(1)
}

fn menu(b: &mut Browser, id: SpaceId) {
    let Some(at) = b.ui.switcher.parts.borrow().iter().find(|p| p.id == id).map(|p| p.root) else { return };
    let items = if id == PRIVATE {
        let mut all = vec![gtk::item("New Private Tab", spaces::private)];
        if b.tabs.list.iter().any(|t| t.space == PRIVATE) {
            all.push(gtk::item("Close Private Tabs", spaces::close_private));
        }
        all
    } else {
        let mut all = vec![gtk::item("Rename…", move |b| name(b, Some(id)))];
        if id != 0 {
            all.push(gtk::item("Delete…", move |b| spaces::ask_remove(b, id)));
        }
        all
    };
    gtk::menu(at, vec![items]);
}

/// Whether it shows every place, and the plate is behind the one in front (for the smoke test).
pub fn is_right(b: &Browser) -> bool {
    let (s, parts) = (&b.ui.switcher, b.ui.switcher.parts.borrow());
    let mut at = [0f32; 4];
    let front = parts.iter().find(|p| p.id == b.tabs.space()).is_some_and(|p| unsafe { gtk_widget_compute_bounds(p.root, s.row, &mut at) } != 0);
    let (x, w) = s.now.get();
    let good = parts.iter().map(|p| p.id).eq(spaces::places(b).iter().map(|p| p.id)) && front && (at[0] as f64 - x).abs() < 1.5 && (at[2] as f64 - w).abs() < 1.5;
    if !good {
        eprintln!("switcher: the one in front is at {at:?}, and the plate at {x} {w}");
    }
    good
}

// ---------------------------------------------------------------- names

/// Asks for a name, right there: for a new space, or this one.
pub fn name(b: &mut Browser, whose: Option<SpaceId>) {
    if whose.is_none() && !spaces::can_add(b) {
        return;
    }
    super::command::close(b);
    super::ui::show_sidebar(b);
    let s = &b.ui.switcher;
    gtk::set_entry(s.field, &whose.and_then(|id| b.spaces.get(id)).map(|s| s.name.clone()).unwrap_or_default());
    s.whose.set(Some(whose));
    show(s.places, false);
    show(s.plus, false);
    show(s.field, true);
    unsafe { gtk_widget_grab_focus(s.field) };
}

pub fn is_naming(b: &Browser) -> bool {
    b.ui.switcher.whose.get().is_some()
}

/// Types into the field (for the smoke test).
pub fn type_name(b: &Browser, name: &str) {
    gtk::set_entry(b.ui.switcher.field, name);
}

/// Something was pressed in the window: a name that isn't finished is dropped, unless it was its field.
pub fn watch(window: P) {
    unsafe extern "C" fn pressed(_: P, _: c_int, x: c_double, y: c_double, window: P) {
        super::try_with(|b| {
            let s = &b.ui.switcher;
            let mut at = [0f32; 4];
            let inside = gtk_widget_compute_bounds(s.field, window, &mut at) != 0 && x >= at[0] as f64 && y >= at[1] as f64 && x < (at[0] + at[2]) as f64 && y < (at[1] + at[3]) as f64;
            if s.whose.get().is_some() && !inside {
                super::later(|| super::with(named));
            }
        });
    }
    unsafe {
        let click = gtk_gesture_click_new();
        gtk_gesture_single_set_button(click, 0);
        gtk_event_controller_set_propagation_phase(click, 1);
        on(click, "pressed", pressed as *const (), window as usize as u64);
        gtk_widget_add_controller(window, click);
    }
}

/// It has a name now.
pub fn finish(b: &mut Browser) {
    let (name, whose) = (gtk::entry_text(b.ui.switcher.field), b.ui.switcher.whose.get());
    named(b);
    match whose {
        _ if name.trim().is_empty() => {}
        Some(None) => spaces::make(b, &name),
        Some(Some(id)) => spaces::rename(b, id, &name),
        None => {}
    }
}

/// The field is done with, however it ended.
pub fn named(b: &mut Browser) {
    let s = &b.ui.switcher;
    if s.whose.take().is_none() {
        return;
    }
    let had = unsafe { gtk_widget_has_focus(gtk_editable_get_delegate(s.field)) != 0 };
    show(s.field, false);
    show(s.places, true);
    if had {
        super::ui::focus_page(b);
    }
    update(b);
}

// ---------------------------------------------------------------- swipes

#[derive(Clone, Copy, Default)]
struct Swipe {
    x: f64,
    y: f64,
    /// It's sideways, once that's clear.
    sideways: Option<bool>,
    last: Option<Instant>,
    done: Option<Instant>,
}

thread_local!(static SWIPE: Cell<Swipe> = Cell::default());

/// Listens for two fingers going sideways over `side`.
pub fn listen(side: P) {
    unsafe {
        let wheel = gtk_event_controller_scroll_new(3);
        // Before the list of tabs, which would scroll.
        gtk_event_controller_set_propagation_phase(wheel, 1);
        on(wheel, "scroll", scrolled as *const (), 0);
        gtk_widget_add_controller(side, wheel);
    }
}

unsafe extern "C" fn scrolled(wheel: P, dx: c_double, dy: c_double, _: P) -> c_int {
    let now = Instant::now();
    let mut s = SWIPE.with(|s| s.get());
    // Fingers were lifted, or it's another wheel's turn.
    if s.last.is_none_or(|l| now.duration_since(l).as_secs_f64() > 0.15) {
        s = Swipe { done: s.done, ..Swipe::default() };
    }
    // A wheel's step counts for as much as a good bit of a touchpad.
    let step = if gtk_event_controller_scroll_get_unit(wheel) == 0 { 50.0 } else { 1.0 };
    s.x += dx * step;
    s.y += dy * step;
    s.last = Some(now);
    if s.sideways.is_none() && s.x.abs() + s.y.abs() > 8.0 {
        s.sideways = Some(s.x.abs() > s.y.abs() * 1.5);
    }
    let ours = s.sideways == Some(true);
    if ours && s.x.abs() > 46.0 && s.done.is_none_or(|d| now.duration_since(d).as_secs_f64() > 0.45) {
        let by = if s.x > 0.0 { 1 } else { -1 };
        s.done = Some(now);
        s.x = 0.0;
        super::later(move || super::with(move |b| spaces::step(b, by)));
    }
    SWIPE.with(|c| c.set(s));
    ours as c_int
}
