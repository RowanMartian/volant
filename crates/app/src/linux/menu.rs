//! Menus, as `shared::menus` has them. A menu pours out of what it was asked
//! of; a drop of water goes along behind the line that's pointed at, or that the
//! arrow keys are on; and lines of lines slide in where the menu is.

use super::ffi::*;
use super::gtk::{self, add, class, icon, label, row, set_class, set_text, show, CENTER, END, START};
use super::ui::SiteIcon;
use super::water::{self, Choice, Ink, Paper, Pool, BANK};
use super::{after, later, theme, with, Browser};
use crate::shared::menus::{Act, Head, Icon, Item, Line, Menu};
use std::cell::{Cell, RefCell};
use std::ffi::{c_double, c_int, c_uint};
use std::rc::Rc;

/// How wide a menu is at least.
const WIDE: c_int = 248;
/// What GTK calls a menu's line, for those who have it read to them.
const MENU_ITEM: c_int = 36;

/// Something the arrow keys stop at.
struct Stop {
    w: P,
    words: String,
    /// Those beside each other have the same.
    line: usize,
}

/// The menu's first lines, or lines of lines.
struct Sheet {
    root: P,
    pool: Rc<Pool>,
    stops: Vec<Stop>,
    /// The one that's marked.
    at: Cell<Option<usize>>,
    /// The sheet it slid in over, and the line there.
    from: Option<(usize, usize)>,
}

struct Open {
    pop: Cell<P>,
    paper: RefCell<Option<Rc<Paper>>>,
    stack: P,
    /// It's over what was pressed.
    up: bool,
    sheets: RefCell<Vec<Sheet>>,
    front: Cell<usize>,
    going: Cell<bool>,
}

thread_local! {
    static OPEN: RefCell<Option<Rc<Open>>> = const { RefCell::new(None) };
    /// The sheets that are out, each over the one before, and what had the keyboard then.
    static OUT: RefCell<Vec<(P, Option<Obj>)>> = const { RefCell::new(Vec::new()) };
}

fn now() -> Option<Rc<Open>> {
    OPEN.with(|o| o.borrow().clone())
}

/// A menu of these alone, some of them apart from the others.
pub fn list(b: &Browser, parent: P, all: Vec<Vec<Item>>) {
    open(b, parent, Menu { head: None, parts: all.into_iter().map(|p| p.into_iter().map(Line::Do).collect()).collect() });
}

/// Closes the menu that's open, and says whether there was one.
pub fn close() -> bool {
    let Some(o) = now() else { return false };
    leave(o.pop.get());
    true
}

/// A press anywhere but on a sheet that's out has it go, as does another window.
/// (GTK would have it gone at once: here it draws back first.)
pub fn install(b: &Browser) {
    unsafe extern "C" fn pressed(g: P, _: c_int, _: c_double, _: c_double, _: P) {
        let Some(pop) = OUT.with(|o| o.borrow().last().map(|o| o.0)) else { return };
        let on = gdk_event_get_surface(gtk_event_controller_get_current_event(g));
        if on != gtk_native_get_surface(pop) {
            gtk_gesture_set_state(g, 1);
            leave(pop);
        }
    }
    unsafe {
        let g = gtk_gesture_click_new();
        gtk_gesture_single_set_button(g, 0);
        gtk_event_controller_set_propagation_phase(g, 1);
        on(g, "pressed", pressed as *const (), 0);
        gtk_widget_add_controller(b.window, g);
    }
    gtk::when_changed(b.window, "is-active", |b| {
        if unsafe { gtk_window_is_active(b.window) } == 0 {
            later(leave_all);
        }
    });
}

/// Every sheet that's out goes.
pub fn leave_all() {
    let all: Vec<P> = OUT.with(|o| o.borrow().iter().map(|o| o.0).collect());
    all.into_iter().rev().for_each(leave);
}

/// The sheet draws back into what it came out of, and is gone. The keyboard goes
/// back to what had it right away.
fn leave(pop: P) {
    let Some((_, before)) = OUT.with(|o| {
        let mut o = o.borrow_mut();
        o.iter().position(|o| o.0 == pop).map(|i| o.remove(i))
    }) else { return };
    OPEN.with(|o| o.borrow_mut().take_if(|o| o.pop.get() == pop));
    unsafe {
        let window = gtk_widget_get_ancestor(pop, gtk_window_get_type());
        let focus = if window.is_null() { NULL } else { gtk_window_get_focus(window) };
        if !focus.is_null() && gtk_widget_is_ancestor(focus, pop) != 0 {
            match before.filter(|w| gtk_widget_get_mapped(w.ptr()) != 0) {
                Some(w) => { gtk_widget_grab_focus(w.ptr()); }
                None => gtk_window_set_focus(window, NULL),
            }
        }
        let secs = Paper::draw_back(gtk_popover_get_child(pop));
        if secs == 0.0 {
            return gtk_popover_popdown(pop);
        }
        gtk_widget_set_can_target(pop, 0);
        set_class(pop, "going", true);
        let pop = Obj::own(g_object_ref(pop));
        after(secs, move || {
            gtk_popover_popdown(pop.ptr());
            set_class(pop.ptr(), "going", false);
            gtk_widget_set_can_target(pop.ptr(), 1);
        });
    }
}

/// A key goes to the sheet that's out first. False if it's not for that.
pub fn takes(key: u32, mods: u32) -> bool {
    let Some(pop) = OUT.with(|o| o.borrow().last().map(|o| o.0)) else { return false };
    let menu = now().is_some_and(|o| o.pop.get() == pop);
    let held = mods & 12 != 0;
    match key {
        0xff09 if menu && !held => key_pressed(0xff54, false),
        0xfe20 if menu && !held => key_pressed(0xff52, false),
        _ if menu && key_pressed(key, held) => true,
        0xff1b => {
            leave(pop);
            true
        }
        _ => {
            if menu && held && !(0xffe1..=0xffee).contains(&key) {
                // One of the window's own, and the menu's done.
                leave(pop);
            }
            false
        }
    }
}

/// Where something is in the window, and whether that's at its foot.
fn place_of(b: &Browser, w: P) -> ([f32; 4], bool) {
    let mut at = [0f32; 4];
    let holder = b.ui.toasts;
    unsafe {
        gtk_widget_compute_bounds(w, holder, &mut at);
        (at, at[1] > gtk_widget_get_height(holder) as f32 * 0.7)
    }
}

/// Makes `pop` one of those that pour: `w` is on its sheet, which is as big as `under`.
pub fn dress(pop: P, w: P, under: P) -> Rc<Paper> {
    unsafe extern "C" fn beside(g: P, _: c_int, x: c_double, y: c_double, paper: P) {
        // There's room round it, which isn't it.
        if !(*(paper as *const Paper)).has(x, y) {
            // (The paper's in the popover's contents.)
            let pop = gtk_widget_get_parent(gtk_widget_get_parent(gtk_event_controller_get_widget(g))) as usize;
            later(move || leave(pop as P));
        }
    }
    let paper = Paper::new();
    add(paper.root, &[w]);
    paper.under(under);
    class(pop, "fluid");
    unsafe {
        unsafe extern "C" fn out(pop: P, _: P) {
            let window = gtk_widget_get_ancestor(pop, gtk_window_get_type());
            let focus = if window.is_null() { NULL } else { gtk_window_get_focus(window) };
            let before = (!focus.is_null() && gtk_widget_is_ancestor(focus, pop) == 0).then(|| Obj::keep(focus));
            OUT.with(|o| {
                let mut o = o.borrow_mut();
                o.retain(|o| o.0 != pop);
                o.push((pop, before));
            });
            // The keyboard is on it from now on.
            gtk_widget_child_focus(pop, 0);
        }
        unsafe extern "C" fn gone(pop: P, _: P) {
            OUT.with(|o| o.borrow_mut().retain(|o| o.0 != pop));
        }
        on(pop, "map", out as *const (), 0);
        on(pop, "unmap", gone as *const (), 0);
        gtk_popover_set_autohide(pop, 0);
        gtk_popover_set_has_arrow(pop, 0);
        gtk_popover_set_child(pop, paper.root);
        let g = gtk_gesture_click_new();
        on(g, "pressed", beside as *const (), Rc::as_ptr(&paper) as u64);
        gtk_widget_add_controller(paper.root, g);
    }
    paper
}

/// Has a sheet pour out from under `from`, or over it if that's at the window's
/// foot, with `w` on it. It's as big as `under`, which is in that.
pub fn pour(b: &Browser, from: P, w: P, under: P) -> (P, Rc<Paper>) {
    unsafe extern "C" fn closed(pop: P, _: P) {
        OPEN.with(|o| o.borrow_mut().take_if(|o| o.pop.get() == pop));
        let pop = Obj::own(g_object_ref(pop));
        after(0.3, move || gtk_widget_unparent(pop.ptr()));
    }
    unsafe {
        // It's the window's, not the button's: it doesn't take after that.
        let (at, up) = place_of(b, from);
        let pop = gtk_popover_new();
        let paper = dress(pop, w, under);
        set_class(pop, "up", up);
        gtk_popover_set_position(pop, if up { 2 } else { 3 });
        gtk_popover_set_pointing_to(pop, &at.map(|n| n.round() as c_int));
        // From the edge of something wide, and the middle of a button.
        let wide = at[2] > 90.0;
        gtk_widget_set_halign(pop, if wide { START } else { CENTER });
        let bank = BANK as c_int;
        gtk_popover_set_offset(pop, if wide { -bank } else { 0 }, if up { bank - 6 } else { 6 - bank });
        gtk_widget_set_parent(pop, b.ui.toasts);
        on(pop, "closed", closed as *const (), 0);
        gtk_popover_popup(pop);
        paper.pour(if wide { 0.0 } else { 0.5 }, f64::from(at[2]).min(150.0), up);
        (pop, paper)
    }
}

/// Opens a menu under `parent`, or over it if that's at the window's foot.
pub fn open(b: &Browser, parent: P, menu: Menu) {
    close();
    unsafe {
        let stack = gtk_stack_new();
        // As big as the biggest sheet, so that only what's drawn changes size.
        gtk_stack_set_transition_type(stack, 6);
        gtk_stack_set_transition_duration(stack, if theme::lively(b) { 260 } else { 0 });
        let keys = gtk_event_controller_key_new();
        gtk_event_controller_set_propagation_phase(keys, 1);
        on(keys, "key-pressed", pressed as *const (), 0);
        gtk_widget_add_controller(stack, keys);
        let o = Rc::new(Open { pop: Cell::new(NULL), paper: RefCell::default(), stack, up: place_of(b, parent).1, sheets: RefCell::default(), front: Cell::new(0), going: Cell::new(false) });
        fill(b, &o, menu.head, menu.parts, None);
        let first = o.sheets.borrow().first().map_or(stack, |s| s.root);
        let (pop, paper) = pour(b, parent, stack, first);
        o.pop.set(pop);
        o.paper.replace(Some(paper));
        OPEN.with(|p| *p.borrow_mut() = Some(o));
    }
}

/// Makes a sheet of these lines. Those of lines of lines are made with it.
fn fill(b: &Browser, o: &Rc<Open>, head: Option<Head>, parts: Vec<Vec<Line>>, from: Option<(usize, usize)>) {
    let me = o.sheets.borrow().len();
    let pool = water::column(0, Ink::Soft(0.09), 10.0);
    class(pool.root, "sheet-of");
    unsafe {
        gtk_widget_set_size_request(pool.root, WIDE, -1);
        gtk_widget_set_valign(pool.root, if o.up { END } else { START });
    }
    o.sheets.borrow_mut().push(Sheet { root: pool.root, pool: pool.clone(), stops: Vec::new(), at: Cell::new(None), from });
    let (mut stops, mut later_on, mut n) = (Vec::new(), Vec::new(), 0);
    if let Some(h) = head {
        add(pool.root, &[head_of(b, h)]);
        n += 1;
    }
    if from.is_some() {
        // The way back, in the place of its name.
        let words = o.sheets.borrow().get(from.map_or(0, |f| f.0)).and_then(|s| s.stops.get(from.map_or(0, |f| f.1))).map(|s| s.words.clone()).unwrap_or_default();
        let w = pressable(&[icon("go-previous", 16), label(&words)], "line back");
        gtk::when(w, "clicked", |_| later(back));
        stop(me, &mut stops, w, &words, 0);
        add(pool.root, &[w]);
    }
    for (i, part) in parts.into_iter().filter(|p| !p.is_empty()).enumerate() {
        for (k, l) in part.into_iter().enumerate() {
            let line = stops.last().map_or(0, |s: &Stop| s.line + 1);
            let w = match l {
                Line::Do(i) => {
                    let w = line_of(i.icon, &i.words, &i.note, i.key, i.ticked);
                    set_class(w, "danger", i.danger);
                    stop(me, &mut stops, w, &i.words, line);
                    does(w, i.act);
                    w
                }
                Line::Row(all) => {
                    let r = row(4);
                    class(r, "tiles");
                    unsafe { gtk_box_set_homogeneous(r, 1) };
                    for i in all {
                        let w = tile(&i);
                        stop(me, &mut stops, w, &i.words, line);
                        does(w, i.act);
                        add(r, &[w]);
                    }
                    r
                }
                Line::Dial { words, icon: i, now, less, back, more } => {
                    let l = plain(i, &words);
                    let turn = row(0);
                    class(turn, "dial");
                    unsafe { gtk_widget_set_valign(turn, CENTER) };
                    let says = gtk::word_button(&now(b), "flat says", |_| {});
                    let less_w = gtk::icon_button(icon("list-remove", 16), "Less");
                    let more_w = gtk::icon_button(icon("list-add", 16), "More");
                    for (w, name, act) in [(less_w, "Less", less), (says, "As it was", back), (more_w, "More", more)] {
                        let now = now.clone();
                        gtk::when_clicked(w, move |b| {
                            act(b);
                            unsafe { gtk_button_set_label(says, c(&now(b)).as_ptr()) };
                            // It gives a little.
                            let on = unsafe { gtk_widget_has_css_class(says, c"one".as_ptr()) } != 0;
                            set_class(says, "one", !on);
                            set_class(says, "two", on);
                        });
                        stop(me, &mut stops, w, name, line);
                        alone(me, w);
                    }
                    alone(me, l);
                    add(turn, &[less_w, says, more_w]);
                    add(l, &[turn]);
                    l
                }
                Line::Pick { words, icon, all, now, set } => {
                    let l = plain(icon, &words);
                    let choice = Choice::new(&all, now, move |b, i| set(b, i));
                    for (w, words) in choice.parts().iter().zip(&all) {
                        stop(me, &mut stops, *w, words, line);
                        alone(me, *w);
                    }
                    alone(me, l);
                    add(l, &[choice.root]);
                    l
                }
                Line::Switch { words, icon: i, on, set } => {
                    let s = water::switch(on);
                    gtk::when_changed(s, "active", move |b| {
                        let on = unsafe { gtk_switch_get_active(s) != 0 };
                        set(b, on);
                    });
                    unsafe {
                        gtk_widget_set_can_focus(s, 0);
                        gtk_widget_set_can_target(s, 0);
                    }
                    let w = pressable(&[icon(i.0, 16), label(&words), s], "line");
                    gtk::when(w, "clicked", move |_| later(move || unsafe { gtk_switch_set_active(s, (gtk_switch_get_active(s) == 0) as c_int) }));
                    stop(me, &mut stops, w, &words, line);
                    w
                }
                Line::More { words, icon: i, note, lines } => {
                    let w = line_of(Some(i), &words, &note, "", None);
                    add(unsafe { gtk_button_get_child(w) }, &[icon("go-next", 14)]);
                    class(w, "more");
                    let place = stops.len();
                    stop(me, &mut stops, w, &words, line);
                    later_on.push((place, w, lines));
                    w
                }
            };
            class(w, &format!("n{}", n.min(11)));
            if k == 0 && (i > 0 || me > 0) {
                class(w, "apart");
            }
            n += 1;
            add(pool.root, &[w]);
        }
    }
    unsafe {
        let motion = gtk_event_controller_motion_new();
        on(motion, "leave", nothing as *const (), me as u64);
        gtk_widget_add_controller(pool.root, motion);
        gtk_stack_add_child(o.stack, pool.root);
    }
    if let Some(s) = o.sheets.borrow_mut().get_mut(me) {
        s.stops = stops;
    }
    for (at, w, lines) in later_on {
        let to = o.sheets.borrow().len();
        fill(b, o, None, vec![lines], Some((me, at)));
        gtk::when(w, "clicked", move |_| later(move || go(to, true)));
    }
}

/// Nothing's pointed at on that sheet.
unsafe extern "C" fn nothing(_: P, sheet: P) {
    if let Some(o) = now() {
        if let Some(s) = o.sheets.borrow().get(sheet as usize) {
            s.mark(None);
        }
    }
}

/// `w` is a line with a few things to press on it, or one of those: what's
/// beside them isn't pressed, so the drop goes when the pointer's there.
fn alone(sheet: usize, w: P) {
    unsafe extern "C" fn over(c: P, _: c_double, _: c_double, sheet: P) {
        nothing(c, sheet);
    }
    unsafe {
        let motion = gtk_event_controller_motion_new();
        if text(g_type_name_from_instance(w)) == "GtkBox" {
            on(motion, "enter", over as *const (), sheet as u64);
        } else {
            on(motion, "leave", nothing as *const (), sheet as u64);
        }
        gtk_widget_add_controller(w, motion);
    }
}

/// The pointer, or the keyboard, stops at `w`.
fn stop(sheet: usize, stops: &mut Vec<Stop>, w: P, words: &str, line: usize) {
    unsafe extern "C" fn over(_: P, _: c_double, _: c_double, at: P) {
        if let Some(o) = now() {
            if let Some(s) = o.sheets.borrow().get(at as usize >> 8) {
                s.mark(Some(at as usize & 0xff));
            }
        }
    }
    unsafe {
        let motion = gtk_event_controller_motion_new();
        on(motion, "enter", over as *const (), (sheet << 8 | stops.len()) as u64);
        gtk_widget_add_controller(w, motion);
    }
    stops.push(Stop { w, words: words.to_string(), line });
}

impl Sheet {
    fn mark(&self, i: Option<usize>) {
        self.at.set(i);
        self.pool.send(i.and_then(|i| self.stops.get(i)).map_or(NULL, |s| s.w));
    }

    /// The keyboard goes there too.
    fn reach(&self, i: usize) {
        self.mark(Some(i));
        if let Some(s) = self.stops.get(i) {
            unsafe { gtk_widget_grab_focus(s.w) };
        }
    }
}

/// What pressing `w` does: once the menu has gone.
fn does(w: P, act: Act) {
    gtk::when(w, "clicked", move |_| {
        let (Some(o), act) = (now(), act.clone()) else { return };
        if o.going.replace(true) {
            return;
        }
        later(move || {
            leave(o.pop.get());
            // Right after, while it's still going.
            after(0.03, move || with(move |b| act(b)));
        });
    });
}

fn go(to: usize, first: bool) {
    let Some(o) = now() else { return };
    let from = o.front.replace(to);
    let sheets = o.sheets.borrow();
    let (Some(s), Some(was)) = (sheets.get(to), sheets.get(from)) else { return };
    unsafe { gtk_stack_set_visible_child(o.stack, s.root) };
    if let Some(p) = o.paper.borrow().as_ref() {
        p.under(s.root);
    }
    if first {
        // Past the way back.
        s.reach(1.min(s.stops.len().saturating_sub(1)));
    } else if let Some((_, at)) = was.from {
        s.reach(at);
    }
}

fn back() {
    let to = now().and_then(|o| o.sheets.borrow().get(o.front.get()).and_then(|s| s.from));
    if let Some((to, _)) = to {
        go(to, false);
    }
}

unsafe extern "C" fn pressed(_: P, key: c_uint, _: c_uint, state: c_uint, _: P) -> c_int {
    key_pressed(gdk_keyval_to_lower(key), state & 12 != 0) as c_int
}

/// A key while a menu's open. False if it's not for the menu.
pub fn key_pressed(key: u32, held: bool) -> bool {
    let Some(o) = now() else { return false };
    let sheets = o.sheets.borrow();
    let Some(s) = sheets.get(o.front.get()) else { return false };
    let (at, n) = (s.at.get(), s.stops.len());
    if held || n == 0 {
        return false;
    }
    let line = |i: usize| s.stops[i].line;
    let last = line(n - 1);
    match key {
        // Up and down, from line to line and round.
        0xff52 | 0xff54 => {
            let to = match (at, key) {
                (None, 0xff54) => 0,
                (None, _) => last,
                (Some(i), 0xff54) => if line(i) == last { 0 } else { line(i) + 1 },
                (Some(i), _) => if line(i) == 0 { last } else { line(i) - 1 },
            };
            if let Some(i) = s.stops.iter().position(|s| s.line == to) {
                s.reach(i);
            }
        }
        0xff50 => s.reach(0),
        0xff57 => s.reach(n - 1),
        // Sideways among those beside each other, into lines of lines and out again.
        0xff51 | 0xff53 => {
            let to = at.and_then(|i| if key == 0xff53 { Some(i + 1) } else { i.checked_sub(1) }.filter(|t| *t < n && line(*t) == line(i)));
            if let Some(to) = to {
                s.reach(to);
            } else if key == 0xff51 && s.from.is_some() {
                later(back);
            } else if let Some(w) = at.map(|i| s.stops[i].w).filter(|w| key == 0xff53 && gtk::has_class(*w, "more")) {
                let w = w as usize;
                later(move || unsafe { gtk_widget_activate(w as P); });
            }
        }
        0xff1b if s.from.is_some() => later(back),
        0xff0d | 0x20 | 0xff8d => {
            let Some(w) = at.map(|i| s.stops[i].w as usize) else { return false };
            later(move || unsafe { gtk_widget_activate(w as P); });
        }
        k => {
            // Its first letter, and again for the next with that.
            let Some(ch) = char::from_u32(k).filter(|c| c.is_alphanumeric()) else { return false };
            let from = at.map_or(0, |i| i + 1);
            let Some(i) = (from..n).chain(0..from).find(|i| s.stops[*i].words.to_lowercase().starts_with(ch)) else { return false };
            s.reach(i);
        }
    }
    true
}

/// Has the first line marked, for a menu the keyboard asked for.
pub fn mark_first() {
    if let Some(o) = now() {
        if let Some(s) = o.sheets.borrow().first() {
            s.reach(0);
        }
    }
}

/// Presses the line that says this (for the smoke test). False if there's none.
pub fn press(words: &str) -> bool {
    let Some(o) = now() else { return false };
    let sheets = o.sheets.borrow();
    let Some(w) = sheets.get(o.front.get()).and_then(|s| s.stops.iter().find(|s| s.words == words)).map(|s| s.w as usize) else { return false };
    later(move || unsafe { gtk_widget_activate(w as P); });
    true
}

/// What the lines in front say, and whether the drop is where it should be (for the smoke test).
pub fn says() -> (Vec<String>, bool) {
    let Some(o) = now() else { return Default::default() };
    let sheets = o.sheets.borrow();
    sheets.get(o.front.get()).map(|s| (s.stops.iter().map(|s| s.words.clone()).collect(), s.at.get().is_none() || s.pool.is_right())).unwrap_or_default()
}

// ---------------------------------------------------------------- what's in them

fn pressable(all: &[P], names: &str) -> P {
    let inner = row(11);
    add(inner, all);
    let w = unsafe { g_object_new(gtk_button_get_type(), c"accessible-role".as_ptr(), MENU_ITEM, NONE) };
    unsafe {
        gtk_button_set_child(w, inner);
        gtk_widget_set_focus_on_click(w, 0);
    }
    class(w, "flat");
    class(w, names);
    w
}

fn line_of(i: Option<Icon>, words: &str, note: &str, key: &str, ticked: Option<bool>) -> P {
    let text = label(words);
    unsafe { gtk_label_set_max_width_chars(text, 34) };
    let mut all: Vec<P> = i.map(|i| icon(i.0, 16)).into_iter().collect();
    all.push(text);
    for (t, name) in [(note, "note"), (key, "keys")] {
        if !t.is_empty() {
            let l = label(t);
            class(l, name);
            unsafe {
                gtk_widget_set_hexpand(l, 0);
                gtk_label_set_max_width_chars(l, 22);
            }
            all.push(l);
        }
    }
    if ticked == Some(true) {
        let t = icon("object-select", 14);
        class(t, "ticked");
        all.push(t);
    }
    let w = pressable(&all, "line");
    set_class(w, "chosen", ticked == Some(true));
    w
}

/// A line that isn't pressed itself.
fn plain(i: Icon, words: &str) -> P {
    let l = row(11);
    class(l, "line plain");
    add(l, &[icon(i.0, 16), label(words)]);
    l
}

fn tile(i: &Item) -> P {
    let col = gtk::column(5);
    let words = label(&i.words);
    unsafe {
        gtk_label_set_xalign(words, 0.5);
        gtk_widget_set_valign(col, CENTER);
    }
    let picture = icon(i.icon.map_or("", |i| i.0), 18);
    add(col, &[picture, words]);
    let w = unsafe { g_object_new(gtk_button_get_type(), c"accessible-role".as_ptr(), MENU_ITEM, NONE) };
    unsafe {
        gtk_button_set_child(w, col);
        gtk_widget_set_focus_on_click(w, 0);
    }
    class(w, "flat tile-of");
    set_class(w, "chosen", i.ticked == Some(true));
    w
}

fn head_of(b: &Browser, h: Head) -> P {
    let r = row(11);
    class(r, "about");
    let mark = if h.url.is_empty() {
        let i = icon(h.icon.map_or("help-about", |i| i.0), 16);
        class(i, "emblem-of");
        i
    } else {
        let s = SiteIcon::new(20);
        s.set(b, &h.url);
        class(s.root, "big");
        s.root
    };
    unsafe { gtk_widget_set_valign(mark, CENTER) };
    let col = gtk::column(0);
    let (title, sub) = (label(&h.title), label(&h.sub));
    class(title, "heading");
    class(sub, "caption dim-label");
    for w in [title, sub] {
        unsafe { gtk_label_set_max_width_chars(w, 30) };
    }
    show(sub, !h.sub.is_empty());
    add(col, &[title, sub]);
    add(r, &[mark, col]);
    set_text(title, &h.title);
    r
}
