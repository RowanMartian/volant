//! Things that flow (`volant_core::water` works out how): the plate behind
//! what's in front in a row or a list, and the knobs of switches. They're drawn
//! by the widget they're in, under what else is in it, on GTK's own frame clock
//! and only while something moves.

use super::ffi::*;
use super::gtk::{self, class};
use super::Browser;
use std::cell::{Cell, RefCell};
use std::ffi::{c_double, c_int, c_uint};
use std::rc::Rc;
use std::time::Instant;
use volant_core::water::{Drop as Water, Outline, Place, Pond};
pub use volant_core::water::BANK;

thread_local!(static LIVELY: Cell<bool> = const { Cell::new(true) });

/// Things move from now on, or they're just there.
pub fn set_lively(on: bool) {
    LIVELY.with(|l| l.set(on));
}

/// Whether they're just there (for the smoke test).
pub fn is_calm() -> bool {
    !LIVELY.with(|l| l.get())
}

/// GTK's way to show something only where another thing isn't.
const INVERTED: c_int = 1;

/// How far something has got from one frame to the next, by when they're on the
/// screen. (Not by when Volant comes to them, which is a little early or late
/// each time: things would go in fits and starts.)
#[derive(Default)]
pub struct Beat(Cell<Option<i64>>);

impl Beat {
    /// The next frame is the first.
    pub fn start(&self) {
        self.0.set(Some(0));
    }

    pub fn stop(&self) {
        self.0.set(None);
    }

    pub fn on(&self) -> bool {
        self.0.get().is_some()
    }

    /// Seconds since the last frame. After one that took long, no more than two are made up for.
    pub fn tick(&self, clock: P) -> f64 {
        let now = unsafe { gdk_frame_clock_get_frame_time(clock) };
        match self.0.replace(Some(now)) {
            Some(last) if last > 0 => ((now - last) as f64 / 1e6).clamp(0.0, 1.0 / 30.0),
            _ => 1.0 / 60.0,
        }
    }
}

/// What a plate is filled with.
#[derive(Clone, Copy, PartialEq)]
pub enum Ink {
    /// Lighter than what it's on.
    Raised,
    /// The colour of the words, that clear.
    Soft(f32),
    /// The desktop's accent, that clear.
    Accent(f32),
}

/// Which of the things in a pool the plate is behind.
#[derive(Clone, Copy, PartialEq)]
enum Behind {
    /// The one marked "on" (of what's in this box).
    Marked(P),
    /// The row that's selected in this list.
    Selected(P),
    /// The one it was last sent to, or none.
    Told(P),
    /// The same, for tabs: once it's there it's one with the tab, wherever that goes.
    Tab(P),
}

/// What the pointer's on.
#[derive(Clone, Copy, PartialEq)]
enum Near {
    Nothing,
    This(P),
    /// The row that's this far down in this list. (It may be another by the time it's drawn.)
    Row(P, f64),
    /// What's at this point of this board. (It may be another by the time it's drawn.)
    On(P, f64, f64),
}

/// A box with a plate in it, under one of the things there.
pub struct Pool {
    pub root: P,
    behind: Cell<Behind>,
    ink: Ink,
    round: f64,
    /// Less than what it's behind by this much, on every side.
    inset: f64,
    drop: RefCell<Water>,
    /// What the pointer's on is lit a little: this goes along, under the plate where they meet.
    hover: RefCell<Water>,
    near: Cell<Near>,
    /// The colour it has now, on its way to the one it should.
    shade: Cell<Color>,
    /// Pulled to the side by a finger.
    pulled: Cell<f64>,
    /// What's in it is all new, and slides in: the plate comes with it, till then.
    tied: Cell<Option<Instant>>,
    /// The tab it has got to.
    rides: Cell<P>,
    last: Beat,
    /// Frames since anything changed.
    quiet: Cell<u8>,
}

const KEY: &std::ffi::CStr = c"volant-water";
const KNOB: &std::ffi::CStr = c"volant-knob";

impl Pool {
    fn new(way: c_int, spacing: c_int, ink: Ink, round: f64, behind: impl FnOnce(P) -> Behind) -> Rc<Self> {
        unsafe extern "C" fn gone(p: P) {
            drop(Rc::from_raw(p as *const Pool));
        }
        let root = unsafe { g_object_new(pool_type(), c"orientation".as_ptr(), way, c"spacing".as_ptr(), spacing, NONE) };
        let pool = Rc::new(Self { root, behind: Cell::new(behind(root)), ink, round, inset: 0.0, drop: RefCell::default(), hover: RefCell::new(Water::light()), near: Cell::new(Near::Nothing), shade: Cell::default(), pulled: Cell::new(0.0), tied: Cell::new(None), rides: Cell::new(NULL), last: Beat::default(), quiet: Cell::new(0) });
        unsafe {
            g_object_set_data_full(root, KEY.as_ptr(), Rc::into_raw(pool.clone()) as P, Some(gone));
            on(root, "map", mapped as *const (), 0);
        }
        pool
    }

    /// The pool `w` is, if it's one.
    fn of(w: P) -> Option<Rc<Pool>> {
        unsafe {
            let p = if w.is_null() { w } else { g_object_get_data(w, KEY.as_ptr()) } as *const Pool;
            if p.is_null() {
                return None;
            }
            Rc::increment_strong_count(p);
            Some(Rc::from_raw(p))
        }
    }

    /// What the plate should be behind, and where that is.
    fn target(&self) -> Option<Place> {
        let w = match self.behind.get() {
            Behind::Marked(inside) => {
                let mut w = unsafe { gtk_widget_get_first_child(inside) };
                while !w.is_null() && unsafe { gtk_widget_get_visible(w) == 0 || gtk_widget_has_css_class(w, c"on".as_ptr()) == 0 } {
                    w = unsafe { gtk_widget_get_next_sibling(w) };
                }
                w
            }
            Behind::Selected(list) => unsafe { gtk_list_box_get_selected_row(list) },
            // It goes to where its tab will be, and once they're both there, where that goes.
            Behind::Tab(w) => {
                let board = super::board::Board::of(unsafe { gtk_widget_get_parent(w) })?;
                return if self.rides.get() == w { board.at(w) } else { board.to(w).filter(|p| p.w > 1.0) };
            }
            Behind::Told(w) => w,
        };
        self.bounds(w)
    }

    /// Where what the pointer's on is.
    fn hovered(&self) -> Option<Place> {
        self.bounds(match self.near.get() {
            Near::Nothing => return None,
            Near::This(w) => w,
            Near::Row(list, y) => unsafe { gtk_list_box_get_row_at_y(list, y as c_int) },
            Near::On(board, x, y) => {
                let board = super::board::Board::of(board)?;
                return board.to(board.over_soon(x, y)?);
            }
        })
    }

    fn point(&self, near: Near) {
        if self.near.replace(near) != near {
            self.stir();
        }
    }

    fn bounds(&self, w: P) -> Option<Place> {
        let mut at = [0f32; 4];
        if w.is_null() || unsafe { gtk_widget_get_visible(w) == 0 || gtk_widget_compute_bounds(w, self.root, &mut at) == 0 } || at[2] < 1.0 {
            return None;
        }
        let [x, y, w, h] = at.map(|n| n as f64);
        let (i, pull) = (self.inset, self.pulled.get());
        // (A finger takes it as far as there's room.)
        let pull = if pull == 0.0 { 0.0 } else { pull.clamp(-x, (unsafe { gtk_widget_get_width(self.root) } as f64 - w - x).max(-x)) };
        Some(Place::new(x + i + pull, y + i, w - i * 2.0, h - i * 2.0))
    }

    /// Something may have changed: it flows to where it belongs now.
    pub fn stir(&self) {
        self.quiet.set(0);
        if !self.last.on() && unsafe { gtk_widget_get_mapped(self.root) } != 0 {
            self.last.start();
            unsafe { gtk_widget_add_tick_callback(self.root, flowed, NULL, None) };
        }
    }

    /// Everything in it was swapped for something else, which slides in: the plate
    /// that was there has gone, and one comes in with the row it's behind.
    pub fn come(&self) {
        self.drop.replace(Water::default());
        self.tied.set(Some(Instant::now()));
        self.stir();
    }

    /// It goes behind `w`, or away if that's null.
    pub fn send(&self, w: P) {
        if self.behind.replace(Behind::Told(w)) != Behind::Told(w) {
            self.stir();
        }
    }

    /// It goes behind that tab.
    pub fn send_to_tab(&self, w: P) {
        if self.behind.replace(Behind::Tab(w)) != Behind::Tab(w) {
            self.rides.set(NULL);
            self.stir();
        }
    }

    /// The pointer's there on that board, or nowhere on it.
    pub fn point_on(&self, board: P, at: Option<(f64, f64)>) {
        self.point(at.map_or(Near::Nothing, |(x, y)| Near::On(board, x, y)));
    }

    /// A finger has it, this far to the side of where it belongs.
    pub fn pull(&self, by: f64) {
        if self.pulled.replace(by) != by {
            self.stir();
        }
    }

    /// Whether it's behind what it should be, and still (for the smoke test).
    pub fn is_right(&self) -> bool {
        let (d, to) = (self.drop.borrow(), self.target());
        let near = |a: f64, b: f64| (a - b).abs() < 1.5;
        let good = !self.last.on() && to.is_some_and(|t| near(t.x, d.at().x) && near(t.y, d.at().y) && near(t.w, d.at().w) && near(t.h, d.at().h)) && d.seen() == 1.0;
        if !good {
            eprintln!("water: it's at {:?}, for {to:?}, {} seen, {}", d.at(), d.seen(), if self.last.on() { "going" } else { "still" });
        }
        good
    }

    /// One frame. False if there's no need for another.
    fn flow(&self, clock: P) -> bool {
        let dt = self.last.tick(clock);
        let mut d = self.drop.borrow_mut();
        let tab = if let Behind::Tab(w) = self.behind.get() { w } else { NULL };
        let tied = self.tied.get().is_some_and(|t| t.elapsed().as_secs_f64() < 0.26);
        let rides = !tab.is_null() && self.rides.get() == tab;
        match self.target() {
            Some(to) if tied || rides => d.carry(to),
            Some(to) => d.flow(to),
            None => d.dry(),
        }
        if !LIVELY.with(|l| l.get()) {
            d.settle();
        }
        let mut h = self.hover.borrow_mut();
        match self.hovered() {
            Some(to) => h.flow(to),
            None => h.dry(),
        }
        if !LIVELY.with(|l| l.get()) {
            h.settle();
        }
        let moves = d.step(dt);
        // (The place it's in is where its tab is, too?)
        let there = || super::board::Board::of(unsafe { gtk_widget_get_parent(tab) }).and_then(|b| b.at(tab)).is_some_and(|p| p == d.at());
        if !moves && !d.is_dry() && !tab.is_null() && there() {
            self.rides.set(tab);
        }
        if moves | h.step(dt) | tied {
            self.quiet.set(0);
        } else {
            // (Where things are is only known a frame after they were changed.)
            self.quiet.set(self.quiet.get() + 1);
        }
        unsafe { gtk_widget_queue_draw(self.root) };
        let more = self.quiet.get() < 4 && unsafe { gtk_widget_get_mapped(self.root) } != 0;
        if !more {
            self.last.stop();
        }
        more
    }

    /// The colour for this frame: private tabs have another look, and it goes over to that.
    fn blend(&self, to: Color) -> Color {
        let was = self.shade.get();
        if !self.last.on() || was.a == 0.0 || !LIVELY.with(|l| l.get()) {
            self.shade.set(to);
            return to;
        }
        let mix = |a: f32, b: f32| if (b - a).abs() < 0.004 { b } else { a + (b - a) * 0.3 };
        let now = Color { r: mix(was.r, to.r), g: mix(was.g, to.g), b: mix(was.b, to.b), a: mix(was.a, to.a) };
        self.shade.set(now);
        now
    }

    fn draw(&self, snapshot: P) {
        let mut d = self.drop.borrow_mut();
        if !self.last.on() {
            // Nothing's moving, but there may be another size to things.
            match self.target() {
                Some(to) if to != d.at() || d.is_dry() => d.put(to),
                None if !d.is_dry() => *d = Water::default(),
                _ => {}
            }
        }
        // One with its tab: that has its place for this frame only now.
        if let Behind::Tab(w) = self.behind.get() {
            if !w.is_null() && self.rides.get() == w {
                self.target().into_iter().for_each(|to| d.carry(to));
            }
        }
        let h = self.hover.borrow();
        let (a, b, there) = (h.at(), d.at(), d.seen() > 0.5);
        // (Right behind the plate there's nothing to see of it.)
        if h.seen() > 0.01 && !(there && a == b && h.is_plain() && d.is_plain()) {
            let mut color = Color::default();
            unsafe { gtk_widget_get_color(self.root, &mut color) };
            color.a *= 0.06 * h.seen() as f32;
            // Where the plate is, it isn't: what's half clear would be darker there.
            let far = 24.0;
            let meet = there && a.x < b.x + b.w + far && b.x < a.x + a.w + far && a.y < b.y + b.h + far && b.y < a.y + a.h + far;
            unsafe {
                if meet {
                    gtk_snapshot_push_mask(snapshot, INVERTED);
                    fill(snapshot, &d, self.round, Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 });
                    gtk_snapshot_pop(snapshot);
                }
                fill(snapshot, &h, self.round, color);
                if meet {
                    gtk_snapshot_pop(snapshot);
                }
            }
        }
        if d.seen() < 0.01 {
            return;
        }
        let mut color = Color::default();
        unsafe {
            match self.ink {
                Ink::Raised => {
                    gtk_style_context_lookup_color(gtk_widget_get_style_context(self.root), c"raised".as_ptr(), &mut color);
                }
                Ink::Soft(a) => {
                    gtk_widget_get_color(self.root, &mut color);
                    color.a *= a;
                }
                Ink::Accent(a) => {
                    gtk_style_context_lookup_color(gtk_widget_get_style_context(self.root), c"accent_bg_color".as_ptr(), &mut color);
                    color.a *= a;
                }
            }
        }
        let color = self.blend(color);
        fill(snapshot, &d, self.round, Color { a: color.a * d.seen() as f32, ..color });
    }
}

/// Fills a drop.
fn fill(snapshot: P, d: &Water, round: f64, color: Color) {
    if let Some((at, round)) = d.as_box(round) {
        return pill(snapshot, at, round, color);
    }
    fill_line(snapshot, d.outline(round), color);
}

fn fill_line(snapshot: P, line: Outline, color: Color) {
    let p = line.map(|p| p.map(|n| n as f32));
    unsafe {
        let b = gsk_path_builder_new();
        gsk_path_builder_move_to(b, p[0][0], p[0][1]);
        for q in p[1..].chunks(3) {
            gsk_path_builder_cubic_to(b, q[0][0], q[0][1], q[1][0], q[1][1], q[2][0], q[2][1]);
        }
        gsk_path_builder_close(b);
        let path = gsk_path_builder_free_to_path(b);
        gtk_snapshot_append_fill(snapshot, path, 0, &color);
        gsk_path_unref(path);
    }
}

fn pill(snapshot: P, at: Place, round: f64, color: Color) {
    let bounds = [at.x, at.y, at.w, at.h].map(|n| n as f32);
    let r = round.min(at.w / 2.0).min(at.h / 2.0).max(0.0) as f32;
    let shape = RoundedRect { bounds, corner: [[r, r]; 4] };
    unsafe {
        gtk_snapshot_push_rounded_clip(snapshot, &shape);
        gtk_snapshot_append_color(snapshot, &color, &bounds);
        gtk_snapshot_pop(snapshot);
    }
}

/// What a menu is written on. It pours out of what was pressed, and flows to the
/// size of what's on it. (There's room round it, [`BANK`], for how far it goes over.)
pub struct Paper {
    pub root: P,
    /// It's as big as this.
    under: Cell<P>,
    /// Where it will come out, once its size is known: how far to the right, how
    /// wide, and whether it's at the foot.
    from: Cell<Option<(f64, f64, bool)>>,
    pond: RefCell<Pond>,
    last: Beat,
    quiet: Cell<u8>,
    /// Where it came out: how far to the right, and whether it's at the foot.
    out: Cell<(f64, bool)>,
    /// A menu's: what it looked like last, for when it goes.
    kept: RefCell<Option<Node>>,
    /// Its popover, and where that was over the window's surface. (It says
    /// nothing of that any more when it has gone.)
    pop: Cell<P>,
    was: Cell<[f64; 2]>,
    /// Its picture, lying under it while it's still: there's nothing to wait for when it goes.
    lies: Cell<P>,
    /// When it was last set going.
    stirred: Cell<Option<Instant>>,
}

/// Something drawn.
struct Node(P);

impl std::ops::Drop for Node {
    fn drop(&mut self) {
        unsafe { gsk_render_node_unref(self.0) };
    }
}

/// A menu that has gone, drawing back into what it came out of. It's only a
/// picture of it: nothing waits for it, and nothing can be pressed on it.
/// Until the menu goes it lies right under that, unseen.
struct Sinking {
    node: RefCell<Node>,
    /// Where it was, over the window, and what it goes to there.
    at: [f32; 2],
    to: [f32; 2],
    since: Cell<Option<Instant>>,
}

/// How long that takes.
const SINKS: f64 = 0.15;
const SINKING: &std::ffi::CStr = c"volant-sinking";

thread_local!(static STAGE: Cell<P> = const { Cell::new(NULL) });

/// What's over everything in the window: menus sink there.
pub fn set_stage(overlay: P) {
    STAGE.with(|s| s.set(overlay));
}

/// Takes a picture of a menu away, once GTK's done with what it's at.
fn off_stage(w: P) {
    let w = w as usize;
    super::later(move || unsafe { gtk_overlay_remove_overlay(STAGE.with(|s| s.get()), w as P) });
}

impl Sinking {
    fn of<'a>(w: P) -> Option<&'a Self> {
        if w.is_null() {
            return None;
        }
        unsafe { (g_object_get_data(w, SINKING.as_ptr()) as *const Self).as_ref() }
    }

    fn draw(&self, snapshot: P) {
        let p = self.since.get().map_or(0.0, |s| (s.elapsed().as_secs_f64() / SINKS).min(1.0));
        let k = p * p * (3.0 - 2.0 * p);
        unsafe {
            gtk_snapshot_push_opacity(snapshot, 1.0 - k);
            gtk_snapshot_translate(snapshot, &self.to);
            gtk_snapshot_scale(snapshot, 1.0 - 0.07 * k as f32, 1.0 - 0.16 * k as f32);
            gtk_snapshot_translate(snapshot, &[self.at[0] - self.to[0], self.at[1] - self.to[1]]);
            gtk_snapshot_append_node(snapshot, self.node.borrow().0);
            gtk_snapshot_pop(snapshot);
        }
    }
}

const PAPER: &std::ffi::CStr = c"volant-paper";
const PAPER_ROUND: f64 = 17.0;

impl Paper {
    pub fn new() -> Rc<Self> {
        unsafe extern "C" fn gone(p: P) {
            drop(Rc::from_raw(p as *const Paper));
        }
        unsafe {
            let root = g_object_new(pool_type(), c"orientation".as_ptr(), 1 as c_int, NONE);
            class(root, "bank");
            let me = Rc::new(Self { root, under: Cell::new(NULL), from: Cell::new(None), pond: RefCell::default(), last: Beat::default(), quiet: Cell::new(0), out: Cell::default(), kept: RefCell::default(), pop: Cell::new(NULL), was: Cell::default(), lies: Cell::new(NULL), stirred: Cell::new(None) });
            g_object_set_data_full(root, PAPER.as_ptr(), Rc::into_raw(me.clone()) as P, Some(gone));
            me
        }
    }

    fn of(w: P) -> Option<Rc<Self>> {
        unsafe {
            let p = g_object_get_data(w, PAPER.as_ptr()) as *const Paper;
            if p.is_null() {
                return None;
            }
            Rc::increment_strong_count(p);
            Some(Rc::from_raw(p))
        }
    }

    fn target(&self) -> Option<Place> {
        let mut at = [0f32; 4];
        let w = self.under.get();
        if w.is_null() || unsafe { gtk_widget_compute_bounds(w, self.root, &mut at) == 0 } || at[2] < 1.0 {
            return None;
        }
        // (What's on it may be sliding in from the side. The paper isn't.)
        let wide = unsafe { gtk_widget_get_width(self.root) };
        Some(Place::new(0.0, at[1] as f64, wide as f64, at[3] as f64))
    }

    /// It's under `w` from now on, and flows to its size.
    pub fn under(&self, w: P) {
        self.under.set(w);
        self.stir();
    }

    fn stir(&self) {
        self.quiet.set(0);
        self.stirred.set(Some(Instant::now()));
        self.lift();
        if !self.last.on() {
            self.last.start();
            unsafe { gtk_widget_add_tick_callback(self.root, flowed, NULL, None) };
        }
    }

    /// It comes out of a place `w` wide at its edge: 0 is on the left, 0.5 in the middle and 1 on the right.
    pub fn pour(&self, side: f64, w: f64, up: bool) {
        self.from.set(Some((side, w, up)));
        self.out.set((side, up));
        self.stir();
    }

    /// It's in the popover `pop`: when that goes, it's seen drawing back.
    pub fn sinks(&self, pop: P) {
        unsafe extern "C" fn closed(pop: P, paper: P) {
            if let Some(p) = Paper::of(paper) {
                p.sink(pop);
            }
        }
        self.pop.set(pop);
        on(pop, "closed", closed as *const (), self.root as u64);
    }

    /// It's gone.
    fn sink(&self, pop: P) {
        unsafe extern "C" fn frame(w: P, _: P, _: P) -> c_int {
            let on = Sinking::of(w).and_then(|s| s.since.get()).is_some_and(|s| s.elapsed().as_secs_f64() < SINKS);
            if on {
                gtk_widget_queue_draw(w);
            } else {
                off_stage(w);
            }
            on as c_int
        }
        if is_calm() {
            return self.lift();
        }
        if self.lies.get().is_null() {
            self.lay(pop);
        }
        let w = self.lies.replace(NULL);
        if let Some(s) = Sinking::of(w) {
            if let Some(node) = self.kept.take() {
                s.node.replace(node);
            }
            s.since.set(Some(Instant::now()));
            unsafe { gtk_widget_add_tick_callback(w, frame, NULL, None) };
        }
    }

    /// Takes away the picture that lies under it, as it's on the move.
    fn lift(&self) {
        let w = self.lies.replace(NULL);
        if !w.is_null() {
            off_stage(w);
        }
    }

    /// Lays its picture under it.
    fn lay(&self, pop: P) {
        unsafe extern "C" fn gone(s: P) {
            drop(Box::from_raw(s as *mut Sinking));
        }
        let stage = STAGE.with(|s| s.get());
        let Some(node) = self.kept.take().filter(|_| !stage.is_null()) else { return };
        if let Some(s) = Sinking::of(self.lies.get()) {
            s.node.replace(node);
            return unsafe { gtk_widget_queue_draw(self.lies.get()) };
        }
        unsafe {
            // Where this is on the popover, and the stage on the window.
            let window = gtk_widget_get_ancestor(stage, gtk_window_get_type());
            let (mut a, mut b) = (0.0, 0.0);
            let (mut mine, mut under) = ([0f32; 4], [0f32; 4]);
            if window.is_null() || gtk_widget_compute_bounds(self.root, pop, &mut mine) == 0 || gtk_widget_compute_bounds(stage, window, &mut under) == 0 {
                return;
            }
            gtk_native_get_surface_transform(window, &mut a, &mut b);
            let was = self.was.get();
            // (What it draws starts within the room round it.)
            let x = (was[0] - a + BANK) as f32 + mine[0] - under[0];
            let y = (was[1] - b + BANK) as f32 + mine[1] - under[1];
            let (p, (side, up)) = (self.pond.borrow().at(), self.out.get());
            let to = [x + (p.x + p.w * side) as f32, y + (p.y + if up { p.h } else { 0.0 }) as f32];
            let w = g_object_new(pool_type(), NONE);
            gtk_widget_set_can_target(w, 0);
            g_object_set_data_full(w, SINKING.as_ptr(), Box::into_raw(Box::new(Sinking { node: RefCell::new(node), at: [x, y], to, since: Cell::new(None) })) as P, Some(gone));
            gtk_overlay_add_overlay(stage, w);
            self.lies.set(w);
        }
    }

    /// Whether that's on it (from the corner of [`Paper::root`]).
    pub fn has(&self, x: f64, y: f64) -> bool {
        let p = self.pond.borrow().at();
        (p.x..p.x + p.w).contains(&x) && (p.y..p.y + p.h).contains(&y)
    }

    fn flow(&self, clock: P) -> bool {
        let dt = self.last.tick(clock);
        let mut p = self.pond.borrow_mut();
        if let Some(to) = self.target().filter(|t| t.h > 24.0) {
            if let Some((side, w, up)) = self.from.take() {
                let x = to.x + ((to.w - w) * side).max(0.0);
                p.put(Place::new(x, if up { to.y + to.h - 12.0 } else { to.y }, w.min(to.w), 12.0));
            }
            p.flow(to);
        }
        if !LIVELY.with(|l| l.get()) {
            p.settle();
        }
        self.quiet.set(if p.step(dt) || self.from.get().is_some() { 0 } else { self.quiet.get() + 1 });
        let at = p.at();
        drop(p);
        unsafe { gtk_widget_queue_draw(self.root) };
        let more = self.quiet.get() < 4 && unsafe { gtk_widget_get_mapped(self.root) } != 0;
        if !more {
            self.last.stop();
        }
        // Its picture is there as soon as it's as good as still, and as it is once it is.
        let pop = self.pop.get();
        // (Where it's going is only known once what's on it has its place.)
        let near = || self.stirred.get().is_none_or(|s| s.elapsed().as_secs_f64() > 0.12) && self.target().is_some_and(|t| [t.x - at.x, t.y - at.y, t.x + t.w - at.x - at.w, t.y + t.h - at.y - at.h].iter().all(|d| d.abs() < 2.0));
        if !pop.is_null() && !is_calm() && unsafe { gtk_widget_get_mapped(self.root) } != 0 {
            match (self.lies.get().is_null(), near()) {
                (true, true) => self.lay(pop),
                (false, true) if !more => self.lay(pop),
                (false, false) => self.lift(),
                _ => {}
            }
        }
        more
    }

    /// Draws it, and leaves what comes next cut to it.
    fn draw(&self, snapshot: P) {
        let pond = self.pond.borrow();
        let at = pond.at();
        if !self.last.on() && self.target().is_some_and(|t| (t.w - at.w).abs() + (t.h - at.h).abs() + (t.x - at.x).abs() + (t.y - at.y).abs() > 0.5) {
            // There's more in it, or less.
            self.stir();
        }
        let mut color = Color::default();
        unsafe {
            gtk_style_context_lookup_color(gtk_widget_get_style_context(self.root), c"sheet".as_ptr(), &mut color);
            if self.from.get().is_none() {
                fill_line(snapshot, pond.outline(PAPER_ROUND), color);
            }
            let r = PAPER_ROUND.min(at.w / 2.0).min(at.h / 2.0) as f32;
            gtk_snapshot_push_rounded_clip(snapshot, &RoundedRect { bounds: [at.x, at.y, at.w, at.h].map(|n| n as f32), corner: [[r, r]; 4] });
        }
    }
}

unsafe extern "C" fn mapped(root: P, _: P) {
    if let Some(p) = Pool::of(root) {
        p.stir();
    }
}

unsafe extern "C" fn flowed(root: P, clock: P, _: P) -> c_int {
    (Pool::of(root).is_some_and(|p| p.flow(clock)) || Paper::of(root).is_some_and(|p| p.flow(clock))) as c_int
}

/// Something in `parent` was marked, or isn't any more: a pool there takes note.
pub fn marked(w: P) {
    let mut parent = unsafe { gtk_widget_get_parent(w) };
    for _ in 0..2 {
        if let Some(p) = Pool::of(parent) {
            return p.stir();
        }
        if !parent.is_null() {
            parent = unsafe { gtk_widget_get_parent(parent) };
        }
    }
}

/// A row of things, with a plate behind the one that's marked "on".
pub fn marked_row(spacing: c_int, ink: Ink, round: f64) -> Rc<Pool> {
    Pool::new(0, spacing, ink, round, Behind::Marked)
}

/// The same, one under another.
pub fn marked_column(spacing: c_int, ink: Ink, round: f64) -> Rc<Pool> {
    Pool::new(1, spacing, ink, round, Behind::Marked)
}

/// A column that tabs are on, with a plate that goes behind the one it's sent to.
pub fn told_column(spacing: c_int, ink: Ink, round: f64) -> Rc<Pool> {
    Pool::new(1, spacing, ink, round, |_| Behind::Tab(NULL))
}

/// A column with a plate that goes where it's sent.
pub fn column(spacing: c_int, ink: Ink, round: f64) -> Rc<Pool> {
    Pool::new(1, spacing, ink, round, |_| Behind::Told(NULL))
}

/// Has the lighter plate go along with the pointer, over these buttons of the pool's.
/// (They stay as long as it does.)
pub fn follow(pool: &Rc<Pool>, all: &[P]) {
    unsafe extern "C" fn over(c: P, _: c_double, _: c_double, pool: P) {
        if let Some(p) = Pool::of(pool) {
            p.point(Near::This(gtk_event_controller_get_widget(c)));
        }
    }
    unsafe extern "C" fn left(_: P, pool: P) {
        if let Some(p) = Pool::of(pool) {
            p.point(Near::Nothing);
        }
    }
    class(pool.root, "flows");
    for w in all {
        unsafe {
            let m = gtk_event_controller_motion_new();
            on(m, "enter", over as *const (), pool.root as usize as u64);
            on(m, "leave", left as *const (), pool.root as usize as u64);
            gtk_widget_add_controller(*w, m);
        }
    }
}

/// A row of buttons the lighter plate goes along.
pub fn buttons(spacing: c_int, round: f64, all: &[P]) -> P {
    let pool = Pool::new(0, spacing, Ink::Soft(0.1), round, |_| Behind::Told(NULL));
    gtk::add(pool.root, all);
    follow(&pool, all);
    pool.root
}

/// Puts `list` in a pool, with the plate behind the row that's selected. (Its
/// rows are rounded in the theme; the selected one's own fill should be none.)
pub fn under_list(list: P, round: f64) -> Rc<Pool> {
    unsafe extern "C" fn chosen(_: P, _: P, pool: P) {
        if let Some(p) = Pool::of(pool) {
            p.stir();
        }
    }
    let pool = Pool::new(1, 0, Ink::Soft(0.1), round, |_| Behind::Selected(list));
    unsafe {
        class(list, "wet");
        gtk_widget_set_vexpand(list, 1);
        gtk_box_append(pool.root, list);
    }
    on(list, "row-selected", chosen as *const (), pool.root as usize as u64);
    unsafe extern "C" fn over(c: P, _: c_double, y: c_double, pool: P) {
        if let Some(p) = Pool::of(pool) {
            p.point(Near::Row(gtk_event_controller_get_widget(c), y));
        }
    }
    unsafe extern "C" fn left(_: P, pool: P) {
        if let Some(p) = Pool::of(pool) {
            p.point(Near::Nothing);
        }
    }
    unsafe {
        let m = gtk_event_controller_motion_new();
        on(m, "enter", over as *const (), pool.root as usize as u64);
        on(m, "motion", over as *const (), pool.root as usize as u64);
        on(m, "leave", left as *const (), pool.root as usize as u64);
        gtk_widget_add_controller(list, m);
    }
    pool
}

/// A few choices beside each other, with the plate behind the one that's made.
pub struct Choice {
    pub root: P,
    parts: Vec<P>,
    now: Cell<usize>,
}

impl Choice {
    /// `f` gets the place of the one that was pressed, if it wasn't it already.
    pub fn new(words: &[&str], now: usize, f: impl Fn(&mut Browser, usize) + 'static) -> Rc<Self> {
        let pool = marked_row(2, Ink::Raised, 7.0);
        class(pool.root, "hold");
        unsafe { gtk_widget_set_valign(pool.root, gtk::CENTER) };
        let f = Rc::new(f);
        let parts: Vec<P> = words.iter().map(|w| gtk::word_button(w, "flat", |_| {})).collect();
        gtk::add(pool.root, &parts);
        let me = Rc::new(Self { root: pool.root, parts, now: Cell::new(usize::MAX) });
        for (i, w) in me.parts.iter().enumerate() {
            let (f, me) = (f.clone(), Rc::downgrade(&me));
            gtk::when_clicked(*w, move |b| {
                if me.upgrade().is_some_and(|me| me.set(i)) {
                    f(b, i);
                }
            });
        }
        me.set(now);
        // It's there as long as its buttons are.
        let keep = Box::into_raw(Box::new(me.clone())) as P;
        unsafe extern "C" fn gone(p: P) {
            drop(Box::from_raw(p as *mut Rc<Choice>));
        }
        unsafe { g_object_set_data_full(me.root, c"volant-choice".as_ptr(), keep, Some(gone)) };
        me
    }

    /// Its buttons.
    pub fn parts(&self) -> &[P] {
        &self.parts
    }

    pub fn now(&self) -> usize {
        self.now.get()
    }

    /// That's the one now. False if it was already.
    pub fn set(&self, i: usize) -> bool {
        if self.now.replace(i) == i {
            return false;
        }
        for (n, w) in self.parts.iter().enumerate() {
            gtk::set_class(*w, "on", n == i);
        }
        true
    }
}

// ---------------------------------------------------------------- switches

/// GNOME's switch, with water in it: the knob is a drop, and behind it the
/// switch fills up. All that it does and says is GNOME's own.
struct Knob {
    root: P,
    drop: RefCell<Water>,
    pressed: Cell<bool>,
    last: Beat,
    quiet: Cell<u8>,
}

impl Knob {
    fn of(w: P) -> Option<Rc<Knob>> {
        unsafe {
            let p = g_object_get_data(w, KNOB.as_ptr()) as *const Knob;
            if p.is_null() {
                return None;
            }
            Rc::increment_strong_count(p);
            Some(Rc::from_raw(p))
        }
    }

    /// Where GNOME has its knob, which it moves there (or a finger does). Held down, it's wider.
    fn target(&self) -> Option<Place> {
        let mut at = [0f32; 4];
        unsafe {
            let (mut w, mut slider) = (gtk_widget_get_first_child(self.root), NULL);
            while !w.is_null() {
                slider = w;
                w = gtk_widget_get_next_sibling(w);
            }
            if slider.is_null() || gtk_widget_compute_bounds(slider, self.root, &mut at) == 0 || at[2] < 1.0 {
                return None;
            }
            let whole = gtk_widget_get_width(self.root) as f64;
            let [x, y, w, h] = at.map(|n| n as f64);
            let more = if self.pressed.get() { 5.0 } else { 0.0 };
            let x = if x + w / 2.0 > whole / 2.0 { x - more } else { x };
            Some(Place::new(x, y, w + more, h))
        }
    }

    fn stir(&self) {
        self.quiet.set(0);
        if !self.last.on() && unsafe { gtk_widget_get_mapped(self.root) } != 0 {
            self.last.start();
            unsafe { gtk_widget_add_tick_callback(self.root, knob_moved, NULL, None) };
        }
    }

    fn flow(&self, clock: P) -> bool {
        let dt = self.last.tick(clock);
        let mut d = self.drop.borrow_mut();
        if let Some(to) = self.target() {
            d.flow(to);
        }
        if !LIVELY.with(|l| l.get()) {
            d.settle();
        }
        self.quiet.set(if d.step(dt) { 0 } else { self.quiet.get() + 1 });
        unsafe { gtk_widget_queue_draw(self.root) };
        let more = self.quiet.get() < 12 && unsafe { gtk_widget_get_mapped(self.root) } != 0;
        if !more {
            self.last.stop();
        }
        more
    }

    fn draw(&self, snapshot: P) {
        let mut d = self.drop.borrow_mut();
        let Some(to) = self.target() else { return };
        if !self.last.on() && (to != d.at() || d.is_dry()) {
            d.put(to);
        }
        let (mut ink, mut accent) = (Color::default(), Color::default());
        let (w, h) = unsafe {
            gtk_widget_get_color(self.root, &mut ink);
            gtk_style_context_lookup_color(gtk_widget_get_style_context(self.root), c"accent_bg_color".as_ptr(), &mut accent);
            (gtk_widget_get_width(self.root) as f64, gtk_widget_get_height(self.root) as f64)
        };
        ink.a *= 0.17;
        // (What's in it starts inside its rim.)
        let high = h + RIM * 2.0;
        pill(snapshot, Place::new(-RIM, -RIM, w + RIM * 2.0, high), high, ink);
        // How far over it is, from one end to the other.
        let at = d.at();
        let over = ((at.x + at.w - to.h) / (w - to.h)).clamp(0.0, 1.0);
        if over > 0.0 {
            accent.a *= (over * 2.5).min(1.0) as f32;
            pill(snapshot, Place::new(-RIM, -RIM, (at.x + at.w + RIM * 2.0).clamp(high, w + RIM * 2.0), high), high, accent);
        }
        fill(snapshot, &d, to.h, Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 });
    }
}

/// Between a switch's edge and its knob (the theme has it too).
const RIM: f64 = 3.0;

unsafe extern "C" fn knob_moved(root: P, clock: P, _: P) -> c_int {
    Knob::of(root).is_some_and(|k| k.flow(clock)) as c_int
}

/// A switch.
pub fn switch(on_now: bool) -> P {
    unsafe extern "C" fn gone(p: P) {
        drop(Rc::from_raw(p as *const Knob));
    }
    unsafe extern "C" fn changed(root: P, _: P, _: P) {
        if let Some(k) = Knob::of(root) {
            k.stir();
        }
    }
    unsafe extern "C" fn touched(_: P, _: c_double, _: c_double, how: P) {
        // (A null how: it was let go.)
        let root = (how as usize & !1) as P;
        if let Some(k) = Knob::of(root) {
            k.pressed.set(how as usize & 1 == 1);
            k.stir();
        }
    }
    unsafe {
        let root = g_object_new(switch_type(), c"active".as_ptr(), on_now as c_int, c"valign".as_ptr(), gtk::CENTER, NONE);
        class(root, "water");
        let k = Rc::new(Knob { root, drop: RefCell::default(), pressed: Cell::new(false), last: Beat::default(), quiet: Cell::new(0) });
        g_object_set_data_full(root, KNOB.as_ptr(), Rc::into_raw(k) as P, Some(gone));
        on(root, "notify::active", changed as *const (), 0);
        let drag = gtk_gesture_drag_new();
        gtk_event_controller_set_propagation_phase(drag, 1);
        for (signal, held) in [("drag-begin", 1), ("drag-update", 1), ("drag-end", 0)] {
            on(drag, signal, touched as *const (), root as usize as u64 | held);
        }
        gtk_widget_add_controller(root, drag);
        root
    }
}

/// Presses the button with that word on the page in front, or its first switch if there's none (for the smoke test).
pub fn press(b: &Browser, word: &str) {
    unsafe fn find(w: P, word: &str) -> P {
        if gtk_widget_get_visible(w) == 0 {
            return NULL;
        }
        if word.is_empty() && Knob::of(w).is_some() {
            return w;
        }
        if !word.is_empty() && text(gtk_widget_get_tooltip_text(w)) == word {
            return w;
        }
        let mut child = gtk_widget_get_first_child(w);
        while !child.is_null() {
            if !word.is_empty() && text(g_type_name_from_instance(child)) == "GtkLabel" && text(gtk_label_get_text(child)) == word {
                // (There may be a picture beside it, and so something round both.)
                for w in [w, gtk_widget_get_parent(w)] {
                    if text(g_type_name_from_instance(w)) == "GtkButton" {
                        return w;
                    }
                }
            }
            let found = find(child, word);
            if !found.is_null() {
                return found;
            }
            child = gtk_widget_get_next_sibling(child);
        }
        NULL
    }
    let Some(root) = b.tabs.active.and_then(|id| b.webs.get(&id)).and_then(|w| w.page.as_ref()).map(|p| p.root()) else { return };
    let (root, word) = (root as usize, word.to_string());
    super::later(move || unsafe {
        let w = find(root as P, &word);
        if w.is_null() {
            eprintln!("smoke: there's no {word:?} to press");
        } else {
            gtk_widget_activate(w);
        }
    });
}

// ---------------------------------------------------------------- the two kinds of widget

/// What `GtkWidgetClass` starts with, as far as what draws a widget. (GTK 4 keeps it so.)
#[repr(C)]
pub(super) struct WidgetClass {
    object: [usize; 17],
    /// `show` to `system_setting_changed`.
    pub(super) before: [usize; 23],
    snapshot: Option<unsafe extern "C" fn(P, P)>,
}

thread_local!(static BOX_DRAWS: Cell<Option<unsafe extern "C" fn(P, P)>> = const { Cell::new(None) });

/// A widget like `parent`, that draws itself with `init`'s help.
pub(super) fn kind(parent: usize, name: &std::ffi::CStr, init: unsafe extern "C" fn(P, P)) -> usize {
    unsafe {
        let mut q = TypeQuery { ty: 0, name: NONE, class_size: 0, instance_size: 0 };
        g_type_query(parent, &mut q);
        g_type_register_static_simple(parent, name.as_ptr(), q.class_size as c_uint, init, q.instance_size as c_uint, None, 0)
    }
}

fn pool_type() -> usize {
    unsafe extern "C" fn init(class: P, _: P) {
        let class = &mut *(class as *mut WidgetClass);
        BOX_DRAWS.with(|d| d.set(class.snapshot));
        class.snapshot = Some(draw);
    }
    unsafe extern "C" fn draw(w: P, snapshot: P) {
        if let Some(p) = Pool::of(w) {
            p.draw(snapshot);
        }
        if let Some(s) = Sinking::of(w) {
            s.draw(snapshot);
        }
        let paper = Paper::of(w);
        // What's in it, on top.
        let within = |to: P| {
            if let Some(f) = BOX_DRAWS.with(|d| d.get()) {
                f(w, to);
            }
        };
        let Some(p) = &paper else { return within(snapshot) };
        let pop = p.pop.get();
        let to = if !pop.is_null() { gtk_snapshot_new() } else { snapshot };
        p.draw(to);
        within(to);
        gtk_snapshot_pop(to);
        if !pop.is_null() {
            let popup = gtk_native_get_surface(pop);
            if !popup.is_null() {
                let (mut x, mut y) = (0.0, 0.0);
                gtk_native_get_surface_transform(pop, &mut x, &mut y);
                p.was.set([x + gdk_popup_get_position_x(popup) as f64, y + gdk_popup_get_position_y(popup) as f64]);
            }
            let node = gtk_snapshot_free_to_node(to);
            if !node.is_null() {
                gtk_snapshot_append_node(snapshot, node);
                p.kept.replace(Some(Node(node)));
            }
        }
    }
    thread_local!(static KIND: usize = kind(unsafe { gtk_box_get_type() }, c"VolantPool", init));
    KIND.with(|k| *k)
}

fn switch_type() -> usize {
    unsafe extern "C" fn init(class: P, _: P) {
        (*(class as *mut WidgetClass)).snapshot = Some(draw);
    }
    unsafe extern "C" fn draw(w: P, snapshot: P) {
        if let Some(k) = Knob::of(w) {
            k.draw(snapshot);
        }
    }
    thread_local!(static KIND: usize = kind(unsafe { gtk_switch_get_type() }, c"VolantSwitch", init));
    KIND.with(|k| *k)
}
