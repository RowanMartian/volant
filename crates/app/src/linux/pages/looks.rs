//! How Volant looks, to choose from small windows.

use crate::os::board::Board;
use crate::os::ffi::*;
use crate::os::gtk::{self, add, class, column, row, set_class, words, CENTER};
use crate::os::water::{self, Ink};
use crate::os::{after, Browser};
use crate::shared::pages::handle;
use std::cell::Cell;
use std::ffi::{c_double, CStr};
use std::rc::Rc;
use volant_core::store::Appearance;
use volant_core::water::Place;

const KEY: &CStr = c"volant-small-window";

struct Small {
    board: Rc<Board>,
    /// How big all of it is, and from where to where of that this is.
    size: (f64, f64),
    part: (f64, f64),
    /// It has its tabs along the top; and what it shows this moment.
    top: Cell<bool>,
    shows: Cell<bool>,
    page: P,
    address: P,
    tabs: [P; 3],
}

impl Small {
    fn new(top: bool, size: (f64, f64), part: (f64, f64), look: &str) -> Rc<Self> {
        let board = Board::new();
        class(board.root, "small-window");
        if !look.is_empty() {
            class(board.root, look);
        }
        let bit = |name: &str| {
            let w = row(0);
            class(w, name);
            board.add(w);
            w
        };
        let me = Rc::new(Self { size, part, top: Cell::new(top), shows: Cell::new(top), page: bit("leaf"), address: bit("bit"), tabs: [bit("bit lit"), bit("bit"), bit("bit")], board });
        me.board.ask((part.1 - part.0) * size.0, size.1);
        unsafe {
            gtk_widget_set_overflow(me.board.root, 1);
            gtk_widget_set_halign(me.board.root, CENTER);
        }
        let it = Rc::downgrade(&me);
        me.board.plan(move |b, _, _| if let Some(me) = it.upgrade() { me.place(b) });
        me
    }

    fn place(&self, b: &Board) {
        let (top, (w, h), from) = (self.shows.get(), self.size, self.part.0 * self.size.0);
        // (Drawn for one that's 132 wide.)
        let k = w / 132.0;
        let put = |v: P, x: f64, y: f64, wide: f64, high: f64| b.set(v, Place::new(x - from, y, wide, high));
        let (gap, bar, long) = (6.0 * k, 8.0 * k, 34.0 * k);
        if top {
            put(self.page, gap, 32.0 * k, w - gap * 2.0, h - 38.0 * k);
            put(self.address, gap, 19.0 * k, w - gap * 2.0, bar);
        } else {
            put(self.page, 46.0 * k, gap, w - 52.0 * k, h - gap * 2.0);
            put(self.address, gap, gap, long, bar);
        }
        for (i, t) in self.tabs.into_iter().enumerate() {
            let i = i as f64;
            if top { put(t, gap + i * 38.0 * k, gap, long, bar) } else { put(t, gap, (22.0 + i * 12.0) * k, long, bar) }
        }
    }

    /// Everything in it goes to where it should be, the address first.
    fn go(&self, top: bool) {
        self.shows.set(top);
        for (i, w) in [self.address, self.tabs[0], self.tabs[1], self.tabs[2]].into_iter().enumerate() {
            self.board.wait(w, i as f64 * 0.03);
        }
        self.board.change();
    }

    /// From the other's places to its own.
    fn play(self: &Rc<Self>) {
        if water::is_calm() || self.board.is_moving() {
            return;
        }
        self.shows.set(!self.top.get());
        self.board.jump();
        let me = self.clone();
        after(0.18, move || me.go(me.top.get()));
    }

    /// The real one has its tabs there now.
    fn tell(&self, top: bool) {
        if self.top.replace(top) != top {
            self.go(top);
        }
    }
}

/// Cards beside each other on one plate, for one of them to be chosen.
fn row_of(cards: &[P]) -> P {
    let pool = water::marked_row(4, Ink::Accent(0.22), 12.0);
    class(pool.root, "looks");
    unsafe { gtk_box_set_homogeneous(pool.root, 1) };
    add(pool.root, cards);
    water::follow(&pool, cards);
    pool.root
}

fn card(picture: P, name: &str, sub: &str, f: impl Fn(&mut Browser) + 'static) -> P {
    let all = column(2);
    let (name, sub) = (words(name, "heading"), words(sub, "caption dim-label"));
    for l in [name, sub] {
        unsafe {
            gtk_label_set_xalign(l, 0.5);
            gtk_label_set_justify(l, 2);
        }
    }
    unsafe {
        gtk_widget_set_margin_top(name, 8);
        gtk_widget_set_halign(all, CENTER);
    }
    add(all, &[picture, name, sub]);
    let card = gtk::button(all, "");
    class(card, "flat look");
    unsafe { gtk_widget_set_valign(card, 0) };
    gtk::when_clicked(card, f);
    card
}

/// Where the tabs go. With the pointer on one, its tabs go there from the other's
/// places, as they do in the real one.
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
        let cards = [(false, "At the Side", "Long titles, room for dozens"), (true, "Along the Top", "The whole width for the page")].map(|(top, name, sub)| {
            let small = Small::new(top, (132.0, 86.0), (0.0, 1.0), "");
            let card = card(small.board.root, name, sub, move |b| {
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
        let me = Self { root: row_of(&cards), cards };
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

/// Light, dark, or as the desktop is: some of each. The small windows have their tabs
/// where the real one has.
pub struct Shades {
    pub root: P,
    cards: [P; 3],
    small: [Rc<Small>; 4],
}

const SHADES: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];

impl Shades {
    pub fn new(b: &Browser) -> Self {
        const SIZE: (f64, f64) = (84.0, 56.0);
        const HALF: f64 = 0.64;
        let small = [((0.0, HALF), "light first-half"), ((HALF, 1.0), "dark second-half"), ((0.0, 1.0), "light"), ((0.0, 1.0), "dark")].map(|(part, look)| Small::new(b.settings.top, SIZE, part, look));
        let both = row(0);
        unsafe { gtk_widget_set_halign(both, CENTER) };
        add(both, &[small[0].board.root, small[1].board.root]);
        let pictures = [both, small[2].board.root, small[3].board.root];
        let mut names = [("Auto", "As the desktop is"), ("Light", "Always"), ("Dark", "Always")].into_iter().zip(pictures);
        let cards = SHADES.map(|a| {
            let ((name, sub), picture) = names.next().expect("as many");
            card(picture, name, sub, move |b| {
                if b.settings.appearance != a {
                    handle(b, None, "set", &format!("appearance={}", a.as_str()));
                }
            })
        });
        let me = Self { root: row_of(&cards), cards, small };
        me.tell(b);
        me
    }

    /// Which it is now, and where the tabs are.
    pub fn tell(&self, b: &Browser) {
        for (w, a) in self.cards.into_iter().zip(SHADES) {
            set_class(w, "on", b.settings.appearance == a);
        }
        self.small.iter().for_each(|s| s.tell(b.settings.top));
    }
}

/// Which of Mail, Notes and the Vault have a button in the window: each is on or off.
pub struct Haves {
    pub root: P,
    all: [(P, P); 3],
}

impl Haves {
    pub fn new(b: &Browser) -> Self {
        use crate::shared::places::{shown, PLACES};
        let root = row(4);
        class(root, "looks");
        unsafe { gtk_box_set_homogeneous(root, 1) };
        let mut n = 0..3;
        let all = [("mail-unread", "bar_mail"), ("document-edit", "bar_notes"), ("system-lock-screen", "bar_vault")].map(|(picture, key)| {
            let i = n.next().unwrap_or(0);
            let col = column(2);
            let (name, says) = (words(PLACES[i].name, "heading"), words("", "caption dim-label"));
            let picture = gtk::icon(picture, 20);
            unsafe {
                gtk_label_set_xalign(name, 0.5);
                gtk_label_set_xalign(says, 0.5);
                gtk_widget_set_margin_bottom(picture, 6);
                gtk_widget_set_halign(col, CENTER);
            }
            add(col, &[picture, name, says]);
            let w = gtk::button(col, &format!("Always at {}", PLACES[i].url));
            class(w, "flat look have");
            gtk::when_clicked(w, move |b| {
                let on = !shown(b)[i];
                handle(b, None, "set", &format!("{key}={}", on as u8));
                crate::shared::pages::tell(b, super::News::Bar);
            });
            add(root, &[w]);
            (w, says)
        });
        let me = Self { root, all };
        me.tell(b);
        me
    }

    pub fn tell(&self, b: &Browser) {
        for ((w, says), on) in self.all.into_iter().zip(crate::shared::places::shown(b)) {
            set_class(w, "on", on);
            gtk::set_text(says, if on { "Shown" } else { "Hidden" });
        }
    }
}
