//! The tabs: one under another at the side, or beside each other along the top.
//! They make room for a new one, close up when one goes, and let themselves be
//! dragged; where they go is worked out in `volant_core::strip`.

use super::board::Board;
use super::ffi::*;
use super::gtk::{class, set_class, show};
use super::water::{self, Beat, Ink, Pool};
use super::{later, try_with, with};
use std::cell::{Cell, RefCell};
use std::ffi::{c_double, c_int};
use std::rc::Rc;
use volant_core::strip::{self, Slot};
use volant_core::water::{Place, Pull, Spring};

pub const HIGH: f64 = 36.0;
const EDGE: f64 = 8.0;
/// More between the pinned ones and the others than between one and the next.
const APART: f64 = 12.0;
/// How the list goes to the tab in front.
const ROLL: Pull = Pull(20.0, 1.0);

/// Narrower than this the tab in front is its icon and its close button.
const TIGHT: f64 = 92.0;

/// That far from where it's flying to, a tab shows no name.
const FAR: f64 = 64.0;

struct Held {
    w: P,
    /// Where it was taken, along the way it goes, and whether it has moved.
    from: f64,
    moves: bool,
}

pub struct Strip {
    pub board: Rc<Board>,
    pub pool: Rc<Pool>,
    pub scroll: P,
    top: Cell<bool>,
    /// Every tab, and whether it's pinned.
    tabs: RefCell<Vec<(P, bool)>>,
    slots: RefCell<Vec<Slot>>,
    front: Cell<P>,
    /// While they fly from the side to the top or back, the list is the whole
    /// window, and this is where its corner will be.
    lifted: Cell<Option<(f64, f64)>>,
    /// The room there is, and no wider than that while the pointer's there closing them.
    room: Cell<f64>,
    most: Cell<Option<f64>>,
    pointer: Cell<Option<(f64, f64)>>,
    /// How far the list was scrolled then.
    under: Cell<(f64, f64)>,
    held: RefCell<Option<Held>>,
    roll: Cell<Spring>,
    beat: Beat,
}

fn strip(b: &super::Browser) -> &Rc<Strip> {
    &b.ui.chrome.strip
}

impl Strip {
    pub fn new() -> Rc<Self> {
        let board = Board::new();
        let pool = water::told_column(0, Ink::Soft(0.1), 9.0);
        let scroll;
        unsafe {
            gtk_widget_set_vexpand(board.root, 1);
            gtk_widget_set_hexpand(board.root, 1);
            class(board.root, "tabs");
            gtk_box_append(pool.root, board.root);
            scroll = gtk_scrolled_window_new();
            let view = gtk_viewport_new(NULL, NULL);
            gtk_viewport_set_child(view, pool.root);
            gtk_viewport_set_scroll_to_focus(view, 1);
            gtk_scrolled_window_set_child(scroll, view);
        }
        let me = Rc::new(Self { board, pool, scroll, top: Cell::new(false), tabs: RefCell::default(), slots: RefCell::default(), front: Cell::new(NULL), lifted: Cell::new(None), room: Cell::new(0.0), most: Cell::new(None), pointer: Cell::new(None), under: Cell::new((0.0, 0.0)), held: RefCell::new(None), roll: Cell::new(Spring::new(0.0)), beat: Beat::default() });
        let it = Rc::downgrade(&me);
        me.board.plan(move |board, _, _| if let Some(me) = it.upgrade() { me.place(board) });
        let pool = Rc::downgrade(&me.pool);
        let it = Rc::downgrade(&me);
        me.board.when_moved(move || {
            if let Some(p) = pool.upgrade() {
                p.stir();
            }
            if let Some(me) = it.upgrade().filter(|me| me.lifted.get().is_some()) {
                me.name();
            }
        });
        unsafe {
            let m = gtk_event_controller_motion_new();
            on(m, "enter", over as *const (), 0);
            on(m, "motion", over as *const (), 0);
            on(m, "leave", left as *const (), 0);
            gtk_widget_add_controller(me.board.root, m);
            let drag = gtk_gesture_drag_new();
            on(drag, "drag-begin", taken as *const (), 0);
            on(drag, "drag-update", dragged as *const (), 0);
            on(drag, "drag-end", dropped as *const (), 0);
            on(drag, "cancel", let_go as *const (), 0);
            gtk_widget_add_controller(me.board.root, drag);
            for a in me.bars() {
                on(a, "value-changed", scrolls as *const (), 0);
            }
        }
        me.along(false);
        me
    }

    /// They go along the top from now on, or down the side.
    fn along(&self, top: bool) {
        self.top.set(top);
        self.most.set(None);
        set_class(self.board.root, "along", top);
        // (Along the top there's no room for a scrollbar: a wheel, two fingers and the keys do it.)
        let (across, down) = if self.lifted.get().is_some() { (3, 3) } else if top { (3, 2) } else { (2, 1) };
        unsafe { gtk_scrolled_window_set_policy(self.scroll, across, down) };
    }

    /// Those are all of them now, in order, and which is in front.
    pub fn tell(&self, tabs: Vec<(P, bool)>, front: P) {
        let all: Vec<P> = tabs.iter().map(|t| t.0).collect();
        self.tabs.replace(tabs);
        self.front.set(front);
        self.board.order(&all);
        self.lift_up();
        self.pool.send_to_tab(front);
        self.fit(self.room.get());
        self.board.change();
    }

    /// How long they are together, in so much room along the top.
    pub fn fit(&self, room: f64) -> f64 {
        // (Another number of them makes the list longer: that's no reason to jump. The window's edge is.)
        if self.room.replace(room) == room {
            self.board.expect();
        }
        let pinned: Vec<bool> = self.tabs.borrow().iter().map(|t| t.1).collect();
        let slots = if self.top.get() { strip::beside(&pinned, room, self.most.get()) } else { strip::under(&pinned, HIGH, APART) };
        let long = strip::length(&slots);
        for (&(w, pinned), s) in self.tabs.borrow().iter().zip(&slots) {
            set_class(w, "small", self.top.get() && pinned);
            // (With its close button there's no room for words in a narrow one.)
            set_class(w, "tight", self.top.get() && !pinned && w == self.front.get() && s.1 < TIGHT);
            // (Its close button comes last.)
            show(unsafe { gtk_widget_get_last_child(w) }, !self.top.get() || strip::can_close(s.1, w == self.front.get()));
        }
        self.slots.replace(slots);
        match self.top.get() {
            _ if self.lifted.get().is_some() => self.board.ask(0.0, 0.0),
            true => self.ask(long),
            false => self.board.ask(0.0, long + 4.0),
        }
        long
    }

    /// Asks for so much room. Where it's scrolled to stays, till it has rolled back.
    fn ask(&self, long: f64) {
        let (now, page) = unsafe { (gtk_adjustment_get_value(self.bar()), gtk_adjustment_get_page_size(self.bar())) };
        self.board.ask(if now > 0.5 { long.max(now + page) } else { long }, HIGH);
        if now > 0.5 && now + page > long + 0.5 {
            self.roll_to(long - page);
        }
    }

    /// The one that's being dragged is over the others.
    fn lift_up(&self) {
        if let Some(w) = self.held.borrow().as_ref().filter(|h| h.moves && self.board.has(h.w)).map(|h| h.w) {
            unsafe { gtk_widget_insert_before(w, self.board.root, NULL) };
        }
    }

    fn at(&self, s: Slot) -> Place {
        let (x, y) = self.lifted.get().unwrap_or_default();
        if self.top.get() { Place::new(x + s.0, y, s.1, HIGH) } else { Place::new(x + EDGE, y + s.0, super::ui::SIDEBAR_W - EDGE * 2.0, HIGH) }
    }

    fn place(&self, board: &Board) {
        let held = self.held.borrow().as_ref().filter(|h| h.moves).map(|h| h.w);
        for (&(w, _), s) in self.tabs.borrow().iter().zip(self.slots.borrow().iter()) {
            if Some(w) != held {
                board.set(w, self.at(*s));
            }
        }
    }

    pub fn is_moving(&self) -> bool {
        self.board.is_moving()
    }

    /// They fly to the top, or to the side: from here on they're measured from
    /// the window's corner. `from`: where the list was, scrolled as it is.
    pub fn lift(&self, top: bool, from: (f64, f64)) {
        let (x, y) = self.scrolled();
        self.board.shift(from.0 - x, from.1 - y);
        self.lifted.set(Some((0.0, 0.0)));
        self.along(top);
        self.stop_rolling();
        for (i, &(w, _)) in self.tabs.borrow().iter().enumerate() {
            self.board.wait(w, 0.014 * i.min(12) as f64);
        }
        self.board.expect();
        self.board.change();
    }

    /// On their way they'd be over each other's names: those go, and are back as each gets there.
    fn name(&self) {
        for &(w, _) in self.tabs.borrow().iter() {
            let (Some(at), Some(to)) = (self.board.at(w), self.board.to(w)) else { continue };
            set_class(w, "far", self.lifted.get().is_some() && (at.x - to.x).hypot(at.y - to.y) > FAR);
        }
    }

    /// Where the list's corner will be.
    pub fn aim(&self, x: f64, y: f64) {
        if let Some(was) = self.lifted.get() {
            self.lifted.set(Some((x, y)));
            if was != (x, y) {
                self.board.change();
            }
        }
    }

    /// They're there: the list is a list again.
    pub fn land(&self) {
        if let Some((x, y)) = self.lifted.take() {
            self.board.shift(-x, -y);
            self.along(self.top.get());
            self.board.expect();
            self.fit(self.room.get());
            self.board.change();
            self.name();
        }
    }

    /// The same without a flight.
    pub fn turn(&self, top: bool) {
        self.lifted.set(None);
        self.name();
        self.along(top);
        self.fit(self.room.get());
        self.board.jump();
    }

    // ---------------------------------------------------------------- scrolling

    fn bars(&self) -> [P; 2] {
        unsafe { [gtk_scrolled_window_get_hadjustment(self.scroll), gtk_scrolled_window_get_vadjustment(self.scroll)] }
    }

    fn bar(&self) -> P {
        self.bars()[!self.top.get() as usize]
    }

    fn scrolled(&self) -> (f64, f64) {
        let [x, y] = self.bars().map(|a| unsafe { gtk_adjustment_get_value(a) });
        (x, y)
    }

    fn stop_rolling(&self) {
        self.beat.stop();
        for a in self.bars() {
            unsafe { gtk_adjustment_set_value(a, 0.0) };
        }
        self.roll.set(Spring::new(0.0));
    }

    /// How much more there is of them than shows.
    fn more(&self) -> f64 {
        (strip::length(&self.slots.borrow()) - unsafe { gtk_adjustment_get_page_size(self.bar()) }).max(0.0)
    }

    /// Goes to there in the list.
    fn roll_to(&self, to: f64) {
        let mut s = if self.beat.on() { self.roll.get() } else { Spring::new(unsafe { gtk_adjustment_get_value(self.bar()) }) };
        s.to = to.clamp(0.0, self.more());
        if (s.at - s.to).abs() < 0.5 {
            return;
        }
        if water::is_calm() {
            return unsafe { gtk_adjustment_set_value(self.bar(), s.to) };
        }
        self.roll.set(s);
        if !self.beat.on() {
            self.beat.start();
            unsafe { gtk_widget_add_tick_callback(self.scroll, rolls, NULL, None) };
        }
    }

    /// A wheel or two fingers along the top. False if they all show anyway.
    pub fn wheel(&self, by: f64, steps: bool) -> bool {
        if !self.top.get() || self.lifted.get().is_some() || self.more() < 1.0 {
            return false;
        }
        if steps {
            let from = if self.beat.on() { self.roll.get().to } else { self.scrolled().0 };
            self.roll_to(from + by);
        } else {
            self.beat.stop();
            unsafe { gtk_adjustment_set_value(self.bar(), self.scrolled().0 + by) };
        }
        true
    }

    /// Has the tab in front show.
    pub fn reveal(&self) {
        let Some(i) = self.tabs.borrow().iter().position(|t| t.0 == self.front.get()) else { return };
        let (Some(&slot), a) = (self.slots.borrow().get(i), self.bar()) else { return };
        if self.lifted.get().is_some() || self.held.borrow().is_some() {
            return;
        }
        let (now, room) = unsafe { (gtk_adjustment_get_value(a), gtk_adjustment_get_page_size(a)) };
        if room > 1.0 {
            self.roll_to(strip::reveal(now, slot, strip::length(&self.slots.borrow()), room));
        }
    }

    // ---------------------------------------------------------------- the pointer

    /// One's being closed: with the pointer there, the others keep their width, so the next one's button comes to it.
    pub fn closing(&self) {
        if self.top.get() && self.pointer.get().is_some() {
            let wide = self.slots.borrow().iter().zip(self.tabs.borrow().iter()).find(|(_, t)| !t.1).map(|(s, _)| s.1);
            self.most.set(wide);
        }
    }

    fn point(&self, at: Option<(f64, f64)>) {
        self.pointer.set(at);
        self.under.set(self.scrolled());
        // (What's in your hand isn't what you could take.)
        self.pool.point_on(self.board.root, at.filter(|_| !self.held.borrow().as_ref().is_some_and(|h| h.moves)));
        if at.is_none() && self.most.take().is_some() {
            super::later(|| with(|b| b.ui.chrome.change()));
        }
    }

    /// The list was scrolled under the pointer, which is at another tab now though it never moved.
    fn slid(&self) {
        let (now, was) = (self.scrolled(), self.under.get());
        if let Some((x, y)) = self.pointer.get().filter(|_| now != was) {
            self.point(Some((x + now.0 - was.0, y + now.1 - was.1)));
        }
    }

    /// Whether a press there is on this tab's close button.
    pub fn is_close(row: P, close: P, x: f64, y: f64) -> bool {
        let mut at = [0f32; 4];
        unsafe { gtk_widget_get_visible(close) != 0 && gtk_widget_compute_bounds(close, row, &mut at) != 0 && x as f32 >= at[0] && x as f32 <= at[0] + at[2] && y as f32 >= at[1] && y as f32 <= at[1] + at[3] }
    }

    fn take(&self, x: f64, y: f64) {
        let taken = self.board.over(x, y).filter(|_| self.lifted.get().is_none() && self.tabs.borrow().len() > 1);
        self.held.replace(taken.map(|w| Held { w, from: 0.0, moves: false }));
    }

    /// The pointer has gone that far with it. The place it's in now, if that's another one.
    fn drag(&self, dx: f64, dy: f64) -> Option<(P, usize)> {
        let by = if self.top.get() { dx } else { dy };
        let mut held = self.held.borrow_mut();
        let h = held.as_mut()?;
        let now = self.board.at(h.w)?;
        if !h.moves {
            if by.abs() < 6.0 {
                return None;
            }
            h.moves = true;
            h.from = if self.top.get() { now.x } else { now.y } - by.signum() * 6.0;
            set_class(h.w, "held", true);
            self.pool.point_on(self.board.root, None);
            unsafe { gtk_widget_insert_before(h.w, self.board.root, NULL) };
        }
        let (tabs, slots) = (self.tabs.borrow(), self.slots.borrow());
        let i = tabs.iter().position(|t| t.0 == h.w)?;
        let pinned: Vec<bool> = tabs.iter().map(|t| t.1).collect();
        let (least, most) = strip::reach(&slots, &pinned, i);
        let at = (h.from + by).clamp(least, most);
        let mut to = self.at((at, slots[i].1));
        (to.w, to.h) = (now.w, now.h);
        self.board.put(h.w, to);
        let to = strip::over(&slots, &pinned, i, at);
        (to != i).then_some((h.w, to))
    }

    fn let_down(&self) {
        if let Some(h) = self.held.take() {
            if h.moves && self.board.has(h.w) {
                set_class(h.w, "held", false);
                self.board.order(&self.tabs.borrow().iter().map(|t| t.0).collect::<Vec<_>>());
                self.pool.point_on(self.board.root, self.pointer.get());
                self.board.change();
            }
        }
    }

    /// Whether each is where it belongs, side by side (for the smoke test).
    pub fn is_right(&self) -> bool {
        let good = !self.is_moving() && self.lifted.get().is_none() && self.tabs.borrow().iter().zip(self.slots.borrow().iter()).all(|(t, s)| self.board.at(t.0) == Some(self.at(*s)));
        good && self.pool.is_right()
    }

    /// Where each is this moment (for the smoke test).
    pub fn seen(&self) -> Vec<Place> {
        self.tabs.borrow().iter().filter_map(|t| self.board.at(t.0)).collect()
    }

    /// Takes the tab at `i`, has it go that far, and lets go of it (for the smoke test).
    pub fn try_drag(i: usize, by: f64) {
        let of = |f: &dyn Fn(&Strip)| {
            try_with(|b| f(strip(b)));
        };
        of(&|s| {
            let Some(p) = s.tabs.borrow().get(i).and_then(|t| s.board.at(t.0)) else { return };
            s.take(p.x + 4.0, p.y + 4.0);
        });
        for n in 1..=8 {
            drags(by * n as f64 / 8.0, by * n as f64 / 8.0);
        }
        of(&|s| s.let_down());
    }
}

/// The pointer went that far with a tab. False if it hasn't got one, or not yet.
fn drags(dx: f64, dy: f64) -> bool {
    let to = try_with(|b| (strip(b).drag(dx, dy), strip(b).held.borrow().as_ref().is_some_and(|h| h.moves)));
    if let Some((Some((w, to)), _)) = to {
        let w = w as usize;
        with(move |b| super::ui::put_tab(b, w as P, to));
    }
    to.is_some_and(|t| t.1)
}

unsafe extern "C" fn over(_: P, x: c_double, y: c_double, _: P) {
    try_with(|b| strip(b).point(Some((x, y))));
}

unsafe extern "C" fn left(_: P, _: P) {
    try_with(|b| strip(b).point(None));
}

unsafe extern "C" fn scrolls(_: P, _: P) {
    later(|| {
        try_with(|b| strip(b).slid());
    });
}

unsafe extern "C" fn taken(_: P, x: c_double, y: c_double, _: P) {
    try_with(|b| strip(b).take(x, y));
}

unsafe extern "C" fn dragged(gesture: P, dx: c_double, dy: c_double, _: P) {
    if drags(dx, dy) {
        // It's ours: nothing else is pressed by it.
        gtk_gesture_set_state(gesture, 1);
    }
}

unsafe extern "C" fn dropped(_: P, _: c_double, _: c_double, _: P) {
    later(|| with(|b| strip(b).let_down()));
}

unsafe extern "C" fn let_go(_: P, _: P, _: P) {
    later(|| with(|b| strip(b).let_down()));
}

unsafe extern "C" fn rolls(_: P, clock: P, _: P) -> c_int {
    try_with(|b| {
        let me = strip(b);
        if !me.beat.on() {
            return 0;
        }
        let mut s = me.roll.get();
        s.step(me.beat.tick(clock), ROLL);
        let done = s.is_still(0.4);
        if done {
            s.put(s.to);
            me.beat.stop();
        }
        me.roll.set(s);
        gtk_adjustment_set_value(me.bar(), s.at);
        if done && me.top.get() && me.lifted.get().is_none() {
            me.board.ask(strip::length(&me.slots.borrow()), HIGH);
        }
        !done as c_int
    })
    .unwrap_or(1)
}
