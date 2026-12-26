//! The page, and what's beside it or above it, coming and going. They're pushed
//! along together: the page gets the size it will have once, at the end that's
//! out of sight, and not a new one for every step of the way (each would have
//! the website laid out again). The strip for when there's nothing but the page
//! comes with it. Sent back on the way, it turns round where it is.
//!
//! In a narrow window what's at the side lies over the page, and libadwaita moves it.

use super::board::{natural, Board};
use super::chrome::{Chrome, TOP_H};
use super::ffi::*;
use super::gtk::{class, set_class, show};
use super::ui::SIDEBAR_W;
use super::{theme, Browser};
use std::cell::Cell;

use std::rc::Rc;
use volant_core::water::Place;

pub struct Panel {
    split: P,
    pub board: Rc<Board>,
    chrome: Rc<Chrome>,
    strip: P,
    stage: P,
    /// It's there, or on its way; there's the strip; and the page has the whole window.
    there: Cell<bool>,
    alone: Cell<bool>,
    full: Cell<bool>,
    /// How big the page is on the way: as big as it was or will be, whichever's more.
    grand: Cell<Option<(f64, f64)>>,
}

const EDGE: f64 = 8.0;

impl Panel {
    pub fn new(split: P, strip: P, stage: P, chrome: Rc<Chrome>) -> Rc<Self> {
        let (board, side) = (Board::new(), chrome.board.root);
        unsafe {
            // (It goes from one place to the other: it has to be somebody's all the while.)
            g_object_ref_sink(side);
            gtk_widget_set_hexpand(board.root, 1);
            gtk_widget_set_vexpand(board.root, 1);
            adw_overlay_split_view_set_content(split, board.root);
        }
        class(side, "sidebar-pane");
        for w in [strip, stage, side] {
            board.add(w);
        }
        let me = Rc::new(Self { split, board, chrome, strip, stage, there: Cell::new(true), alone: Cell::new(false), full: Cell::new(false), grand: Cell::new(None) });
        let it = Rc::downgrade(&me);
        me.board.plan(move |b, w, h| if let Some(me) = it.upgrade() { me.place(b, w, h) });
        let it = Rc::downgrade(&me);
        me.board.when_still(move || if let Some(me) = it.upgrade() { me.rest() });
        me
    }

    fn is_beside(&self) -> bool {
        self.board.has(self.chrome.board.root)
    }

    /// Puts what's at the side over the page, for libadwaita to move, or beside it.
    pub fn lay(&self, over: bool) {
        let side = self.chrome.board.root;
        set_class(side, "over", over);
        if over != self.is_beside() {
            return;
        }
        unsafe {
            if over {
                self.board.take(side);
                self.chrome.within(None);
                show(side, true);
                adw_overlay_split_view_set_sidebar(self.split, side);
            } else {
                adw_overlay_split_view_set_sidebar(self.split, NULL);
                self.board.add(side);
            }
        }
    }

    /// Where the page belongs.
    fn page(&self, w: f64, h: f64) -> Place {
        let strip = natural(self.strip).1;
        let (x, y, r) = match (self.full.get(), self.there.get(), self.chrome.is_top()) {
            (true, ..) => (0.0, 0.0, 0.0),
            (_, true, false) if self.is_beside() => (SIDEBAR_W, EDGE, EDGE),
            (_, true, true) => (EDGE, TOP_H, EDGE),
            _ => (EDGE, if self.alone.get() { strip.max(EDGE) } else { EDGE }, EDGE),
        };
        Place::new(x, y, w - x - r, h - y - r)
    }

    fn place(&self, b: &Board, w: f64, h: f64) {
        let mut page = self.page(w, h);
        if let Some((gw, gh)) = self.grand.get() {
            (page.w, page.h) = (gw.max(page.w), gh.max(page.h));
        }
        b.move_to(self.stage, page);
        b.set(self.strip, Place::new(0.0, 0.0, w, natural(self.strip).1));
        b.show(self.strip, self.alone.get());
        if self.is_beside() {
            let (side, top, there) = (self.chrome.board.root, self.chrome.is_top(), self.there.get());
            self.chrome.within(Some((w, h)));
            if self.chrome.flies() {
                b.put(side, Place::new(0.0, 0.0, w, h));
            } else if top {
                b.move_to(side, Place::new(0.0, if there { 0.0 } else { -TOP_H }, w, TOP_H));
            } else {
                b.move_to(side, Place::new(if there { 0.0 } else { -SIDEBAR_W }, 0.0, SIDEBAR_W, h));
            }
        }
    }

    /// The page keeps the bigger of the sizes it has and will have, till it's there.
    fn set_off(&self) {
        let (now, (w, h)) = (self.board.at(self.stage).unwrap_or_default(), self.board.room());
        let to = self.page(w, h);
        self.grand.set(Some((now.w.max(to.w), now.h.max(to.h))));
        if self.is_beside() {
            show(self.chrome.board.root, true);
        }
        show(self.strip, true);
        self.board.change();
    }

    /// Everything's there: what can't be seen is away.
    pub fn rest(&self) {
        if self.chrome.flies() || self.board.is_moving() {
            return;
        }
        self.grand.set(None);
        if self.is_beside() {
            show(self.chrome.board.root, self.there.get());
        }
        show(self.strip, self.alone.get());
        self.board.change();
    }
}

/// Whether what's round the page is there, or on its way.
pub fn is_shown(b: &Browser) -> bool {
    let p = &b.ui.panel;
    if p.is_beside() { p.there.get() } else { unsafe { adw_overlay_split_view_get_show_sidebar(p.split) != 0 } }
}

/// Has it there or not, at the side or along the top, and the strip. `glides`: it's seen getting there.
pub fn set(b: &Browser, there: bool, top: bool, strip: bool, full: bool, glides: bool) {
    let p = &b.ui.panel;
    let glides = glides && theme::lively(b) && unsafe { gtk_widget_get_mapped(p.split) } != 0;
    let turns = p.chrome.is_top() != top;
    if (p.there.get(), p.alone.get(), p.full.get()) == (there, strip, full) && !turns {
        return;
    }
    // (Out of sight, it's turned at once.)
    let seen = p.there.get() && there;
    p.there.set(there);
    p.alone.set(strip);
    p.full.set(full);
    p.chrome.turn(b, top, glides && seen);
    if turns && !seen {
        let away = if top { Place::new(0.0, -TOP_H, p.board.room().0, TOP_H) } else { Place::new(-SIDEBAR_W, 0.0, SIDEBAR_W, p.board.room().1) };
        p.board.put(p.chrome.board.root, away);
    }
    if glides {
        p.set_off();
    } else {
        p.board.jump();
        p.rest();
    }
}

/// How much of it is there this moment, from 0 to 1 (for the smoke test).
pub fn seen(b: &Browser) -> f64 {
    let p = &b.ui.panel;
    let at = p.board.at(p.chrome.board.root).unwrap_or_default();
    1.0 + if p.chrome.is_top() { at.y / TOP_H } else { at.x / SIDEBAR_W }
}

