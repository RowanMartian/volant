//! The jet over the page: past the new tab page now and then (`shared::flights`
//! says when), and by in a flash when you search. How it looks and moves is
//! worked out in `volant_core::jet`; here it's put on the screen.
//!
//! It has an area over the whole page, which clicks go through, and which is
//! only there while something flies: so it flies on as the page changes under it.

use super::ffi::*;
use super::gtk::show;
use super::{actions, theme, Browser};
use std::cell::{Cell, RefCell};
use std::ffi::c_int;
use std::rc::Rc;
use std::time::Instant;
use volant_core::jet::{Dice, Look, Picture, Show};

/// Where it's drawn.
pub struct Sky {
    area: P,
    show: RefCell<Show>,
    picture: RefCell<Picture>,
    /// When it was last moved on.
    last: Cell<Instant>,
    /// How often it flew (for the smoke test).
    pub flown: Cell<u32>,
}

impl Sky {
    fn new() -> Rc<Self> {
        unsafe extern "C" fn gone(p: P) {
            drop(Rc::from_raw(p as *const Sky));
        }
        unsafe {
            let area = gtk_drawing_area_new();
            gtk_widget_set_can_target(area, 0);
            let sky = Rc::new(Self { area, show: RefCell::default(), picture: RefCell::default(), last: Cell::new(Instant::now()), flown: Cell::new(0) });
            gtk_drawing_area_set_draw_func(area, draw, Rc::into_raw(sky.clone()) as P, Some(gone));
            sky
        }
    }

    pub fn is_flying(&self) -> bool {
        self.show.borrow().is_flying()
    }
}

fn look() -> Look {
    if unsafe { adw_style_manager_get_dark(adw_style_manager_get_default()) } != 0 { Look::Night } else { Look::Day }
}

unsafe extern "C" fn draw(_: P, cr: P, _: c_int, _: c_int, sky: P) {
    let sky = &*(sky as *const Sky);
    let mut p = sky.picture.borrow_mut();
    sky.show.borrow().draw(&mut p);
    for s in &p.shapes {
        cairo_new_path(cr);
        for (i, at) in p.corners(s).iter().enumerate() {
            if i == 0 { cairo_move_to(cr, at[0], at[1]) } else { cairo_line_to(cr, at[0], at[1]) }
        }
        cairo_close_path(cr);
        let [r, g, b, a] = s.color;
        cairo_set_source_rgba(cr, r, g, b, a);
        cairo_fill(cr);
    }
}

/// Whether anyone would see it, and wants to.
pub fn in_view(b: &Browser) -> bool {
    !theme::calm(b) && unsafe { gtk_window_is_active(b.window) != 0 }
}

/// Past the page it goes, some way or other.
pub fn pass(b: &mut Browser, dice: &mut Dice) {
    set_out(b, |s, room| s.pass(room, dice));
}

/// Something was asked for on the new tab page: by it goes, over the page that's coming.
pub fn fly(b: &mut Browser) {
    if b.settings.flyby && !theme::calm(b) && b.tabs.active_tab().is_some_and(|t| t.url == actions::NEWTAB) {
        set_out(b, |s, room| s.dash(room));
    }
}

fn set_out(b: &mut Browser, how: impl FnOnce(&mut Show, (f64, f64))) {
    let sky = b.ui.sky.get_or_insert_with(Sky::new).clone();
    let flying = sky.is_flying();
    unsafe {
        let stage = b.ui.stage;
        {
            let mut s = sky.show.borrow_mut();
            s.set_look(look());
            how(&mut s, (gtk_widget_get_width(stage) as f64, gtk_widget_get_height(stage) as f64));
        }
        if flying {
            return;
        }
        if gtk_widget_get_parent(sky.area).is_null() {
            gtk_overlay_add_overlay(stage, sky.area);
        }
        sky.flown.set(sky.flown.get() + 1);
        sky.last.set(Instant::now());
        show(sky.area, true);
        gtk_widget_add_tick_callback(sky.area, moved, NULL, None);
    }
}

/// The next frame.
unsafe extern "C" fn moved(area: P, _: P, _: P) -> c_int {
    super::try_with(|b| {
        let Some(sky) = b.ui.sky.as_ref().filter(|s| s.area == area) else { return 0 };
        let now = Instant::now();
        let more = sky.show.borrow_mut().step(now.duration_since(sky.last.replace(now)).as_secs_f64());
        if more {
            gtk_widget_queue_draw(area);
        } else {
            show(area, false);
        }
        more as c_int
    })
    .unwrap_or(1)
}

/// Another tab came to the front: it isn't for that one.
pub fn front_changed(b: &Browser) {
    if let Some(sky) = &b.ui.sky {
        sky.show.borrow_mut().end();
    }
}
