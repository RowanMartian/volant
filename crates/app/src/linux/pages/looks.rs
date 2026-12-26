//! Where the tabs go, to choose from two small windows. With the pointer on one
//! its tabs go there from the other's places, as they do in the real one.

use crate::os::board::Board;
use crate::os::ffi::*;
use crate::os::gtk::{self, add, class, column, row, set_class, words, CENTER};
use crate::os::water::{self, Ink};
use crate::os::{after, Browser};
use crate::shared::pages::handle;
use std::cell::Cell;
use std::ffi::{c_double, CStr};
use std::rc::Rc;
use volant_core::water::Place;

/// How big a small window is.
const SMALL: (f64, f64) = (132.0, 86.0);
const KEY: &CStr = c"volant-small-window";

struct Small {
    board: Rc<Board>,
    /// It's the one with its tabs along the top; and what it shows this moment.
    top: bool,
    shows: Cell<bool>,
    page: P,
    address: P,
    tabs: [P; 3],
}

impl Small {
    fn new(top: bool) -> Rc<Self> {
        let board = Board::new();
        class(board.root, "small-window");
        let bit = |name: &str| {
            let w = row(0);
            class(w, name);
            board.add(w);
            w
        };
        let me = Rc::new(Self { top, shows: Cell::new(top), page: bit("leaf"), address: bit("bit"), tabs: [bit("bit lit"), bit("bit"), bit("bit")], board });
        me.board.ask(SMALL.0, SMALL.1);
        unsafe { gtk_widget_set_overflow(me.board.root, 1) };
        let it = Rc::downgrade(&me);
        me.board.plan(move |b, w, h| if let Some(me) = it.upgrade() { me.place(b, w, h) });
        me
    }

    fn place(&self, b: &Board, w: f64, h: f64) {
        let top = self.shows.get();
        let (page, address) = if top { (Place::new(6.0, 32.0, w - 12.0, h - 38.0), Place::new(6.0, 19.0, w - 12.0, 8.0)) } else { (Place::new(46.0, 6.0, w - 52.0, h - 12.0), Place::new(6.0, 6.0, 34.0, 8.0)) };
        b.set(self.page, page);
        b.set(self.address, address);
        for (i, t) in self.tabs.into_iter().enumerate() {
            let i = i as f64;
            b.set(t, if top { Place::new(6.0 + i * 38.0, 6.0, 34.0, 8.0) } else { Place::new(6.0, 22.0 + i * 12.0, 34.0, 8.0) });
        }
    }

    /// From the other's places to its own.
    fn play(self: &Rc<Self>) {
        if water::is_calm() || self.board.is_moving() {
            return;
        }
        self.shows.set(!self.top);
        self.board.jump();
        let me = self.clone();
        after(0.18, move || {
            me.shows.set(me.top);
            for (i, w) in [me.address, me.tabs[0], me.tabs[1], me.tabs[2]].into_iter().enumerate() {
                me.board.wait(w, i as f64 * 0.03);
            }
            me.board.change();
        });
    }
}

pub struct Looks {
    pub root: P,
    cards: [P; 2],
}

impl Looks {
    pub fn new(b: &Browser) -> Self {
        unsafe extern "C" fn over(_: P, _: c_double, _: c_double, small: P) {
            let small = small as *const Small;
            Rc::increment_strong_count(small);
            Rc::from_raw(small).play();
        }
        unsafe extern "C" fn gone(p: P) {
            drop(Rc::from_raw(p as *const Small));
        }
        let pool = water::marked_row(8, Ink::Accent(0.22), 14.0);
        class(pool.root, "looks");
        unsafe { gtk_widget_set_halign(pool.root, CENTER) };
        let cards = [(false, "At the Side", "Long titles, room for dozens"), (true, "Along the Top", "The whole width for the page")].map(|(top, name, sub)| {
            let small = Small::new(top);
            let all = column(2);
            let (name, sub) = (words(name, "heading"), words(sub, "caption dim-label"));
            for l in [name, sub] {
                unsafe {
                    gtk_label_set_xalign(l, 0.5);
                    gtk_label_set_justify(l, 2);
                }
            }
            unsafe { gtk_widget_set_margin_top(name, 8) };
            add(all, &[small.board.root, name, sub]);
            let card = gtk::button(all, "");
            class(card, "flat look");
            gtk::when_clicked(card, move |b| {
                if b.settings.top != top {
                    handle(b, None, "set", if top { "tabs=top" } else { "tabs=side" });
                }
            });
            unsafe {
                let m = gtk_event_controller_motion_new();
                on(m, "enter", over as *const (), Rc::as_ptr(&small) as usize as u64);
                gtk_widget_add_controller(card, m);
                g_object_set_data_full(card, KEY.as_ptr(), Rc::into_raw(small) as P, Some(gone));
            }
            card
        });
        add(pool.root, &cards);
        let me = Self { root: pool.root, cards };
        me.tell(b);
        me
    }

    /// Which it is now.
    pub fn tell(&self, b: &Browser) {
        for (w, top) in self.cards.into_iter().zip([false, true]) {
            set_class(w, "on", b.settings.top == top);
        }
    }
}
