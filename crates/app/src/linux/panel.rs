//! The sidebar, coming and going. It and the page beside it are one sheet that's
//! pushed along: the page gets the width it will have once, at the end that's out
//! of sight, and not a new one for every step of the way (each would have the
//! website laid out again). The strip for when there's no sidebar comes with it.
//! Sent back on the way, it turns round where it is.
//!
//! In a narrow window the sidebar lies over the page, and libadwaita moves it.

use super::ffi::*;
use super::gtk::{self, class, set_class, show};
use super::ui::SIDEBAR_W;
use super::water::Slide;
use super::{theme, Browser};
use std::cell::Cell;
use std::ffi::c_int;
use std::rc::Rc;
use std::time::Instant;
use volant_core::water::{Spring, PANEL};

pub struct Panel {
    split: P,
    /// The sidebar and the page beside each other. In a narrow window there's only the page here.
    both: P,
    strip: P,
    stage: P,
    /// Round the sidebar, round the page with its strip, and round the page.
    side: Rc<Slide>,
    main: Rc<Slide>,
    page: Rc<Slide>,
    /// 1 while the sidebar's there, 0 while it isn't.
    there: Cell<Spring>,
    last: Cell<Option<Instant>>,
    /// How much higher the page is beside the sidebar than under the strip.
    rise: Cell<f64>,
}

/// The edge round the page.
const EDGE: f64 = 8.0;

impl Panel {
    pub fn new(split: P, strip: P, stage: P, [side, main, page]: [Rc<Slide>; 3]) -> Self {
        let both = gtk::row(0);
        unsafe {
            // (It goes from one place to the other: it has to be somebody's all the while.)
            g_object_ref(side.root);
            gtk_widget_set_size_request(side.root, SIDEBAR_W as c_int, -1);
            gtk_widget_set_hexpand(side.root, 0);
            gtk_widget_set_hexpand(main.root, 1);
        }
        class(side.root, "sidebar-pane");
        gtk::add(both, &[side.root, main.root]);
        unsafe { adw_overlay_split_view_set_content(split, both) };
        Self { both, split, strip, stage, side, main, page, there: Cell::new(Spring::new(1.0)), last: Cell::new(None), rise: Cell::new(0.0) }
    }

    fn is_beside(&self) -> bool {
        unsafe { gtk_widget_get_parent(self.side.root) == self.both }
    }

    fn is_moving(&self) -> bool {
        self.last.get().is_some()
    }

    /// Puts the sidebar over the page, for libadwaita to move, or beside it.
    pub fn lay(&self, over: bool) {
        let side = self.side.root;
        unsafe {
            if over == (gtk_widget_get_parent(side) != self.both) {
                return;
            }
            if over {
                gtk_box_remove(self.both, side);
                show(side, true);
                adw_overlay_split_view_set_sidebar(self.split, side);
            } else {
                adw_overlay_split_view_set_sidebar(self.split, NULL);
                gtk_box_prepend(self.both, side);
            }
        }
    }

    /// Everything's where it belongs, with the strip or without.
    fn rest(&self, there: bool, strip: bool) {
        self.last.set(None);
        self.there.set(Spring::new(there as u8 as f64));
        for s in [&self.side, &self.main, &self.page] {
            s.to(0.0, 0.0);
        }
        if self.is_beside() {
            show(self.side.root, there);
        }
        show(self.strip, strip);
        unsafe { gtk_widget_set_opacity(self.strip, 1.0) };
        set_class(self.stage, "alone", strip);
        set_class(self.main.root, "held", false);
    }

    /// Where everything is this moment, on the way.
    fn place(&self) {
        let p = self.there.get().at;
        self.side.to(-SIDEBAR_W * (1.0 - p), 0.0);
        self.main.to(-SIDEBAR_W * (1.0 - p), 0.0);
        self.page.to(-EDGE * p, -self.rise.get() * p);
        // (It's under the page for most of the way.)
        unsafe { gtk_widget_set_opacity(self.strip, (1.0 - p).powi(2)) };
    }

    /// One frame. False once it's there.
    fn step(&self) -> bool {
        let Some(last) = self.last.get() else { return false };
        let now = Instant::now();
        self.last.set(Some(now));
        let mut s = self.there.get();
        // (Not all at once after a frame that took long.)
        s.step(now.duration_since(last).as_secs_f64().min(0.05), PANEL);
        self.there.set(s);
        if s.is_still(0.003) {
            self.rest(s.to == 1.0, s.to == 0.0);
            return false;
        }
        self.place();
        true
    }
}

unsafe extern "C" fn stepped(_: P, _: P, _: P) -> c_int {
    super::try_with(|b| b.ui.panel.step()).unwrap_or(true) as c_int
}

/// Whether the sidebar's there, or on its way.
pub fn is_shown(b: &Browser) -> bool {
    let p = &b.ui.panel;
    if p.is_beside() { p.there.get().to == 1.0 } else { unsafe { adw_overlay_split_view_get_show_sidebar(p.split) != 0 } }
}

/// Has the sidebar there or not, and the strip. `glides`: it's seen getting there.
pub fn set(b: &Browser, there: bool, strip: bool, glides: bool) {
    let p = &b.ui.panel;
    if !glides || !theme::lively(b) || unsafe { gtk_widget_get_mapped(p.split) } == 0 {
        return p.rest(there, strip);
    }
    let mut s = p.there.get();
    if s.to == there as u8 as f64 {
        // It's there, or on its way.
        return if p.is_moving() { () } else { p.rest(there, strip) };
    }
    s.to = there as u8 as f64;
    p.there.set(s);
    if p.is_moving() {
        return;
    }
    show(p.side.root, true);
    show(p.strip, true);
    set_class(p.stage, "alone", true);
    set_class(p.main.root, "held", true);
    let mut high = 0;
    unsafe { gtk_widget_measure(p.strip, 1, -1, &mut high, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
    p.rise.set(high as f64 - EDGE);
    p.last.set(Some(Instant::now()));
    p.place();
    unsafe { gtk_widget_add_tick_callback(p.split, stepped, NULL, None) };
}

/// How far the sidebar is there this moment, from 0 to 1 (for the smoke test).
pub fn seen(b: &Browser) -> f64 {
    b.ui.panel.there.get().at
}
