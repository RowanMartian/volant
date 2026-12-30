//! What's around the tabs: the buttons, the address, the switcher, and Mail,
//! Notes and the Vault. With the tabs at the side they're above and below them.
//! With the tabs along the top they're in two rows: the switcher and the tabs
//! beside the window's own buttons, and the rest below that. It's the same views
//! in both, which fly from where they were to where they are.

use super::ui::{self, Ui, CLOSE_ALL, HOLDER_STEP, INSET, NEW_TAB, SIDEBAR_W};
use super::views::Hit;
use super::{anim, command, lights, rect, sheet, switcher, tabs, Browser};
use crate::shared::pages::{tell, News};
use crate::shared::places;
use objc2::rc::Retained;
use objc2::Message;
use objc2_app_kit::{NSAutoresizingMaskOptions, NSView, NSWindowStyleMask};
use objc2_foundation::NSRect;
use std::cell::Cell;
use volant_core::water::{OPEN, PANEL};

/// How high the two rows are, together with what's around them.
pub const TOP_H: f64 = 92.0;
/// Where the first row's smaller things are, level with the window's buttons.
pub const LEVEL: f64 = 12.0;
/// The button for a new tab after the last one.
pub const PLUS: f64 = 30.0;
/// The second row: from where its buttons and its address start, and how far from the edge.
const ROW: f64 = 52.0;
const ADDRESS: f64 = 108.0;
const EDGE: f64 = 10.0;
/// How wide the line about a download is there.
const SAYS: f64 = 170.0;

/// Going from one layout to the other.
#[derive(Default)]
pub struct Bar {
    /// The layout that's on the screen, or that everything flies to.
    is: Cell<Option<bool>>,
    flies: Cell<bool>,
    /// Which time this is.
    turn: Cell<u32>,
}

impl Bar {
    pub fn turn(&self) -> u32 {
        self.turn.get()
    }
}

thread_local! {
    /// The same, for the views, which are asked while the browser's busy.
    static TOP: Cell<bool> = const { Cell::new(false) };
}

pub fn is_top() -> bool {
    TOP.with(|t| t.get())
}

pub fn flies(b: &Browser) -> bool {
    b.ui.bar.flies.get()
}

/// Whether there's something to say about a download, or a newer Volant.
pub fn says(b: &Browser) -> bool {
    !b.ui.downloads.isHidden() || !b.ui.update.isHidden()
}

/// From where there's room beside the window's own buttons.
pub fn left(b: &Browser) -> f64 {
    if b.window.styleMask().contains(NSWindowStyleMask::FullScreen) { 10.0 } else { lights::end() + 14.0 }
}

/// Puts all of it where it belongs, but for the tabs.
pub fn place(b: &Browser) {
    let (ui, top, size) = (&b.ui, b.settings.top, b.ui.root.frame().size);
    let (w, h) = (size.width, size.height);
    TOP.with(|t| t.set(top));
    ui.bar.is.set(Some(top));
    let flies = ui.bar.flies.get();
    // (On the way, it's as large as the window.)
    ui.sidebar.setFrame(if flies { rect(0.0, 0.0, w, h) } else if top { rect(0.0, 0.0, w, TOP_H) } else { rect(0.0, 0.0, SIDEBAR_W, h) });
    ui.sidebar.setAutoresizingMask(if top { NSAutoresizingMaskOptions::ViewWidthSizable } else { NSAutoresizingMaskOptions::ViewHeightSizable });
    let nav = if top { (12.0, ROW) } else { (SIDEBAR_W - 10.0 - 28.0 * 3.0 - 4.0, 13.0) };
    for (i, p) in [&ui.back, &ui.forward, &ui.reload].into_iter().enumerate() {
        p.hit.setFrame(rect(nav.0 + 30.0 * i as f64, nav.1, 28.0, 28.0));
    }
    ui.nav.setFrame(rect(nav.0, nav.1, 88.0, 28.0));
    ui.settings.hit.setFrame(if top { rect(w - EDGE - 28.0, ROW, 28.0, 28.0) } else { rect(10.0, h - 38.0, 28.0, 28.0) });
    ui.toggle.hit.setFrame(rect(SIDEBAR_W - 38.0, h - 38.0, 28.0, 28.0));
    ui.toggle.hit.setHidden(top && !flies);
    ui.new_tab_label.setHidden(top && !flies);
    ui.new_tab_icon.setFrame(if top { rect(7.0, 7.0, 16.0, 16.0) } else { rect(10.0, 8.0, 16.0, 16.0) });
    ui.close_private.setFrame(if top { rect(w - 12.0 - CLOSE_ALL, 15.0, CLOSE_ALL, 24.0) } else { rect(SIDEBAR_W - 10.0 - CLOSE_ALL, NEW_TAB + 4.0, CLOSE_ALL, 24.0) });
    place_new_tab(b);
    place_holder(b, false);
}

/// At the side, the button for a new tab is a line above them. (Along the top it's after the last one.)
pub fn place_new_tab(b: &Browser) {
    if !b.settings.top {
        let private = if b.tabs.is_private() { CLOSE_ALL + 4.0 } else { 0.0 };
        b.ui.new_tab.setFrame(rect(10.0, NEW_TAB, SIDEBAR_W - 20.0 - private, 32.0));
    }
}

/// Mail, Notes and the Vault, and along the top what's beside them. What `moves` gets there bit by bit.
pub fn place_holder(b: &Browser, moves: bool) {
    let (ui, shown, size) = (&b.ui, places::shown(b), b.ui.root.frame().size);
    let mut x = 2.0;
    for (p, on) in ui.places.iter().zip(shown) {
        p.hit.setHidden(!on);
        if on {
            p.hit.setFrame(rect(x, 2.0, HOLDER_STEP - 2.0, 24.0));
            x += HOLDER_STEP;
        }
    }
    let any = shown.contains(&true);
    ui.holder.setHidden(!any);
    ui.holder.setFrame(if b.settings.top {
        rect(size.width - EDGE - 28.0 - 8.0 - x, ROW, x, 28.0)
    } else {
        rect(((SIDEBAR_W - x) / 2.0).round(), size.height - 38.0, x, 28.0)
    });
    ui.pools[3].choose(places::front(b).and_then(|i| ui.places.get(i)).filter(|p| !p.hit.isHidden()).map(|p| &*p.hit as &NSView));
    place_says(b, moves);
}

/// The line about a download or a newer Volant, and the address, which has the rest of the room.
pub fn place_says(b: &Browser, moves: bool) {
    let (ui, top, size) = (&b.ui, b.settings.top, b.ui.root.frame().size);
    let mut end = if ui.holder.isHidden() { ui.settings.hit.frame().origin.x } else { ui.holder.frame().origin.x } - 8.0;
    let line = if top { rect(end - SAYS, ROW, SAYS, 28.0) } else { rect(10.0, size.height - 38.0 - 36.0, SIDEBAR_W - 20.0, 28.0) };
    ui.downloads.setFrame(line);
    ui.update.setFrame(line);
    ui.downloads_label.setFrame(rect(8.0, 6.0, line.size.width - 16.0, 16.0));
    ui.update_label.setFrame(rect(21.0, 6.0, line.size.width - 30.0, 16.0));
    if says(b) {
        end -= SAYS + 8.0;
    }
    let to = if top { rect(ADDRESS, 48.0, (end - 2.0 - ADDRESS).max(120.0), 36.0) } else { rect(10.0, 50.0, SIDEBAR_W - 20.0, 36.0) };
    let was = anim::seen(&ui.address, &ui.root).size.width;
    if to == ui.address.frame() {
        return;
    }
    ui.address.setFrame(to);
    dress_address(b);
    if moves {
        anim::stretch(&ui.address, was, OPEN, 0.0);
        for v in inner(ui) {
            anim::glide(v, was - to.size.width, 0.0);
        }
    }
}

/// The buttons at the right end of the address.
fn inner(ui: &Ui) -> [&Hit; 3] {
    [&ui.key.hit, &ui.shield.hit, &ui.reader.hit]
}

/// What's in the address, for as wide as it is. The text gets the room the buttons would use when they aren't there.
pub fn dress_address(b: &Browser) {
    let (ui, mut end) = (&b.ui, b.ui.address.frame().size.width - 8.0);
    for v in inner(ui).into_iter().rev().filter(|v| !v.isHidden()) {
        v.setFrame(rect(end - 26.0, 6.0, 26.0, 24.0));
        end -= 28.0;
    }
    ui.address_text.setFrame(rect(34.0, 9.0, end - 36.0, 18.0));
}

/// The page's place when nothing moves.
pub fn page(b: &Browser) -> NSRect {
    let size = b.ui.root.frame().size;
    let (x, y) = if b.settings.top { (INSET, TOP_H) } else { (SIDEBAR_W, INSET) };
    rect(x, y, size.width - x - INSET, size.height - y - INSET)
}

// ---------------------------------------------------------------- from one to the other

/// Has the tabs at the side, or along the top; and shown, if they weren't.
pub fn turn(b: &mut Browser, top: bool) {
    let hidden = !b.settings.sidebar;
    b.settings.top = top;
    b.settings.sidebar = true;
    b.settings.save(&b.paths.settings);
    // (A menu came out of something that's about to be elsewhere.)
    sheet::close();
    command::close(b);
    switcher::named(b);
    tabs::let_go(b);
    if hidden || b.ui.bar.is.get() != Some(top) {
        if hidden || !anim::on() || !b.window.isVisible() {
            ui::layout(b);
            tabs::sync_tabs(b);
            tabs::scroll_to_active(b);
        } else {
            fly(b);
        }
    }
    tell(b, News::Tabs);
}

/// What flies there, in the order it starts, and how long it waits.
fn movers(b: &Browser) -> Vec<(Retained<NSView>, f64)> {
    let ui = &b.ui;
    let mut all: Vec<(Retained<NSView>, f64)> = Vec::new();
    for (i, p) in [&ui.back, &ui.forward, &ui.reload].into_iter().enumerate() {
        all.push((p.hit.retain().into_super(), 0.012 * i as f64));
    }
    all.push((ui.address.retain().into_super(), 0.03));
    all.push((switcher::track(b), 0.02));
    all.push((ui.nav.retain().into_super(), 0.012));
    all
}

/// What would have to cross the whole window: it goes, and comes up where it belongs.
fn hoppers(ui: &Ui) -> [&NSView; 5] {
    [&ui.settings.hit, &ui.holder, &ui.downloads, &ui.update, &ui.close_private]
}

fn fly(b: &mut Browser) {
    let at = |b: &Browser, v: &NSView| anim::seen(v, &b.ui.root);
    // Where everything is, or is just now if it's still on its way.
    let again = flies(b);
    let room = (!again).then(|| b.ui.scroll.frame());
    let movers = movers(b);
    let was: Vec<NSRect> = movers.iter().map(|(v, _)| at(b, v)).collect();
    let hop: Vec<NSRect> = hoppers(&b.ui).iter().map(|v| at(b, v)).collect();
    let (rows, names) = (tabs::seen(b), tabs::names(b));
    let (plus, page) = (at(b, &b.ui.new_tab), at(b, &b.ui.content));
    let parts = switcher::seen(b);
    b.ui.stop_panel();
    stop(b);
    b.ui.bar.flies.set(true);
    let turn = b.ui.bar.turn.get();

    // Everything's where it belongs from now on.
    place(b);
    tabs::layout_rows(b);
    ui::update_chrome(b);
    let (ui, top, size) = (&b.ui, b.settings.top, b.ui.root.frame().size);
    let to = self::page(b).origin;
    // The page is laid out once for the largest it gets, and once more when that can't be seen.
    ui.content.setFrame(rect(to.x, to.y, size.width - INSET * 2.0, size.height - INSET * 2.0));
    ui::fit_page(b);

    // And flies there from where it was, over the page.
    if let Some(l) = ui.sidebar.layer() {
        l.setZPosition(1.0);
    }
    anim::travel(&ui.content, page.origin.x - to.x, page.origin.y - to.y, 0.0);
    for ((v, wait), was) in movers.iter().zip(&was) {
        let now = v.frame();
        anim::travel(v, was.origin.x - now.origin.x, was.origin.y - now.origin.y, *wait);
        anim::stretch(v, was.size.width, PANEL, *wait);
    }
    let more = was[3].size.width - ui.address.frame().size.width;
    for v in inner(ui) {
        anim::travel(v, more, 0.0, movers[3].1);
    }
    if ui.address_text.intrinsicContentSize().width > was[3].size.width.min(ui.address.frame().size.width) - 70.0 {
        anim::fade(&ui.address_text, 0.0, 0.35);
    }
    switcher::fly(b, &parts, movers[4].1);
    let last = tabs::fly(b, &rows, &names, room);
    let wait = if top { last } else { 0.0 };
    let now = ui.new_tab.frame();
    anim::travel(&ui.new_tab, plus.origin.x - now.origin.x, plus.origin.y - now.origin.y, wait);
    anim::veil(&ui.new_tab_label, (0..=26).map(|n| (if top { 7.0 - n as f64 } else { n as f64 - 14.0 } / 7.0).clamp(0.0, 1.0)));
    anim::veil(&ui.toggle.hit, (0..=26).map(|n| (if top { 7.0 - n as f64 } else { n as f64 - 16.0 } / 7.0).clamp(0.0, 1.0)));
    for (v, was) in hoppers(ui).into_iter().zip(&hop) {
        let now = v.frame();
        anim::hop(v, was.origin.x - now.origin.x, was.origin.y - now.origin.y);
    }
    super::after(anim::travels() + last.max(0.03) + 0.02, move || {
        super::with(move |b| {
            if flies(b) && b.ui.bar.turn.get() == turn {
                ui::layout(b);
            }
        })
    });
}

/// Nothing flies any more.
pub fn stop(b: &Browser) {
    let ui = &b.ui;
    ui.bar.turn.set(ui.bar.turn.get() + 1);
    if !ui.bar.flies.replace(false) {
        return;
    }
    if let Some(l) = ui.sidebar.layer() {
        l.setZPosition(0.0);
    }
    for (v, _) in movers(b) {
        anim::release(&v);
    }
    for v in hoppers(ui) {
        anim::release(v);
    }
    for v in inner(ui) {
        anim::release(v);
    }
    for v in [&*ui.new_tab as &NSView, &ui.new_tab_label, &ui.toggle.hit, &ui.content] {
        anim::release(v);
    }
    switcher::land(b);
    tabs::land(b);
}
