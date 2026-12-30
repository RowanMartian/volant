//! The tabs, one under another at the side or beside each other along the top.
//! Where each goes is decided in `volant_core::strip`, for both systems.

use super::theme;
use super::ui::{SiteIcon, CLOSE_ALL, FOOTER_H, LIST_TOP, SIDEBAR_W};
use super::views::{self, label, set_text, symbol, Hit, Kind, Scroller, Weight};
use super::{anim, bar, glass, ns, rect, sheet, switcher, ui, Browser};
use crate::shared::spaces;
use crate::shared::suggest::tab_title;
use objc2::rc::Retained;
use objc2_app_kit::{NSEvent, NSImageView, NSTextField, NSView};
use objc2_foundation::{NSPoint, NSRect};
use std::cell::{Cell, RefCell};
use volant_core::omnibox;
use volant_core::strip::{self, Slot};
use volant_core::tabs::{SpaceId, TabId};
use volant_core::water::OPEN;

pub const ROW_H: f64 = 34.0;
/// Between the pinned ones and the others at the side, and from the edge.
const APART: f64 = 12.0;
const EDGE: f64 = 10.0;
/// From the top of the window, along the top.
const LEVEL: f64 = 10.0;
/// Next to the tabs along the top, for the window to be moved by.
const HANDLE: f64 = 48.0;
/// The tab in front has room for its name from this width on.
const NAMED: f64 = 92.0;

pub struct Row {
    pub id: TabId,
    pub hit: Retained<Hit>,
    icon: SiteIcon,
    title: Retained<NSTextField>,
    close: Retained<Hit>,
    close_img: Retained<NSImageView>,
    pin: Retained<NSImageView>,
}

#[derive(Default)]
pub struct Strip {
    /// The space the tabs that are listed belong to.
    listed: Cell<SpaceId>,
    /// The one the marked tab is in, and how far to the side its tabs came from.
    marked: Cell<SpaceId>,
    aside: Cell<f64>,
    /// The tab the plate's behind.
    front: Cell<Option<TabId>>,
    /// None gets wider than that, while they're being closed one after another.
    most: Cell<Option<f64>>,
    /// The one that's being dragged, and where it starts.
    held: Cell<Option<(TabId, f64)>>,
    /// How far they're to be scrolled once they've got there, in the other layout.
    then: Cell<Option<f64>>,
    /// Which time they close up, and whether they have.
    closing: Cell<u32>,
    closed_up: Cell<bool>,
    /// Where they begin and how wide the window was, when they were last put along the top.
    room: Cell<(f64, f64)>,
    /// Where the first of them would be in the list: while they fly, that's the whole window.
    from: Cell<(f64, f64)>,
}

fn pinned(b: &Browser) -> Vec<bool> {
    b.ui.rows.iter().map(|r| b.tabs.get(r.id).is_some_and(|t| t.pinned)).collect()
}

/// Where the tabs are in the window when they rest, each one's place along that, and how far they go.
fn places(b: &Browser) -> (NSRect, Vec<Slot>, f64) {
    let (pinned, size) = (pinned(b), b.ui.root.frame().size);
    if !b.settings.top {
        let says = if bar::says(b) { 34.0 } else { 0.0 };
        let slots = strip::under(&pinned, ROW_H, APART);
        let long = strip::length(&slots);
        return (rect(0.0, LIST_TOP, SIDEBAR_W, size.height - LIST_TOP - FOOTER_H - says), slots, long);
    }
    let (x, room) = top_room(b);
    let slots = strip::beside(&pinned, room, b.ui.strip.most.get());
    let long = strip::length(&slots);
    (rect(x, LEVEL, long.min(room), ROW_H), slots, long)
}

/// Where the tabs begin along the top, and the most room there is for them.
fn top_room(b: &Browser) -> (f64, f64) {
    let x = switcher::end(b) + 10.0;
    let end = b.ui.root.frame().size.width - 12.0 - if b.tabs.is_private() { CLOSE_ALL + 8.0 } else { 0.0 };
    (x, (end - HANDLE - bar::PLUS - 4.0 - x).max(strip::NARROWEST))
}

/// How wide the list is along the top. While they close up it stays as wide as
/// it was, or it would cut off the last ones on their way.
fn list_room(b: &Browser, wide: f64) -> f64 {
    let (s, was, (x, most)) = (&b.ui.strip, b.ui.scroll.frame(), top_room(b));
    let held = was.size.width.min(most);
    if s.closed_up.take() || !anim::on() || !b.window.isVisible() || was.origin.x != x || was.origin.y != LEVEL || held < wide + 0.5 {
        return wide;
    }
    let turn = s.closing.get() + 1;
    s.closing.set(turn);
    super::after(0.45, move || super::with(move |b| {
        let s = &b.ui.strip;
        if s.closing.get() == turn && b.settings.top && !bar::flies(b) && s.held.get().is_none() {
            s.closed_up.set(true);
            layout_rows(b);
        }
    }));
    held
}

/// How far the tabs are scrolled.
fn scrolled(b: &Browser) -> f64 {
    let at = b.ui.scroll.contentView().bounds().origin;
    if b.settings.top { at.x } else { at.y }
}

fn scroll_to(b: &Browser, at: f64) {
    let clip = b.ui.scroll.contentView();
    clip.scrollToPoint(if b.settings.top { NSPoint::new(at, 0.0) } else { NSPoint::new(0.0, at) });
    b.ui.scroll.reflectScrolledClipView(&clip);
}

/// Puts every tab where it belongs, with the plus after them when they're along the top.
pub fn layout_rows(b: &Browser) {
    let (ui, s, top) = (&b.ui, &b.ui.strip, b.settings.top);
    if top {
        switcher::update(b);
    }
    let (frame, slots, long) = places(b);
    let room = if top { frame.size.width } else { frame.size.height };
    let front = ui.rows.iter().position(|r| Some(r.id) == b.tabs.active);
    let other = top && s.room.replace((frame.origin.x, ui.root.frame().size.width)) != (frame.origin.x, ui.root.frame().size.width);
    let from = if bar::flies(b) {
        // Nothing cuts them off on the way: what they're in is as large as the window.
        let then = front.map_or(0.0, |i| strip::reveal(0.0, slots[i], long, room));
        s.then.set(Some(then));
        let size = ui.root.frame().size;
        ui.scroll.setHasVerticalScroller(false);
        ui.scroll.setFrame(rect(0.0, 0.0, size.width, size.height));
        ui.list.setFrame(rect(0.0, 0.0, size.width, size.height));
        scroll_to(b, 0.0);
        let o = frame.origin;
        if top { (o.x - then, o.y) } else { (o.x, o.y - then) }
    } else {
        ui.scroll.setHasVerticalScroller(!top);
        let wide = if top { list_room(b, frame.size.width) } else { frame.size.width };
        ui.scroll.setFrame(rect(frame.origin.x, frame.origin.y, wide, frame.size.height));
        ui.list.setFrame(if top { rect(0.0, 0.0, long.max(wide), ROW_H) } else { rect(0.0, 0.0, SIDEBAR_W, long.max(frame.size.height)) });
        match s.then.take() {
            Some(at) => scroll_to(b, at),
            // In another room the one in front still shows.
            None if other && s.held.get().is_none() => scroll_to(b, front.map_or(0.0, |i| strip::reveal(scrolled(b), slots[i], long, room))),
            // (Fewer than there were may not reach as far.)
            None if top => scroll_to(b, scrolled(b).clamp(0.0, (long - room).max(0.0))),
            None if ui.scroll.contentView().bounds().origin.x != 0.0 => scroll_to(b, 0.0),
            None => {}
        }
        (0.0, 0.0)
    };
    for (r, slot) in ui.rows.iter().zip(&slots) {
        let at = s.held.get().filter(|h| h.0 == r.id).map_or(slot.0, |h| h.1);
        r.hit.setFrame(if top { rect(from.0 + at, from.1, slot.1, ROW_H) } else { rect(from.0 + EDGE, from.1 + at, SIDEBAR_W - EDGE * 2.0, slot.1) });
        dress(b, r);
    }
    if top {
        ui.new_tab.setFrame(rect(frame.origin.x + frame.size.width + 4.0, bar::LEVEL, bar::PLUS, bar::PLUS));
    }
    glass::fit(b);
    // Somewhere else altogether, it's just there.
    let moved = s.from.replace(from) != from;
    point(b);
    if moved {
        if let Some(i) = front {
            ui.pools[2].plate.put(ui.rows[i].hit.frame());
        }
    }
    mark_tab(b);
}

/// Which of them is under the pointer now.
fn point(b: &Browser) {
    let ui = &b.ui;
    let at = b.window.mouseLocationOutsideOfEventStream();
    let calm = bar::flies(b) || ui.strip.held.get().is_some() || sheet::is_open();
    let in_list = !calm && inside(&ui.scroll, at);
    let mut near = None;
    for r in &ui.rows {
        let here = in_list && inside(&r.hit, at);
        r.hit.set_hover(here);
        near = near.or(here.then_some(&r.hit));
    }
    match near {
        Some(h) => ui.pools[2].point(h, true),
        None => ui.pools[2].leave(),
    }
}

/// Has the pointer over that tab, or none (for the smoke test).
pub fn point_at_tab(b: &Browser, at: Option<usize>) {
    for (i, r) in b.ui.rows.iter().enumerate() {
        r.hit.set_hover(at == Some(i));
    }
}

/// Where the plate and the light are on the screen (for the smoke test).
pub fn tabs_on_screen(b: &Browser) -> [[f64; 3]; 2] {
    b.ui.pools[2].on_screen()
}

/// A place on that tab, on the screen from its top left (for the smoke test).
pub fn tab_at(b: &Browser, i: usize) -> Option<(f64, f64)> {
    let r = b.ui.rows.get(i)?;
    let on = b.window.convertRectToScreen(r.hit.convertRect_toView(r.hit.bounds(), None));
    let high = objc2_app_kit::NSScreen::screens(b.mtm).firstObject()?.frame().size.height;
    Some((on.origin.x + (on.size.width / 2.0).min(90.0), high - on.origin.y - on.size.height / 2.0))
}

/// Whether that tab's lit, and the light's all there (for the smoke test).
pub fn is_tab_lit(b: &Browser, i: usize) -> bool {
    b.ui.rows.get(i).is_some_and(|r| b.ui.pools[2].is_lit(&r.hit))
}

/// Each tab's place in the window, and whether its name and close button can be seen (for the smoke test).
pub fn tabs_in_window(b: &Browser) -> Vec<(TabId, NSRect, bool, bool)> {
    b.ui.rows.iter().map(|r| (r.id, r.hit.convertRect_toView(r.hit.bounds(), Some(&b.ui.root)), !r.title.isHidden(), !r.close.isHidden())).collect()
}

/// Whether the plate's behind the tab in front, or on its way there (for the smoke test).
pub fn is_marked(b: &Browser) -> bool {
    b.ui.rows.iter().find(|r| Some(r.id) == b.tabs.active).is_some_and(|r| b.ui.pools[2].plate.is_for(r.hit.frame()))
}

/// The plate goes behind the tab in front.
fn mark_tab(b: &Browser) {
    let (s, pool) = (&b.ui.strip, &b.ui.pools[2]);
    let row = b.ui.rows.iter().find(|r| Some(r.id) == b.tabs.active);
    let before = s.front.replace(row.map(|r| r.id));
    if s.marked.replace(b.tabs.space()) != b.tabs.space() {
        // Another space's tabs, which slide in: a plate comes with them, and the one there was has gone.
        if let Some(r) = row {
            return pool.come(&r.hit, s.aside.get());
        }
    }
    match row {
        Some(r) if s.held.get().is_some_and(|h| h.0 == r.id) => pool.plate.put(r.hit.frame()),
        // Still the same one, but it goes somewhere else: the plate's just behind it all the way.
        Some(r) if before == Some(r.id) => pool.plate.follow(r.hit.frame(), OPEN),
        _ => pool.choose(row.map(|r| &*r.hit as &NSView)),
    }
}

fn inside(v: &NSView, at: NSPoint) -> bool {
    let (p, s) = (v.convertPoint_fromView(at, None), v.bounds());
    p.x >= s.origin.x && p.y >= s.origin.y && p.x < s.origin.x + s.size.width && p.y < s.origin.y + s.size.height
}

fn make_row(b: &Browser, id: TabId) -> Row {
    let mtm = b.mtm;
    let t = theme::current();
    let hit = Hit::new(Kind::Tab, id, rect(EDGE, 0.0, SIDEBAR_W - EDGE * 2.0, ROW_H), true, mtm);
    let icon = SiteIcon::new(10.0, 9.0, 16.0, mtm);
    let title = label("", 13.0, Weight::Regular, t.text, mtm);
    let close = Hit::new(Kind::CloseTab, id, rect(0.0, 6.0, 22.0, 22.0), true, mtm);
    if let Some(l) = close.layer() {
        l.setCornerRadius(glass::corner(6.0, 22.0));
    }
    hit.wet(&b.ui.pools[2]);
    let close_img = views::image_view(symbol("xmark", 10.0, Weight::Semibold).as_deref(), rect(0.0, 0.0, 22.0, 22.0), Some(t.text2), mtm);
    close.addSubview(&close_img);
    close.setToolTip(Some(&ns("Close Tab (⌘W)")));
    let pin = views::image_view(symbol("pin.fill", 9.0, Weight::Medium).as_deref(), rect(0.0, 11.0, 12.0, 12.0), Some(t.text3), mtm);
    hit.addSubview(&icon.tile);
    hit.addSubview(&title);
    hit.addSubview(&pin);
    hit.addSubview(&close);
    hit.set_aux(&close);
    Row { id, hit, icon, title, close, close_img, pin }
}

/// What there is in a tab, for as wide as it is.
fn dress(b: &Browser, r: &Row) {
    let Some(tab) = b.tabs.get(r.id) else { return };
    let (w, top, front) = (r.hit.frame().size.width, b.settings.top, b.tabs.active == Some(r.id));
    let small = top && tab.pinned;
    let closes = !top || strip::can_close(w, front);
    // (Of a very narrow one in front, there's what it is, and the way to close it.)
    let named = !small && !(top && closes && w < NAMED);
    r.icon.tile.setFrame(rect(if small { (w - 16.0) / 2.0 } else { 10.0 }, 9.0, 16.0, 16.0));
    r.title.setHidden(!named);
    r.title.setFrame(rect(34.0, 8.0, (w - 34.0 - if closes { 30.0 } else { 8.0 }).max(0.0), 18.0));
    r.close.setFrame(rect(w - 27.0, 6.0, 22.0, 22.0));
    r.hit.keep_aux(!closes || small);
    r.pin.setHidden(top || !tab.pinned);
    r.pin.setFrame(rect(w - 24.0, 11.0, 12.0, 12.0));
}

fn fill_row(b: &Browser, r: &Row) {
    let Some(tab) = b.tabs.get(r.id) else { return };
    let t = theme::current();
    let title = tab_title(tab);
    set_text(&r.title, &title);
    // (The tab in front needs none; and one that's up goes when it's said again, and comes back.)
    let tip = (b.tabs.active != Some(r.id)).then(|| format!("{}\n{}", title, omnibox::display(&tab.url)));
    if r.hit.toolTip().map(|t| t.to_string()) != tip {
        r.hit.setToolTip(tip.map(|t| ns(&t)).as_deref());
    }
    r.icon.set(b, &tab.url);
    views::recolor(&r.title, if tab.asleep { t.text2 } else { t.text });
    r.hit.set_selected(b.tabs.active == Some(r.id));
    dress(b, r);
}

/// Where a tab is in the window: where it looks to be, on its way or there.
pub type Was = Vec<(TabId, NSRect)>;

pub fn seen(b: &Browser) -> Was {
    b.ui.rows.iter().map(|r| (r.id, anim::seen(&r.hit, &b.ui.root))).collect()
}

/// The tabs that were there go to where they are now.
fn glide(b: &Browser, was: &Was) {
    let held = b.ui.strip.held.get().map(|h| h.0);
    for r in b.ui.rows.iter().filter(|r| Some(r.id) != held) {
        let Some((_, was)) = was.iter().find(|w| w.0 == r.id) else { continue };
        let now = r.hit.convertRect_toView(r.hit.bounds(), Some(&b.ui.root));
        anim::glide(&r.hit, was.origin.x - now.origin.x, was.origin.y - now.origin.y);
        anim::glide(&r.close, was.size.width - now.size.width, 0.0);
    }
}

/// Puts the tabs where they belong now, and shows them going there.
pub fn reflow(b: &Browser) {
    let (was, plus) = (seen(b), anim::seen(&b.ui.new_tab, &b.ui.root));
    layout_rows(b);
    glide(b, &was);
    push_plus(b, plus);
}

/// The plus goes along with the last tab.
fn push_plus(b: &Browser, was: NSRect) {
    if b.settings.top {
        anim::glide(&b.ui.new_tab, was.origin.x - b.ui.new_tab.frame().origin.x, 0.0);
    }
}

/// Brings the tab list up to date. Tabs that stay keep their rows, which move to where they are now.
pub fn sync_tabs(b: &mut Browser) {
    let ids: Vec<TabId> = b.tabs.here().map(|t| t.id).collect();
    let have: Vec<TabId> = b.ui.rows.iter().map(|r| r.id).collect();
    if ids != have {
        if bar::flies(b) {
            // (There at once, for what comes next.)
            ui::layout(b);
        }
        if b.ui.strip.held.get().is_some_and(|h| !ids.contains(&h.0)) {
            DRAG.with(|d| d.take());
            b.ui.strip.held.set(None);
        }
        if ids.len() > have.len() {
            b.ui.strip.most.set(None);
        }
        let (was, plus) = (seen(b), anim::seen(&b.ui.new_tab, &b.ui.root));
        let mut old = std::mem::take(&mut b.ui.rows);
        // Another space's tabs: they're all others.
        let others = !ids.iter().any(|id| have.contains(id));
        // To the right of the last one, or to the left: that's where they come from.
        let space = b.tabs.space();
        let before = b.ui.strip.listed.replace(space);
        let aside = if before == space { 0.0 } else if spaces::is_after(b, space, before) { 36.0 } else { -36.0 };
        b.ui.strip.aside.set(aside);
        let mut fresh = Vec::new();
        let mut rows = Vec::with_capacity(ids.len());
        for &id in &ids {
            rows.push(match old.iter().position(|r| r.id == id) {
                Some(i) => old.swap_remove(i),
                None => {
                    let r = make_row(b, id);
                    b.ui.list.addSubview(&r.hit);
                    fresh.push(id);
                    r
                }
            });
        }
        b.ui.rows = rows;
        layout_rows(b);
        glide(b, &was);
        push_plus(b, plus);
        for r in b.ui.rows.iter().filter(|r| fresh.contains(&r.id)) {
            let (secs, x, y) = if others { (0.2, aside, 0.0) } else if b.settings.top { (0.16, 0.0, 12.0) } else { (0.16, -14.0, 0.0) };
            anim::fade(&r.hit, 0.0, secs);
            anim::glide(&r.hit, x, y);
        }
        for r in old {
            if others {
                r.hit.removeFromSuperview();
            } else {
                anim::fade_out(&r.hit, 0.12, |_| false, |v| v.removeFromSuperview());
            }
        }
    }
    for r in &b.ui.rows {
        fill_row(b, r);
    }
    mark_tab(b);
    ui::update_chrome(b);
    super::mark_dirty(b);
}

/// Refreshes one tab's row (title, icon) without touching the rest.
pub fn update_row(b: &Browser, id: TabId) {
    if let Some(r) = b.ui.rows.iter().find(|r| r.id == id) {
        fill_row(b, r);
    }
}

pub fn repaint(b: &Browser) {
    let t = theme::current();
    for r in &b.ui.rows {
        views::tint(&r.close_img, t.text2);
        views::tint(&r.pin, t.text3);
        r.hit.restyle();
        r.close.restyle();
        if let Some(l) = r.close.layer() {
            l.setCornerRadius(glass::corner(6.0, 22.0));
        }
        fill_row(b, r);
    }
}

pub fn scroll_to_active(b: &Browser) {
    let Some(i) = b.ui.rows.iter().position(|r| Some(r.id) == b.tabs.active) else { return };
    if bar::flies(b) {
        return;
    }
    if !b.settings.top {
        let r = &b.ui.rows[i].hit;
        r.scrollRectToVisible(r.bounds());
        return;
    }
    let (frame, slots, long) = places(b);
    let now = scrolled(b);
    roll(b, strip::reveal(now, slots[i], long, frame.size.width) - now, true);
}

// ---------------------------------------------------------------- along the top

/// Scrolls the tabs along the top that far. Whether it's `smooth`, or fingers do it.
fn roll(b: &Browser, by: f64, smooth: bool) {
    let (list, now) = (&b.ui.list, scrolled(b));
    let to = (now + by).clamp(0.0, (list.frame().size.width - b.ui.scroll.frame().size.width).max(0.0));
    if (to - now).abs() < 0.1 {
        return;
    }
    let off = anim::off(list).0;
    scroll_to(b, to);
    if smooth {
        anim::glide(list, to - now + off, 0.0);
    }
    point(b);
}

/// A wheel, or two fingers, over the tabs. True if they scroll along the top, and it's for nobody else.
pub fn wheel(s: &Scroller, e: &NSEvent) -> bool {
    let whole = s.documentView().map_or(0.0, |d| d.frame().size.width);
    if !bar::is_top() || whole < s.frame().size.width + 0.5 {
        return false;
    }
    let (x, y) = (e.scrollingDeltaX(), e.scrollingDeltaY());
    let by = if x.abs() > y.abs() { x } else { y };
    // (A wheel counts in lines.)
    let fine = e.hasPreciseScrollingDeltas();
    super::with(move |b| roll(b, -by * if fine { 1.0 } else { 30.0 }, !fine));
    true
}

/// A tab's about to be closed with the pointer: the others stay as wide as they
/// are till that leaves, so that the next one's button comes to be under it.
pub fn hold_widths(b: &Browser, id: TabId) {
    let s = &b.ui.strip;
    if !b.settings.top || s.most.get().is_some() {
        return;
    }
    let Some(r) = b.ui.rows.iter().find(|r| r.id == id) else { return };
    if !b.tabs.get(id).is_some_and(|t| t.pinned) {
        s.most.set(Some(r.hit.frame().size.width));
        super::after(0.4, || super::with(watch_widths));
    }
}

fn watch_widths(b: &mut Browser) {
    if b.ui.strip.most.get().is_none() {
        return;
    }
    let at = b.window.mouseLocationOutsideOfEventStream();
    if b.settings.top && inside(&b.ui.scroll, at) {
        return super::after(0.25, || super::with(watch_widths));
    }
    b.ui.strip.most.set(None);
    if b.settings.top && !bar::flies(b) {
        reflow(b);
    }
}

// ---------------------------------------------------------------- dragged

struct Drag {
    id: TabId,
    /// Where it was pressed, in the window, and how far into the tab that is.
    from: NSPoint,
    grip: f64,
    going: bool,
    /// Where the pointer is.
    at: NSPoint,
    /// It's at the edge, and the tabs roll by.
    rolls: bool,
}

thread_local! {
    static DRAG: RefCell<Option<Drag>> = const { RefCell::new(None) };
}

/// Where that is along the tabs.
fn along(b: &Browser, p: NSPoint) -> f64 {
    let p = b.ui.list.convertPoint_fromView(p, None);
    if b.settings.top { p.x } else { p.y }
}

fn start(b: &Browser, v: &NSView) -> f64 {
    let o = v.frame().origin;
    if b.settings.top { o.x } else { o.y }
}

/// The button went down on a tab: it may be dragged from here.
pub fn grab(b: &mut Browser, id: TabId, p: NSPoint) {
    let grip = match b.ui.rows.iter().find(|r| r.id == id) {
        Some(r) if !bar::flies(b) => along(b, p) - start(b, &r.hit),
        _ => return,
    };
    DRAG.with(|d| d.replace(Some(Drag { id, from: p, grip, going: false, at: p, rolls: false })));
}

/// The pointer went there with the button down.
pub fn drag(b: &mut Browser, p: NSPoint) {
    let Some((id, grip, begins)) = DRAG.with(|d| {
        let mut d = d.borrow_mut();
        let d = d.as_mut()?;
        d.at = p;
        let begins = !d.going;
        d.going |= (p.x - d.from.x).hypot(p.y - d.from.y) > 4.0;
        d.going.then_some((d.id, d.grip, begins))
    }) else {
        return;
    };
    let Some(i) = b.ui.rows.iter().position(|r| r.id == id) else { return };
    if begins {
        // Over the others, which can't be seen through it.
        let t = theme::current();
        let hit = &b.ui.rows[i].hit;
        hit.lift(Some(views::blend(t.side, t.active)));
        if let Some(l) = hit.layer() {
            l.setZPosition(1.0);
        }
    }
    let (_, slots, _) = places(b);
    let pinned = pinned(b);
    let (least, most) = strip::reach(&slots, &pinned, i);
    let at = (along(b, p) - grip).clamp(least, most);
    b.ui.strip.held.set(Some((id, at)));
    let to = strip::over(&slots, &pinned, i, at);
    if to != i {
        b.tabs.shift(id, to);
        sync_tabs(b);
    } else {
        layout_rows(b);
    }
    roll_by(b, p);
}

/// Held at the edge, it has the tabs roll by, for as long as there are more.
fn roll_by(b: &Browser, p: NSPoint) {
    let (ui, top) = (&b.ui, b.settings.top);
    let q = ui.scroll.convertPoint_fromView(p, None);
    let (at, room, whole) = if top { (q.x, ui.scroll.frame().size.width, ui.list.frame().size.width) } else { (q.y, ui.scroll.frame().size.height, ui.list.frame().size.height) };
    let (near, now) = (28.0, scrolled(b));
    let by = if at < near { (at - near).max(-near) } else if at > room - near { (at - room + near).min(near) } else { 0.0 } * 0.3;
    let to = (now + by).clamp(0.0, (whole - room).max(0.0));
    if (to - now).abs() < 0.1 || DRAG.with(|d| d.borrow_mut().as_mut().is_none_or(|d| std::mem::replace(&mut d.rolls, true))) {
        return;
    }
    super::after(1.0 / 60.0, move || {
        super::with(move |b| {
            let Some(p) = DRAG.with(|d| d.borrow_mut().as_mut().map(|d| { d.rolls = false; d.at })) else { return };
            scroll_to(b, to);
            drag(b, p);
        })
    });
}

/// The button's up: the tab goes where it belongs.
pub fn let_go(b: &mut Browser) {
    let Some(d) = DRAG.with(|d| d.take()).filter(|d| d.going) else { return };
    let was = seen(b);
    b.ui.strip.held.set(None);
    layout_rows(b);
    glide(b, &was);
    super::mark_dirty(b);
    super::after(0.32, move || {
        super::with(move |b| {
            let again = b.ui.strip.held.get().is_some_and(|h| h.0 == d.id);
            if let Some(r) = b.ui.rows.iter().find(|r| r.id == d.id && !again) {
                r.hit.lift(None);
                if let Some(l) = r.hit.layer() {
                    l.setZPosition(0.0);
                }
            }
        })
    });
}

// ---------------------------------------------------------------- from one layout to the other

/// How wide a tab's name is, or 0 with none, and how much of it shows.
pub struct Name {
    wide: f64,
    shown: f64,
}

/// When none of the names can be seen on the way.
const NAMES: f64 = 0.13;

fn name(r: &Row) -> Name {
    Name { wide: if r.title.isHidden() { 0.0 } else { r.title.frame().size.width }, shown: anim::shown(&r.title) }
}

pub fn names(b: &Browser) -> Vec<Name> {
    b.ui.rows.iter().map(name).collect()
}

/// The tabs fly to where they've just been put, one after another, from where they
/// were (and that could be seen there, if it was in `room`). Says how long the last one waits.
pub fn fly(b: &Browser, was: &Was, names: &[Name], room: Option<NSRect>) -> f64 {
    let (rest, ..) = places(b);
    let held_by = |r: NSRect, v: &NSRect| {
        let (x, y) = (v.origin.x + v.size.width / 2.0, v.origin.y + v.size.height / 2.0);
        x > r.origin.x && y > r.origin.y && x < r.origin.x + r.size.width && y < r.origin.y + r.size.height
    };
    let mut last = 0.0;
    for (i, r) in b.ui.rows.iter().enumerate() {
        let (now, wait) = (r.hit.frame(), 0.012 * i.min(12) as f64);
        let Some((_, was)) = was.iter().find(|w| w.0 == r.id) else { continue };
        let (there, here) = (room.is_none_or(|r| held_by(r, was)), held_by(rest, &now));
        if !there && !here {
            anim::veil(&r.hit, [0.0, 0.0].into_iter());
            continue;
        }
        // One that was scrolled away comes up on the way, and one that will be goes.
        if there != here {
            anim::veil(&r.hit, (0..=22).map(|n| (if here { n as f64 - 8.0 } else { 10.0 - n as f64 } / 10.0).clamp(0.0, 1.0)));
        }
        last = f64::max(last, wait);
        anim::travel(&r.hit, was.origin.x - now.origin.x, was.origin.y - now.origin.y, wait);
        let more = was.size.width - now.size.width;
        anim::travel(&r.close, more, 0.0, wait);
        let name = names.get(i).filter(|n| more.abs() > 20.0 && (n.wide - name(r).wide).abs() > 1.0);
        if let Some(n) = name {
            // Its name goes as it was, and is back in its other length once they're apart: they'd be over each other.
            let mut f = r.title.frame();
            f.size.width = n.wide;
            r.title.setFrame(f);
            r.title.setHidden(n.wide < 1.0);
            let late = wait * 60.0;
            anim::veil(&r.title, (0..=30).map(|k| f64::max(n.shown * (1.0 - k as f64 / 5.0), (k as f64 - 11.0 - late) / 8.0).clamp(0.0, 1.0)));
        }
        if Some(r.id) == b.tabs.active {
            b.ui.pools[2].plate.ride(*was, now, volant_core::water::PANEL, wait);
        }
    }
    let turn = b.ui.bar.turn();
    super::after(NAMES, move || super::with(move |b| if bar::flies(b) && b.ui.bar.turn() == turn { b.ui.rows.iter().for_each(|r| dress(b, r)) }));
    last
}

/// What was shown on the way is as it is again.
pub fn land(b: &Browser) {
    for r in &b.ui.rows {
        anim::release(&r.hit);
        anim::release(&r.close);
        anim::release(&r.title);
    }
}

