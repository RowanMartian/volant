//! The jet over the new tab page, and by it when you search. How it looks and
//! moves is worked out in `volant_core::jet`; here it's put on the screen.
//!
//! It hangs in a small area of the page. To fly it moves to one over the whole
//! page, which is only there for that second, and which clicks go through.

use super::ffi::*;
use super::gtk::{class, show};
use super::{actions, after, theme, with, Browser};
use std::cell::{Cell, RefCell};
use std::ffi::c_int;
use std::rc::{Rc, Weak};
use std::time::Instant;
use volant_core::jet::{Look, Perch, Picture, Show};

/// The room it has on the page, and where in that it hangs.
const ROOM: (c_int, c_int) = (420, 122);
const LOW: f64 = 48.0;
const LONG: f64 = 180.0;
/// How often it's drawn while it hangs, in seconds.
const OFTEN: f64 = 1.0 / 30.0;

/// A place it can be drawn, and the jet if it's there.
pub struct Sky {
    pub area: P,
    show: RefCell<Show>,
    picture: RefCell<Picture>,
    /// It's being moved on, and when that was last done.
    moving: Cell<bool>,
    last: Cell<Instant>,
}

impl Sky {
    fn new() -> Rc<Self> {
        unsafe extern "C" fn gone(p: P) {
            drop(Rc::from_raw(p as *const Sky));
        }
        unsafe {
            let area = gtk_drawing_area_new();
            gtk_widget_set_can_target(area, 0);
            let sky = Rc::new(Self { area, show: RefCell::default(), picture: RefCell::default(), moving: Cell::new(false), last: Cell::new(Instant::now()) });
            gtk_drawing_area_set_draw_func(area, draw, Rc::into_raw(sky.clone()) as P, Some(gone));
            sky
        }
    }

    /// Where the jet hangs over a new tab page. Tell it of the pointer over `page`.
    pub fn perch(b: &Browser, page: P) -> Rc<Self> {
        let sky = Self::new();
        unsafe {
            gtk_widget_set_size_request(sky.area, 300, ROOM.1);
            class(sky.area, "jet");
            let motion = gtk_event_controller_motion_new();
            // (Whichever widget the pointer is over.)
            gtk_event_controller_set_propagation_phase(motion, 1);
            let data = Rc::into_raw(sky.clone()) as P;
            unsafe extern "C" fn gone(p: P, _: P) {
                drop(Rc::from_raw(p as *const Sky));
            }
            g_signal_connect_data(motion, c"motion".as_ptr(), pointed as *const (), data, gone as *const () as P, 0);
            gtk_widget_add_controller(page, motion);
        }
        let me = Rc::downgrade(&sky);
        super::gtk::when(sky.area, "map", move |b| if let Some(me) = me.upgrade() { me.hang(b) });
        sky.settle(b);
        sky
    }

    /// Follows the settings.
    pub fn settle(self: &Rc<Self>, b: &Browser) {
        show(self.area, b.settings.jet);
        self.hang(b);
    }

    /// Puts the jet in its place.
    pub fn hang(self: &Rc<Self>, b: &Browser) {
        if !b.settings.jet || unsafe { gtk_widget_get_mapped(self.area) } == 0 {
            return;
        }
        {
            let mut s = self.show.borrow_mut();
            s.set_look(look());
            s.set_calm(theme::calm(b));
            // (Whereabouts comes with how wide the area turns out: see `draw`.)
            s.hang(Perch { x: ROOM.0 as f64 / 2.0, y: LOW, long: LONG });
            unsafe { gtk_widget_set_opacity(self.area, s.opacity()) };
        }
        self.go_on();
    }

    /// Keeps it moving, a few times a second, until it has come to rest or nobody's looking.
    fn go_on(self: &Rc<Self>) {
        if !self.moving.replace(true) {
            self.last.set(Instant::now());
            beat(Rc::downgrade(self));
        }
    }

    pub fn is_flying(&self) -> bool {
        self.show.borrow().is_flying()
    }

    pub fn twitch(self: &Rc<Self>) {
        self.show.borrow_mut().twitch();
        self.go_on();
    }

    /// Moves it on by the time that has passed. False if that was all.
    fn step(&self) -> bool {
        let now = Instant::now();
        let more = self.show.borrow_mut().step(now.duration_since(self.last.replace(now)).as_secs_f64());
        unsafe {
            gtk_widget_set_opacity(self.area, self.show.borrow().opacity());
            gtk_widget_queue_draw(self.area);
        }
        more
    }
}

fn beat(sky: Weak<Sky>) {
    after(OFTEN, move || {
        let Some(s) = sky.upgrade() else { return };
        // (In a window that's not the one in use it still comes into sight, and then waits.)
        let coming = s.show.borrow().opacity() < 1.0;
        let seen = unsafe { gtk_widget_get_mapped(s.area) != 0 && (coming || gtk_window_is_active(gtk_widget_get_root(s.area)) != 0) };
        if seen && s.step() {
            beat(sky);
        } else {
            s.moving.set(false);
        }
    });
}

unsafe extern "C" fn pointed(motion: P, x: f64, y: f64, sky: P) {
    let sky = std::mem::ManuallyDrop::new(Rc::from_raw(sky as *const Sky));
    let page = gtk_event_controller_get_widget(motion);
    let mut at = [0f32; 4];
    if sky.show.borrow().is_hanging() && gtk_widget_compute_bounds(sky.area, page, &mut at) != 0 {
        sky.show.borrow_mut().point(x - at[0] as f64, y - at[1] as f64);
        sky.go_on();
    }
}

fn look() -> Look {
    if unsafe { adw_style_manager_get_dark(adw_style_manager_get_default()) } != 0 { Look::Night } else { Look::Day }
}

unsafe extern "C" fn draw(_: P, cr: P, wide: c_int, _: c_int, sky: P) {
    let sky = &*(sky as *const Sky);
    if sky.show.borrow().is_hanging() {
        sky.show.borrow_mut().place(wide as f64 / 2.0, LOW);
    }
    let mut p = sky.picture.borrow_mut();
    sky.show.borrow().draw(&mut p);
    cairo_set_line_join(cr, 1);
    cairo_set_line_width(cr, 0.6);
    for s in &p.shapes {
        cairo_new_path(cr);
        for (i, at) in p.corners(s).iter().enumerate() {
            if i == 0 { cairo_move_to(cr, at[0], at[1]) } else { cairo_line_to(cr, at[0], at[1]) }
        }
        cairo_close_path(cr);
        let [r, g, b, a] = s.color;
        cairo_set_source_rgba(cr, r, g, b, a);
        if s.edge {
            cairo_fill_preserve(cr);
            cairo_stroke(cr);
        } else {
            cairo_fill(cr);
        }
    }
}

// ---------------------------------------------------------------- the flight

/// Something was asked for on the new tab page: off it goes, over the page that's coming.
pub fn fly(b: &mut Browser) {
    if b.tabs.active_tab().is_none_or(|t| t.url != actions::NEWTAB) {
        return;
    }
    let hung = front(b).filter(|s| b.settings.jet && s.show.borrow().is_hanging());
    if !b.settings.flyby || theme::calm(b) {
        return;
    }
    let sky = b.ui.sky.get_or_insert_with(Sky::new).clone();
    if sky.show.borrow().is_flying() {
        return;
    }
    unsafe {
        let stage = b.ui.stage;
        if gtk_widget_get_parent(sky.area).is_null() {
            gtk_overlay_add_overlay(stage, sky.area);
        }
        let mut s = Show::default();
        let mut at = [0f32; 4];
        if let Some(hung) = hung.filter(|h| gtk_widget_compute_bounds(h.area, stage, &mut at) != 0) {
            // The same jet, seen from the corner of the bigger area.
            s = hung.show.take();
            s.carry(at[0] as f64, at[1] as f64);
            gtk_widget_queue_draw(hung.area);
            come_back(&hung);
        }
        s.set_look(look());
        s.fly((gtk_widget_get_width(stage) as f64, gtk_widget_get_height(stage) as f64));
        *sky.show.borrow_mut() = s;
        sky.last.set(Instant::now());
        gtk_widget_set_opacity(sky.area, 1.0);
        show(sky.area, true);
        gtk_widget_add_tick_callback(sky.area, flown, NULL, None);
    }
}

unsafe extern "C" fn flown(area: P, _: P, _: P) -> c_int {
    super::try_with(|b| {
        let Some(sky) = b.ui.sky.as_ref().filter(|s| s.area == area) else { return 0 };
        if sky.step() {
            return 1;
        }
        sky.show.borrow_mut().end();
        show(area, false);
        0
    })
    .unwrap_or(1)
}

/// The tab in front is going somewhere by another way: it goes too, quietly.
pub fn leave(b: &Browser) {
    if let Some(sky) = front(b).filter(|s| s.show.borrow().is_hanging()) {
        sky.show.borrow_mut().leave();
        sky.go_on();
        come_back(&sky);
    }
}

/// If the page is still there in a while (nothing came), so is the jet.
fn come_back(sky: &Rc<Sky>) {
    let back = Rc::downgrade(sky);
    after(4.0, move || with(move |b| if let Some(s) = back.upgrade() { s.hang(b) }));
}

/// Where it hangs in the tab in front, if that's a new one.
fn front(b: &Browser) -> Option<Rc<Sky>> {
    b.tabs.active.and_then(|id| b.webs.get(&id))?.page.as_ref()?.sky()
}

/// The window is being used again, or looks different.
pub fn woke(b: &Browser) {
    if let Some(sky) = front(b) {
        sky.hang(b);
    }
}

/// Another tab came to the front: it isn't for that one.
pub fn front_changed(b: &Browser) {
    if let Some(sky) = &b.ui.sky {
        sky.show.borrow_mut().end();
    }
}

/// Something was typed on the page in front.
pub fn typed(b: &Browser) {
    if let Some(sky) = front(b) {
        sky.twitch();
    }
}
