//! A container of our own: each thing in it is told its place, and goes there on
//! a spring from wherever it is. What gets another width on the way is laid out
//! at every one of them. When it's the room that changed, everything's just
//! there. It runs on GTK's frame clock, and only while something moves.

use super::ffi::*;
use super::water::{self, Beat};
use std::cell::{Cell, RefCell};
use std::ffi::c_int;
use std::rc::Rc;
use volant_core::water::{Place, Pull, Spring};

/// How things go to another place: quickly, and without going over.
const GO: Pull = Pull(24.0, 1.0);
const SEEN: Pull = Pull(26.0, 1.0);
const GONE: Pull = Pull(44.0, 1.0);

struct Kid {
    w: P,
    /// From the left, from the top, how wide and how high.
    at: [Spring; 4],
    /// How much of it there is to see.
    seen: Spring,
    /// It sets off that much later.
    wait: f64,
    /// It has had no place yet, and comes in from that far to the right and down, and that much wider.
    fresh: bool,
    enters: Option<[f64; 3]>,
    /// It fades away where it is, and comes up where it belongs, from this far to the right and down.
    hops: Option<[f64; 2]>,
    /// It's leaving, and gone for good once it can't be seen.
    goes: bool,
}

/// Why everything gets its place again.
#[derive(Clone, Copy, PartialEq)]
enum Why {
    /// There's more or less room.
    Room,
    /// Something in it changed.
    Change,
}

type Plan = Box<dyn Fn(&Board, f64, f64)>;

pub struct Board {
    pub root: P,
    kids: RefCell<Vec<Kid>>,
    plan: RefCell<Option<Plan>>,
    /// What it's to do once everything's still.
    still: RefCell<Option<Box<dyn Fn()>>>,
    /// Whoever wants to know when something in it moved.
    heard: RefCell<Option<Box<dyn Fn()>>>,
    room: Cell<(f64, f64)>,
    asks: Cell<(f64, f64)>,
    why: Cell<Why>,
    /// Everything's being told its place.
    planning: Cell<bool>,
    /// The next time, everything's just there.
    jumps: Cell<bool>,
    /// The next time there's another room isn't because of the window.
    ours: Cell<bool>,
    beat: Beat,
}

const KEY: &std::ffi::CStr = c"volant-board";

impl Board {
    pub fn new() -> Rc<Self> {
        unsafe extern "C" fn gone(p: P) {
            drop(Rc::from_raw(p as *const Board));
        }
        unsafe extern "C" fn destroyed(root: P, _: P) {
            if let Some(b) = Board::of(root) {
                b.kids.take().into_iter().for_each(|k| gtk_widget_unparent(k.w));
            }
        }
        let root = unsafe { g_object_new(kind(), NONE) };
        let me = Rc::new(Self { root, kids: RefCell::default(), plan: RefCell::default(), still: RefCell::default(), heard: RefCell::default(), room: Cell::new((-1.0, -1.0)), asks: Cell::default(), why: Cell::new(Why::Room), planning: Cell::new(false), jumps: Cell::new(false), ours: Cell::new(false), beat: Beat::default() });
        unsafe { g_object_set_data_full(root, KEY.as_ptr(), Rc::into_raw(me.clone()) as P, Some(gone)) };
        on(root, "destroy", destroyed as *const (), 0);
        me
    }

    pub fn of(w: P) -> Option<Rc<Self>> {
        unsafe {
            let p = if w.is_null() { w } else { g_object_get_data(w, KEY.as_ptr()) } as *const Self;
            if p.is_null() {
                return None;
            }
            Rc::increment_strong_count(p);
            Some(Rc::from_raw(p))
        }
    }

    /// `f` says where everything goes (with [`Board::set`]) in so much room.
    pub fn plan(self: &Rc<Self>, f: impl Fn(&Board, f64, f64) + 'static) {
        self.plan.replace(Some(Box::new(f)));
    }

    pub fn when_still(&self, f: impl Fn() + 'static) {
        self.still.replace(Some(Box::new(f)));
    }

    pub fn when_moved(&self, f: impl Fn() + 'static) {
        self.heard.replace(Some(Box::new(f)));
    }

    /// The least room it makes do with.
    pub fn ask(&self, w: f64, h: f64) {
        if self.asks.replace((w, h)) != (w, h) {
            unsafe { gtk_widget_queue_resize(self.root) };
        }
    }

    pub fn room(&self) -> (f64, f64) {
        self.room.get()
    }

    pub fn has(&self, w: P) -> bool {
        self.kids.borrow().iter().any(|k| k.w == w)
    }

    /// Puts `w` in it, over the others.
    pub fn add(&self, w: P) {
        unsafe { gtk_widget_set_parent(w, self.root) };
        self.kids.borrow_mut().push(Kid { w, at: [Spring::new(0.0); 4], seen: Spring::new(1.0), wait: 0.0, fresh: true, enters: None, hops: None, goes: false });
        self.change();
    }

    /// Takes it out, at once.
    pub fn take(&self, w: P) {
        let had = self.kids.borrow().len();
        self.kids.borrow_mut().retain(|k| k.w != w);
        if self.kids.borrow().len() < had {
            unsafe { gtk_widget_unparent(w) };
        }
    }

    /// It fades away where it is, and is taken out.
    pub fn dismiss(&self, w: P) {
        if water::is_calm() {
            return self.take(w);
        }
        self.with(w, |k| {
            k.goes = true;
            k.seen.to = 0.0;
        });
        unsafe { gtk_widget_set_can_target(w, 0) };
        self.go();
    }

    /// The order for the keyboard, and which is over which.
    pub fn order(&self, all: &[P]) {
        let mut last = NULL;
        for &w in all {
            unsafe {
                if gtk_widget_get_prev_sibling(w) != last || last.is_null() {
                    gtk_widget_insert_after(w, self.root, last);
                }
            }
            last = w;
        }
    }

    fn with<R>(&self, w: P, f: impl FnOnce(&mut Kid) -> R) -> Option<R> {
        self.kids.borrow_mut().iter_mut().find(|k| k.w == w).map(f)
    }

    /// Where `w` belongs. It goes there; or it's there, if only the room changed.
    pub fn set(&self, w: P, to: Place) {
        self.set_so(w, to, true);
    }

    /// The same for something that has its new size at once, and only goes to its new place.
    pub fn move_to(&self, w: P, to: Place) {
        self.set_so(w, to, false);
    }

    fn set_so(&self, w: P, to: Place, sizes: bool) {
        let shifts = self.why.get() == Why::Room;
        self.with(w, |k| {
            for (i, (s, to)) in k.at.iter_mut().zip([to.x, to.y, to.w, to.h]).enumerate() {
                if k.fresh || i > 1 && !sizes {
                    s.put(to);
                } else if shifts {
                    // As far from its place as it was.
                    s.at += to - s.to;
                    s.to = to;
                } else {
                    s.to = to;
                }
            }
            if let Some([x, y, w]) = k.enters.take() {
                k.at[0].at += x;
                k.at[1].at += y;
                k.at[2].at = (k.at[2].at + w).max(1.0);
            }
            k.fresh = false;
        });
    }

    /// It's there at once, wherever it was.
    pub fn put(&self, w: P, to: Place) {
        self.with(w, |k| k.fresh = true);
        self.set(w, to);
        if !self.planning.get() {
            self.change();
        }
    }

    /// It comes up out of nothing, from that far to the right and down of its place, and that much wider.
    pub fn enter(&self, w: P, x: f64, y: f64, wide: f64) {
        self.with(w, |k| {
            k.seen.at = 0.0;
            k.enters = Some([x, y, wide]);
        });
    }

    /// It's there to see from now on, or not.
    pub fn show(&self, w: P, on: bool) {
        let to = on as u8 as f64;
        if self.with(w, |k| k.hops.is_none() && std::mem::replace(&mut k.seen.to, to) != to) == Some(true) {
            self.go();
        }
    }

    /// It doesn't go to its new place, it fades away and comes up there, from that far to the right and down.
    pub fn hop(&self, w: P, x: f64, y: f64) {
        self.with(w, |k| {
            if k.seen.to > 0.0 || k.hops.is_some() {
                k.hops = Some([x, y]);
                k.seen.to = 0.0;
            }
        });
        self.go();
    }

    /// It sets off that much later, this once.
    pub fn wait(&self, w: P, secs: f64) {
        self.with(w, |k| k.wait = secs);
    }

    /// Everything's measured from another corner from now on: it all stays where it is on the screen.
    pub fn shift(&self, x: f64, y: f64) {
        for k in self.kids.borrow_mut().iter_mut() {
            for (s, by) in k.at.iter_mut().zip([x, y]) {
                s.at += by;
                s.to += by;
            }
        }
    }

    /// Where it is this moment, and where it's going.
    pub fn at(&self, w: P) -> Option<Place> {
        self.with(w, |k| Place::new(k.at[0].at, k.at[1].at, k.at[2].at, k.at[3].at))
    }

    /// Where it belongs.
    pub fn to(&self, w: P) -> Option<Place> {
        self.with(w, |k| Place::new(k.at[0].to, k.at[1].to, k.at[2].to, k.at[3].to))
    }

    /// What will be at that point, once everything's where it belongs.
    pub fn over_soon(&self, x: f64, y: f64) -> Option<P> {
        let inside = |k: &&Kid| !k.goes && (k.at[0].to..k.at[0].to + k.at[2].to).contains(&x) && (k.at[1].to..k.at[1].to + k.at[3].to).contains(&y);
        self.kids.borrow().iter().find(inside).map(|k| k.w)
    }

    /// What's at that point, if anything.
    pub fn over(&self, x: f64, y: f64) -> Option<P> {
        let inside = |k: &&Kid| !k.goes && (k.at[0].at..k.at[0].at + k.at[2].at).contains(&x) && (k.at[1].at..k.at[1].at + k.at[3].at).contains(&y);
        self.kids.borrow().iter().find(inside).map(|k| k.w)
    }

    pub fn is_moving(&self) -> bool {
        self.beat.on()
    }

    /// The next time everything's given its place it's just there, and nobody sees it going.
    pub fn jump(&self) {
        self.jumps.set(true);
        self.change();
    }

    /// The next time there's another room, that's no reason for anything to jump.
    pub fn expect(&self) {
        self.ours.set(true);
    }

    /// Something in it changed: it's all given its place again.
    pub fn change(&self) {
        unsafe { gtk_widget_queue_allocate(self.root) };
    }

    fn is_still(&self) -> bool {
        self.kids.borrow().iter().all(|k| k.hops.is_none() && k.wait <= 0.0 && k.at.iter().all(|s| s.is_still(0.3)) && k.seen.is_still(0.01))
    }

    fn go(&self) {
        if !self.beat.on() {
            self.beat.start();
            unsafe { gtk_widget_add_tick_callback(self.root, stepped, NULL, None) };
        }
    }

    /// Everything's where it's going.
    fn settle(&self) {
        for k in self.kids.borrow_mut().iter_mut() {
            k.wait = 0.0;
            if k.hops.take().is_some() {
                k.seen.to = 1.0;
            }
            k.at.iter_mut().for_each(|s| s.put(s.to));
            k.seen.put(k.seen.to);
        }
    }

    /// One frame. False if there's no need for another.
    fn step(&self, clock: P) -> bool {
        let dt = self.beat.tick(clock);
        for k in self.kids.borrow_mut().iter_mut() {
            k.seen.step(dt, if k.goes || k.hops.is_some() { GONE } else { SEEN });
            if let Some([x, y]) = k.hops {
                if k.seen.at < 0.06 {
                    k.hops = None;
                    k.at.iter_mut().for_each(|s| s.put(s.to));
                    (k.at[0].at, k.at[1].at) = (k.at[0].to + x, k.at[1].to + y);
                    k.seen.put(0.0);
                    k.seen.to = 1.0;
                }
                continue;
            }
            if k.wait > 0.0 {
                k.wait -= dt;
                continue;
            }
            k.at.iter_mut().for_each(|s| s.step(dt, GO));
        }
        let done = self.is_still() || water::is_calm() || unsafe { gtk_widget_get_mapped(self.root) } == 0;
        if done {
            self.settle();
            self.beat.stop();
        }
        let gone: Vec<P> = self.kids.borrow().iter().filter(|k| k.goes && k.seen.at < 0.02).map(|k| k.w).collect();
        gone.into_iter().for_each(|w| self.take(w));
        self.change();
        if let Some(f) = self.heard.borrow().as_ref() {
            f();
        }
        if done {
            if let Some(f) = self.still.borrow().as_ref() {
                f();
            }
        }
        // (That may have set it going again.)
        !done
    }

    fn allocate(&self, w: f64, h: f64) {
        let more = self.room.replace((w, h)) != (w, h);
        let ours = more && self.ours.replace(false);
        self.why.set(if more && !ours { Why::Room } else { Why::Change });
        if let Some(plan) = self.plan.borrow().as_ref() {
            self.planning.set(true);
            plan(self, w, h);
            self.planning.set(false);
        }
        self.why.set(Why::Change);
        if self.jumps.replace(false) || water::is_calm() || unsafe { gtk_widget_get_mapped(self.root) } == 0 {
            self.settle();
        } else if !self.is_still() {
            self.go();
        }
        for k in self.kids.borrow().iter() {
            unsafe {
                if gtk_widget_should_layout(k.w) == 0 {
                    continue;
                }
                gtk_widget_set_opacity(k.w, k.seen.at.clamp(0.0, 1.0));
                let (mut wide, mut high) = (0, 0);
                gtk_widget_measure(k.w, 0, -1, &mut wide, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
                let wide = wide.max(k.at[2].at.round() as c_int);
                gtk_widget_measure(k.w, 1, wide, &mut high, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
                let high = high.max(k.at[3].at.round() as c_int);
                let there = gsk_transform_translate(NULL, &[k.at[0].at as f32, k.at[1].at as f32]);
                gtk_widget_allocate(k.w, wide, high, -1, there);
            }
        }
    }
}

/// How wide and high `w` would like to be.
pub fn natural(w: P) -> (f64, f64) {
    let one = |way: c_int| {
        let mut n = 0;
        unsafe { gtk_widget_measure(w, way, -1, std::ptr::null_mut(), &mut n, std::ptr::null_mut(), std::ptr::null_mut()) };
        n as f64
    };
    if w.is_null() || unsafe { gtk_widget_get_visible(w) } == 0 { (0.0, 0.0) } else { (one(0), one(1)) }
}

unsafe extern "C" fn stepped(root: P, clock: P, _: P) -> c_int {
    Board::of(root).is_some_and(|b| b.step(clock)) as c_int
}

/// The widget: GTK's plainest, with a say in how big it is and where what's in it goes.
fn kind() -> usize {
    unsafe extern "C" fn init(class: P, _: P) {
        let class = &mut *(class as *mut water::WidgetClass);
        class.before[8] = allocate as *const () as usize;
        class.before[12] = measure as *const () as usize;
    }
    unsafe extern "C" fn measure(w: P, way: c_int, _: c_int, min: *mut c_int, natural: *mut c_int, a: *mut c_int, b: *mut c_int) {
        let asks = Board::of(w).map_or((0.0, 0.0), |b| b.asks.get());
        let n = if way == 0 { asks.0 } else { asks.1 }.ceil() as c_int;
        for p in [min, natural] {
            if !p.is_null() {
                *p = n;
            }
        }
        for p in [a, b] {
            if !p.is_null() {
                *p = -1;
            }
        }
    }
    unsafe extern "C" fn allocate(w: P, wide: c_int, high: c_int, _: c_int) {
        if let Some(b) = Board::of(w) {
            b.allocate(wide as f64, high as f64);
        }
    }
    thread_local!(static KIND: usize = water::kind(unsafe { gtk_widget_get_type() }, c"VolantBoard", init));
    KIND.with(|k| *k)
}

