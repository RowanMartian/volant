//! The switcher above the tabs: a button for each space, one for private tabs,
//! and a plus. The one in front has a lighter plate behind it, which flows over
//! to another when that's pressed. A two-finger swipe over the sidebar draws it
//! out to the one beside it, and goes there.

use super::theme::{self, Rgba};
use super::ui::SIDEBAR_W;
use super::views::{self, fill, label, plate, set_text, symbol, Flipped, Hit, IconButton, Kind, Weight};
use super::water::Pool;
use super::{anim, ns, rect, Browser};
use crate::shared::spaces::{self, Place};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSEvent, NSEventPhase, NSFocusRingType, NSImageView, NSTextAlignment, NSTextField};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use volant_core::tabs::{SpaceId, PRIVATE};

/// Where it is with the tabs at the side.
const TOP: f64 = 94.0;
/// With them along the top it's as wide as what's in it, up to this.
const MOST: f64 = 190.0;
pub const H: f64 = 30.0;
/// Between the edge of the track and what's in it.
const IN: f64 = 2.0;
const PLUS: f64 = 30.0;
/// The dot's room beside a name.
const DOT: f64 = 10.0;

/// A place's button.
struct Part {
    id: SpaceId,
    hit: Retained<Hit>,
    name: Retained<NSTextField>,
    /// Private tabs have a picture for when there's no room for the word, and a dot while there are any.
    icon: Option<(Retained<NSImageView>, Retained<Flipped>)>,
}

pub struct Switcher {
    track: Retained<Flipped>,
    pool: Rc<Pool>,
    parts: RefCell<Vec<Part>>,
    plus: IconButton,
    /// Where a space gets its name, in the switcher's place.
    naming: Retained<Hit>,
    pub field: Retained<NSTextField>,
    /// What's being named: a new one, or this one again.
    whose: Cell<Option<Option<SpaceId>>>,
}

impl Switcher {
    pub fn new(sidebar: &Flipped, mtm: MainThreadMarker) -> Self {
        let track = views::plate(rect(10.0, TOP, SIDEBAR_W - 20.0, H), 9.0, mtm);
        let pool = Pool::new(&track, 7.0);
        let plus = IconButton::new(Kind::AddSpace, "plus", 12.0, rect(SIDEBAR_W - 10.0 - 28.0, TOP + 1.0, 28.0, 28.0), "New Space", mtm);
        let naming = Hit::new(Kind::Panel, 0, rect(10.0, TOP, SIDEBAR_W - 20.0, H), false, mtm);
        naming.setHidden(true);
        let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), rect(10.0, 6.5, SIDEBAR_W - 40.0, 17.0));
        field.setBezeled(false);
        field.setDrawsBackground(false);
        field.setFocusRingType(NSFocusRingType::None);
        field.setFont(Some(&views::font(12.5, Weight::Regular)));
        if let Some(cell) = field.cell() {
            cell.setUsesSingleLineMode(true);
            cell.setScrollable(true);
        }
        naming.addSubview(&field);
        sidebar.addSubview(&track);
        sidebar.addSubview(&plus.hit);
        sidebar.addSubview(&naming);
        Self { track, pool, parts: RefCell::default(), plus, naming, field, whose: Cell::new(None) }
    }
}

impl Switcher {
    pub fn surfaces(&self) -> [&objc2_app_kit::NSView; 3] {
        [&self.track, &self.naming, &self.plus.hit]
    }
}

pub fn attach(b: &Browser) {
    unsafe { b.ui.switcher.field.setDelegate(Some(ProtocolObject::from_ref(&*b.delegate))) };
}

fn make_part(b: &Browser, p: &Place) -> Part {
    let (mtm, t) = (b.mtm, theme::current());
    let hit = Hit::new(Kind::Space, p.id as u64, rect(IN, IN, 0.0, H - IN * 2.0), true, mtm);
    hit.wet(&b.ui.switcher.pool);
    let name = label("", 12.0, Weight::Medium, t.text2, mtm);
    name.setAlignment(NSTextAlignment::Center);
    hit.addSubview(&name);
    let icon = (p.id == PRIVATE).then(|| {
        let img = views::image_view(symbol("eye.slash", 11.0, Weight::Medium).as_deref(), rect(0.0, 0.0, 0.0, 0.0), None, mtm);
        let dot = plate(rect(0.0, 0.0, 5.0, 5.0), 2.5, mtm);
        hit.addSubview(&img);
        hit.addSubview(&dot);
        (img, dot)
    });
    b.ui.switcher.track.addSubview(&hit);
    Part { id: p.id, hit, name, icon }
}

/// Shows the places there are, and which is in front.
pub fn update(b: &Browser) {
    let (s, t) = (&b.ui.switcher, theme::current());
    let all = spaces::places(b);
    let mut parts = s.parts.borrow_mut();
    let fresh = !parts.iter().map(|p| p.id).eq(all.iter().map(|p| p.id));
    if fresh {
        s.pool.leave();
        for p in parts.drain(..) {
            p.hit.removeFromSuperview();
        }
        *parts = all.iter().map(|p| make_part(b, p)).collect();
    }
    // (Along the top there's a line for it in each one's menu.)
    let top = b.settings.top;
    let more = spaces::can_add(b) && !top;
    s.plus.hit.setHidden(!more && !super::bar::flies(b) || s.whose.get().is_some());
    let front = all.iter().position(|p| p.id == b.tabs.space()).unwrap_or(0);
    let wide: Vec<f64> = parts
        .iter()
        .zip(&all)
        .enumerate()
        .map(|(i, (part, p))| {
            set_text(&part.name, &p.name);
            part.name.intrinsicContentSize().width.ceil() + 16.0 + if p.open && i != front { DOT } else { 0.0 }
        })
        .collect();
    let room = if top { (wide.iter().sum::<f64>() + IN * 2.0).min(MOST) } else { SIDEBAR_W - 20.0 - if more { PLUS } else { 0.0 } };
    let (left, down) = if top { (super::bar::left(b), super::bar::LEVEL) } else { (10.0, TOP) };
    s.track.setFrame(rect(left, down, room, H));
    let field = if top { MOST } else { SIDEBAR_W - 20.0 };
    s.naming.setFrame(rect(left, down, field, H));
    s.field.setFrame(rect(10.0, 6.5, field - 20.0, 17.0));
    let (mut x, high) = (IN, H - IN * 2.0);
    for (i, ((part, p), (w, whole))) in parts.iter().zip(&all).zip(spaces::fit(&wide, front, room - IN * 2.0, 20.0)).enumerate() {
        let at = rect(x, IN, w, high);
        part.hit.setFrame(at);
        s.pool.moved(&part.hit);
        part.hit.setToolTip(Some(&ns(&spaces::hint(p))));
        if !whole {
            set_text(&part.name, &spaces::initial(&p.name));
        }
        let (pad, beside) = (if whole { 6.0 } else { 0.0 }, if whole && p.open && i != front { DOT } else { 0.0 });
        part.name.setFrame(rect(pad, views::middle(&part.name, high), w - pad * 2.0 - beside, 16.0));
        let color = if i == front { t.text } else { t.text2 };
        views::recolor(&part.name, color);
        if let Some((img, dot)) = &part.icon {
            img.setHidden(whole);
            part.name.setHidden(!whole);
            img.setFrame(rect(0.0, 0.0, w, high));
            views::tint(img, color);
            dot.setHidden(!p.open || i == front);
            dot.setFrame(rect(if whole { (w + wide[i]) / 2.0 - 13.0 } else { w - 6.0 }, if whole { 10.5 } else { 3.0 }, 5.0, 5.0));
            fill(dot, t.accent);
        }
        if i == front {
            s.pool.choose(Some(&part.hit));
        }
        x += w;
    }
}

pub fn repaint(b: &Browser) {
    let (s, t) = (&b.ui.switcher, theme::current());
    fill(&s.track, t.fill);
    s.pool.paint(t.raised, t.hover);
    s.naming.set_fill(Some(t.fill));
    s.field.setTextColor(Some(&theme::ns(t.text)));
    views::tint(&s.plus.img, t.text2);
    s.plus.hit.restyle();
    for p in s.parts.borrow().iter() {
        p.hit.restyle();
    }
}

/// The fill it had, for the plate to come from.
pub fn refill(b: &Browser, was: Rgba) {
    anim::refill(&b.ui.switcher.track, &theme::cg(was));
}

// ---------------------------------------------------------------- names

/// Asks for a name, right there: for a new space, or this one.
pub fn name(b: &mut Browser, whose: Option<SpaceId>) {
    super::command::close(b);
    if !b.settings.sidebar {
        super::actions::toggle_sidebar(b);
    }
    let s = &b.ui.switcher;
    let now = whose.and_then(|id| b.spaces.get(id)).map(|s| s.name.clone()).unwrap_or_default();
    s.whose.set(Some(whose));
    s.field.setStringValue(&ns(&now));
    s.field.setPlaceholderString(Some(&ns("Name it, such as Work")));
    s.track.setHidden(true);
    s.plus.hit.setHidden(true);
    s.naming.setHidden(false);
    anim::arrive(&s.naming, 0.0);
    b.window.makeFirstResponder(Some(&s.field));
    make_room(b);
}

/// It's as wide as it is now: along the top, the tabs beside it make room, or come closer.
pub fn make_room(b: &Browser) {
    if b.settings.top && !super::bar::flies(b) {
        super::tabs::reflow(b);
    }
}

/// Where it ends.
pub fn end(b: &Browser) -> f64 {
    let s = &b.ui.switcher;
    let r = if s.whose.get().is_some() { s.naming.frame() } else { s.track.frame() };
    r.origin.x + r.size.width
}

pub fn track(b: &Browser) -> Retained<objc2_app_kit::NSView> {
    b.ui.switcher.track.clone().into_super()
}

/// Where each of its places is in it.
pub fn seen(b: &Browser) -> Vec<objc2_foundation::NSRect> {
    b.ui.switcher.parts.borrow().iter().map(|p| p.hit.frame()).collect()
}

/// They go to where they are now in it, as it flies.
pub fn fly(b: &Browser, was: &[objc2_foundation::NSRect], wait: f64) {
    let s = &b.ui.switcher;
    let parts = s.parts.borrow();
    for (p, was) in parts.iter().zip(was) {
        let now = p.hit.frame();
        anim::travel(&p.hit, was.origin.x + was.size.width / 2.0 - now.origin.x - now.size.width / 2.0, 0.0, wait);
        if p.id == b.tabs.space() {
            s.pool.plate.ride(*was, now, volant_core::water::PANEL, wait);
        }
    }
    let top = b.settings.top;
    anim::veil(&s.plus.hit, (0..=26).map(|n| (if top { 7.0 - n as f64 } else { n as f64 - 16.0 } / 7.0).clamp(0.0, 1.0)));
}

pub fn land(b: &Browser) {
    let s = &b.ui.switcher;
    anim::release(&s.plus.hit);
    for p in s.parts.borrow().iter() {
        anim::release(&p.hit);
    }
}

pub fn is_naming(b: &Browser) -> bool {
    b.ui.switcher.whose.get().is_some() && !b.ui.switcher.naming.isHidden()
}

/// Where the middle of that one is in the window, from its top left; and whether the light under
/// the pointer is just as big as what it's under (for the smoke test).
pub fn spot(b: &Browser, i: usize) -> Option<(f64, f64)> {
    let parts = b.ui.switcher.parts.borrow();
    let r = parts.get(i).map(|p| p.hit.convertRect_toView(p.hit.bounds(), Some(&b.ui.root)))?;
    Some((r.origin.x + r.size.width / 2.0, r.origin.y + r.size.height / 2.0))
}

pub fn is_lit_right(b: &Browser, i: usize) -> bool {
    let s = &b.ui.switcher;
    s.parts.borrow().get(i).is_some_and(|p| s.pool.is_lit(&p.hit))
}

/// Opens the menu of the first one (for the smoke test).
pub fn try_menu(b: &Browser) {
    if let Some(p) = b.ui.switcher.parts.borrow().first() {
        super::actions::asked(Kind::Space, p.id as u64, &p.hit);
    }
}

/// Whether it shows every place once, side by side, with the plate behind the one in front (for the smoke test).
pub fn is_right(b: &Browser) -> bool {
    let (s, parts) = (&b.ui.switcher, b.ui.switcher.parts.borrow());
    let ends = parts.iter().try_fold(IN, |x, p| (p.hit.frame().origin.x - x).abs().lt(&0.5).then(|| x + p.hit.frame().size.width));
    let front = parts.iter().find(|p| p.id == b.tabs.space());
    parts.iter().map(|p| p.id).eq(spaces::places(b).iter().map(|p| p.id))
        && ends.is_some_and(|x| (x - (s.track.frame().size.width - IN)).abs() < 0.5)
        && front.is_some_and(|p| s.pool.plate.is_for(p.hit.frame()))
        && !s.track.isHidden()
}

pub fn is_field(b: &Browser, ptr: usize) -> bool {
    Retained::as_ptr(&b.ui.switcher.field) as usize == ptr
}

/// Whether the key was for the name's field.
pub fn key(b: &mut Browser, selector: &str) -> bool {
    match selector {
        "insertNewline:" => {
            let name = b.ui.switcher.field.stringValue().to_string();
            let whose = b.ui.switcher.whose.get();
            named(b);
            match whose {
                _ if name.trim().is_empty() => {}
                Some(None) => spaces::make(b, &name),
                Some(Some(id)) => spaces::rename(b, id, &name),
                None => {}
            }
        }
        "cancelOperation:" => named(b),
        _ => return false,
    }
    true
}

/// The field is done with, however it ended.
pub fn named(b: &mut Browser) {
    let s = &b.ui.switcher;
    if s.whose.take().is_none() {
        return;
    }
    s.naming.setHidden(true);
    s.track.setHidden(false);
    anim::arrive(&s.track, 0.0);
    if s.field.currentEditor().is_some() {
        if let Some(w) = b.tabs.active.and_then(|id| b.webs.get(&id)) {
            b.window.makeFirstResponder(Some(&w.web));
        }
    }
    update(b);
    make_room(b);
}

/// How far the plate is drawn out this moment (for the smoke test).
pub fn stretch(b: &Browser) -> f64 {
    b.ui.switcher.pool.plate.stretch()
}

// ---------------------------------------------------------------- swipes

/// Fingers have gone that far to the side: the plate goes along, the way it would go.
fn pull(b: &Browser, x: f64) {
    let s = &b.ui.switcher;
    let parts = s.parts.borrow();
    let Some(at) = parts.iter().find(|p| p.id == b.tabs.space()).map(|p| p.hit.frame()) else { return };
    // As far as there's room.
    let x = (at.origin.x - x * 0.6).min(s.track.frame().size.width - IN - at.size.width).max(IN);
    s.pool.plate.flow(rect(x, at.origin.y, at.size.width, at.size.height));
}

/// How far fingers go before it's a swipe, and which way it is before that.
const FAR: f64 = 46.0;
const TELL: f64 = 8.0;

#[derive(Clone, Copy, Default)]
struct Swipe {
    x: f64,
    y: f64,
    /// It's sideways, once that's clear.
    sideways: Option<bool>,
    done: bool,
    /// The last event, and what was said about it: views inside each other all ask.
    last: (f64, bool),
}

thread_local! {
    static SWIPE: Cell<Swipe> = const { Cell::new(Swipe { x: 0.0, y: 0.0, sideways: None, done: false, last: (0.0, false) }) };
}

/// Whether that's over what's around the tabs, and not the page.
fn over_bar(e: &NSEvent) -> bool {
    let at = e.locationInWindow();
    if !super::bar::is_top() {
        return at.x <= SIDEBAR_W;
    }
    MainThreadMarker::new().and_then(|m| e.window(m)).is_some_and(|w| at.y >= w.frame().size.height - super::bar::TOP_H)
}

/// Two fingers moved over the sidebar. True if that's for the switcher and nobody else.
pub fn swiped(e: &NSEvent) -> bool {
    let (phase, coasting) = (e.phase(), e.momentumPhase());
    if phase.is_empty() && coasting.is_empty() {
        // A wheel.
        return false;
    }
    let mut s = SWIPE.with(|s| s.get());
    if s.last.0 == e.timestamp() {
        return s.last.1;
    }
    if phase.contains(NSEventPhase::Began) {
        s = Swipe::default();
        s.sideways = (!over_bar(e)).then_some(false);
    }
    if coasting.is_empty() {
        s.x += e.scrollingDeltaX();
        s.y += e.scrollingDeltaY();
    }
    if s.sideways.is_none() && s.x.abs() + s.y.abs() > TELL {
        s.sideways = Some(s.x.abs() > s.y.abs() * 1.5);
    }
    let ours = s.sideways == Some(true);
    if ours && !s.done && s.x.abs() > FAR {
        s.done = true;
        let by = if s.x > 0.0 { -1 } else { 1 };
        super::with(move |b| {
            if b.settings.sidebar {
                spaces::step(b, by);
            }
        });
    }
    if ours && !s.done && coasting.is_empty() {
        let over = phase.intersects(NSEventPhase::Ended | NSEventPhase::Cancelled);
        let x = if over { 0.0 } else { s.x };
        super::with(move |b| pull(b, x));
    }
    s.last = (e.timestamp(), ours);
    SWIPE.with(|c| c.set(s));
    ours
}

/// Has two fingers go that far over the list of tabs (for the smoke test).
pub fn try_swipe(b: &Browser, x: i32, y: i32) {
    use objc2_core_graphics::{CGEvent, CGEventField, CGScrollEventUnit};
    const STEPS: i32 = 8;
    for i in 0..=STEPS + 1 {
        let (phase, dx, dy) = match i {
            0 => (1, 0, 0),
            i if i <= STEPS => (2, x / STEPS, y / STEPS),
            _ => (4, 0, 0),
        };
        let Some(e) = CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 2, dy, dx, 0) else { continue };
        let e = Some(&*e);
        CGEvent::set_integer_value_field(e, CGEventField::ScrollWheelEventIsContinuous, 1);
        CGEvent::set_integer_value_field(e, CGEventField::ScrollWheelEventScrollPhase, phase);
        CGEvent::set_location(e, objc2_foundation::NSPoint::new(60.0, 300.0));
        CGEvent::set_timestamp(e, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64));
        if let Some(e) = e.and_then(NSEvent::eventWithCGEvent) {
            b.ui.scroll.scrollWheel(&e);
        }
    }
}
