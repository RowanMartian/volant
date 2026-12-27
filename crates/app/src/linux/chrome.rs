//! What's round the page: the address, the tabs and the buttons. At the side
//! they're one under another; along the top they're two rows, the tabs first.
//! They are the same ones, told other places, so changing from one to the other
//! has each of them go from where it was to where it belongs.

use super::board::{natural, Board};
use super::ffi::*;
use super::gtk::{set_class, show};
use super::tabs::{self, Strip};
use super::ui::SIDEBAR_W;
use super::{theme, Browser};
use std::cell::Cell;
use std::rc::Rc;
use volant_core::water::Place;

/// How high the two rows are, with the room round them.
pub const TOP_H: f64 = 94.0;
const EDGE: f64 = 8.0;
/// The middle of what's in the first row, at the side and along the top, and of the second.
const FIRST: f64 = 23.0;
const TABS_Y: f64 = 26.0;
const SECOND: f64 = 68.0;
/// Below this there's no room along the top for Mail, Notes and the Vault.
const CRAMPED: f64 = 640.0;
/// How wide the line about downloads is there.
const SAYS: f64 = 190.0;
/// What's left at the end of the tabs, to take the window by.
const GRIP: f64 = 44.0;

pub struct Parts {
    /// Under everything: the window's taken by it.
    pub handle: P,
    /// The window's own buttons, whichever side the desktop likes them on.
    pub controls: [P; 2],
    pub nav: P,
    pub pill: P,
    pub switcher: P,
    pub new_tab: P,
    pub new_tab_text: P,
    pub close_private: P,
    pub downloads: P,
    pub settings: P,
    pub holder: P,
    pub hide: P,
}

pub struct Chrome {
    pub board: Rc<Board>,
    pub strip: Rc<Strip>,
    parts: Parts,
    top: Cell<bool>,
    /// They're on their way from the side to the top, or back.
    flies: Cell<bool>,
    /// They just got there: the list is where they are now, at once.
    lands: Cell<bool>,
    /// How long the list has room to be, and how long the tabs are: while they
    /// close up it keeps the room, or it would cut them off.
    wide: Cell<(f64, f64)>,
    /// The room there is beside the page or above it: the window's, if it's in there and not over it.
    window: Cell<Option<(f64, f64)>>,
}

impl Chrome {
    pub fn new(parts: Parts) -> Rc<Self> {
        let (board, strip) = (Board::new(), Strip::new());
        for w in [parts.handle, parts.controls[0], parts.controls[1], parts.nav, parts.pill, parts.switcher, parts.new_tab, parts.close_private, strip.scroll, parts.downloads, parts.settings, parts.holder, parts.hide] {
            board.add(w);
        }
        let me = Rc::new(Self { board, strip, parts, top: Cell::new(false), flies: Cell::new(false), lands: Cell::new(false), wide: Cell::default(), window: Cell::new(None) });
        let it = Rc::downgrade(&me);
        me.board.plan(move |b, w, h| if let Some(me) = it.upgrade() { me.place(b, w, h) });
        for b in [&me.board, &me.strip.board] {
            let it = Rc::downgrade(&me);
            b.when_still(move || if let Some(me) = it.upgrade() { me.look() });
        }
        let it = Rc::downgrade(&me);
        me.board.when_moved(move || {
            if it.upgrade().is_some_and(|me| me.grows().is_some()) {
                super::try_with(|b| super::switcher::update(b));
            }
        });
        me.dress(false);
        me
    }

    pub fn is_top(&self) -> bool {
        self.top.get()
    }

    pub fn flies(&self) -> bool {
        self.flies.get()
    }

    /// How wide the switcher is this moment, on its way to the side: there's more room for it with every step.
    pub fn grows(&self) -> Option<f64> {
        (self.flies.get() && !self.top.get()).then(|| self.board.at(self.parts.switcher).map_or(0.0, |p| p.w))
    }

    /// The window's room, for as long as this is beside the page or above it.
    pub fn within(&self, window: Option<(f64, f64)>) {
        self.window.set(window);
    }

    /// What's in it changed: it's all given its place again, each going there.
    pub fn change(&self) {
        self.board.change();
        self.strip.board.change();
    }

    /// The words and sizes that go with it.
    fn dress(&self, top: bool) {
        self.top.set(top);
        set_class(self.board.root, "along-top", top);
        show(self.parts.new_tab_text, !top);
        self.board.show(self.parts.hide, !top);
        unsafe { gtk_widget_set_can_target(self.parts.hide, !top as i32) };
        if top { self.board.ask(340.0, TOP_H) } else { self.board.ask(SIDEBAR_W, 280.0) }
    }

    /// Has it all at the side, or along the top.
    pub fn turn(&self, b: &Browser, top: bool, glides: bool) {
        if self.top.get() == top {
            return;
        }
        if !glides || !theme::lively(b) {
            self.flies.set(false);
            self.dress(top);
            self.strip.turn(top);
            return self.board.jump();
        }
        let list = self.board.at(self.strip.scroll).unwrap_or_default();
        self.dress(top);
        if self.flies.replace(true) {
            // It turns round where it is.
            self.strip.lift(top, (0.0, 0.0));
        } else {
            self.strip.lift(top, (list.x, list.y));
        }
        let p = &self.parts;
        for (i, w) in [p.nav, p.pill, p.switcher, p.new_tab].into_iter().enumerate() {
            self.board.wait(w, 0.012 * i as f64);
        }
        // (From one corner to the other: right over the page isn't their way.)
        for w in [p.settings, p.holder, p.downloads, p.controls[0], p.controls[1]] {
            self.board.hop(w, 0.0, if top { 12.0 } else { -12.0 });
        }
        self.board.expect();
        self.board.change();
    }

    /// Something came to a rest: once it all has, the flight's over.
    fn look(&self) {
        if self.board.is_moving() || self.strip.is_moving() {
            return;
        }
        let (wide, long) = self.wide.get();
        if wide > long {
            self.wide.set((long, long));
            self.board.change();
        }
        if !self.flies.get() {
            return;
        }
        super::later(|| {
            super::with(|b| {
                let me = b.ui.chrome.clone();
                if me.flies.get() && !me.board.is_moving() && !me.strip.is_moving() {
                    me.flies.set(false);
                    me.lands.set(true);
                    me.strip.land();
                    me.board.expect();
                    me.board.change();
                    b.ui.panel.rest();
                    super::switcher::update(b);
                    super::ui::scroll_to_active(b);
                }
            })
        });
    }

    fn place(&self, b: &Board, w: f64, h: f64) {
        let (w, h) = self.window.get().unwrap_or((w, h));
        if self.top.get() { self.along(b, w, h) } else { self.beside(b, w, h) }
    }

    /// The list of tabs goes there; in a flight it's all of the window, and that's where its corner will be.
    fn list(&self, b: &Board, at: Place, w: f64, h: f64) {
        if self.flies.get() {
            self.strip.aim(at.x, at.y);
            b.put(self.strip.scroll, Place::new(0.0, 0.0, w.max(at.w), h));
        } else if self.lands.replace(false) {
            b.put(self.strip.scroll, at);
        } else {
            b.move_to(self.strip.scroll, at);
        }
    }

    fn beside(&self, b: &Board, whole: f64, h: f64) {
        let (p, w) = (&self.parts, SIDEBAR_W);
        let mid = |x: f64, y: f64, (w, h): (f64, f64)| Place::new(x, (y - h / 2.0).round(), w, h);
        b.set(p.handle, Place::new(0.0, 0.0, w, FIRST * 2.0));
        let mut x = 6.0;
        for c in p.controls {
            let n = natural(c);
            b.set(c, mid(x, FIRST, n));
            x += n.0 + 6.0;
        }
        let n = natural(p.nav);
        b.set(p.nav, mid(w - 6.0 - n.0, FIRST, n));
        let wide = w - EDGE * 2.0;
        b.set(p.pill, Place::new(EDGE, 48.0, wide, 36.0));
        b.set(p.switcher, Place::new(EDGE, 90.0, wide, 34.0));
        let all = natural(p.close_private);
        let less = if all.0 > 0.0 { all.0 + 4.0 } else { 0.0 };
        b.set(p.new_tab, Place::new(EDGE, 130.0, wide - less, 34.0));
        b.set(p.close_private, mid(w - EDGE - all.0, 147.0, all));
        let foot = h - 25.0;
        let n = natural(p.settings);
        b.set(p.settings, mid(EDGE, foot, n));
        let n = natural(p.holder);
        b.show(p.holder, true);
        unsafe { gtk_widget_set_can_target(p.holder, 1) };
        b.set(p.holder, mid(((w - n.0) / 2.0).round(), foot, n));
        let n = natural(p.hide);
        b.set(p.hide, mid(w - EDGE - n.0, foot, n));
        let says = natural(p.downloads).1;
        b.set(p.downloads, Place::new(EDGE, h - 46.0 - says, wide, says));
        self.strip.fit(0.0);
        self.list(b, Place::new(0.0, 168.0, w, (h - 46.0 - says - 168.0).max(40.0)), whole, h);
    }

    fn along(&self, b: &Board, w: f64, h: f64) {
        let p = &self.parts;
        let mid = |x: f64, y: f64, (w, h): (f64, f64)| Place::new(x.round(), (y - h / 2.0).round(), w, h);
        b.set(p.handle, Place::new(0.0, 0.0, w, TOP_H));
        // The tabs, between the window's buttons.
        let (first, last) = (natural(p.controls[0]), natural(p.controls[1]));
        b.set(p.controls[0], mid(6.0, TABS_Y, first));
        b.set(p.controls[1], mid(w - 6.0 - last.0, TABS_Y, last));
        let mut x = if first.0 > 0.0 { 6.0 + first.0 + 10.0 } else { EDGE };
        let n = natural(p.switcher);
        b.set(p.switcher, Place::new(x, TABS_Y - 17.0, n.0, 34.0));
        x += n.0 + 10.0;
        let mut end = w - if last.0 > 0.0 { 6.0 + last.0 + 8.0 } else { EDGE };
        let n = natural(p.close_private);
        b.set(p.close_private, mid(end - n.0, TABS_Y, n));
        end -= n.0 + GRIP;
        let plus = natural(p.new_tab);
        let room = (end - x - plus.0 - 4.0).max(60.0).floor();
        let long = self.strip.fit(room).min(room);
        let high = tabs::HIGH;
        let wide = self.wide.get().0.max(long).min(room);
        self.wide.set((wide, long));
        self.list(b, Place::new(x, TABS_Y - high / 2.0, wide, high), w, h);
        b.set(p.new_tab, Place::new(x + long + 4.0, TABS_Y - 17.0, plus.0, 34.0));
        // The address, between the buttons.
        let n = natural(p.nav);
        b.set(p.nav, mid(EDGE, SECOND, n));
        let from = EDGE + n.0 + EDGE;
        let n = natural(p.settings);
        let mut to = w - EDGE - n.0;
        b.set(p.settings, mid(to, SECOND, n));
        // (It isn't up here: it stays where it was, and can't be seen.)
        let n_hide = natural(p.hide);
        b.set(p.hide, mid(SIDEBAR_W - EDGE - n_hide.0, h - 25.0, n_hide));
        let n = natural(p.holder);
        let fits = w >= CRAMPED;
        b.show(p.holder, fits);
        unsafe { gtk_widget_set_can_target(p.holder, fits as i32) };
        if n.0 > 0.0 && fits {
            to -= n.0 + EDGE;
        }
        b.set(p.holder, mid(to, SECOND, n));
        let says = natural(p.downloads);
        if says.0 > 0.0 {
            to -= SAYS.min((to - from) / 2.0) + EDGE;
        }
        b.set(p.downloads, mid(to, SECOND, (SAYS, says.1)));
        b.set(p.pill, Place::new(from, SECOND - 18.0, to - EDGE - from, 36.0));
    }

    /// Everything's where it belongs, and still (for the smoke test).
    pub fn is_right(&self) -> bool {
        !self.flies.get() && !self.board.is_moving() && self.strip.is_right()
    }

    /// The list is as wide as the window, for tabs to fly anywhere in it (for the smoke test).
    pub fn is_open(&self) -> bool {
        self.window.get().is_some_and(|(w, _)| self.board.at(self.strip.scroll).is_some_and(|p| p.w >= w))
    }

    /// Where the address and the first tab are this moment (for the smoke test).
    pub fn seen(&self) -> (Place, Place) {
        (self.board.at(self.parts.pill).unwrap_or_default(), self.strip.seen().first().copied().unwrap_or_default())
    }
}
