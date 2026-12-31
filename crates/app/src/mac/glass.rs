//! The Mac's own look, for those who'd rather have it than Volant's: Apple's
//! Liquid Glass, its blur, its corners and its springs. It's off unless it's
//! asked for, and it's only what things are made of: everything stays where it
//! was, and as large.
//!
//! What's made of what is as Apple has it ("Materials" and "Motion" in the Human
//! Interface Guidelines, "Adopting Liquid Glass", and AppKit's own documentation):
//! glass is for what floats over the page and what the window is worked with, not
//! for the page; no glass lies on glass, so what's chosen on it is a plain plate;
//! what's on a sheet of glass is its content view; and a corner inside another
//! goes along with that one. The system draws all of it, and does so with less
//! see-through, or none, when it's been asked to.
//!
//! Before macOS 26 there's no such glass. Sheets are of the blur there was, and
//! the rest is flat.

use super::theme::{self, Rgba, Theme};
use super::views::{self, Flipped};
use super::{anim, ns, rect, ui, Browser};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, NSObject, NSObjectProtocol};
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSColor, NSColorSpace, NSGlassEffectView, NSScreen, NSUserInterfaceItemIdentification, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState,
    NSVisualEffectView, NSWindowOrderingMode, NSWorkspace, NSWorkspaceDidActivateApplicationNotification,
};
use objc2_foundation::{NSNumber, NSRect, NSRunLoop, NSRunLoopCommonModes, NSUserDefaults};
use objc2_quartz_core::{CACurrentMediaTime, CADisplayLink, CALayer};
use std::cell::{Cell, RefCell};

/// What the views of it are called, to find them by.
const NAME: &str = "glass";
/// More than half of anything: its ends are round.
const ENDS: f64 = 99.0;
/// The window's own corner is 16, and the page is half that from its edge.
const PAGE: f64 = 12.0;

/// What the slider for Liquid Glass in System Settings is kept as (macOS 27), from clear at 0 to
/// tinted at 1. The window's glass follows it by itself; what Volant puts on it or behind it does here,
/// and the glass in its pages does by glass.css.
pub const SLIDER: &str = "NSGlassTintAmount";

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    /// Where the slider is. It starts in the middle, and that's what the look is made for.
    static AMOUNT: Cell<f64> = const { Cell::new(0.5) };
    static MOVING: RefCell<Vec<Slide>> = const { RefCell::new(Vec::new()) };
    static LINK: RefCell<Option<Retained<CADisplayLink>>> = const { RefCell::new(None) };
}

pub fn on() -> bool {
    ON.with(|o| o.get())
}

/// Whether this Mac has Liquid Glass.
pub fn is_liquid() -> bool {
    AnyClass::get(c"NSGlassEffectView").is_some()
}

/// Reads the setting.
pub fn refresh(b: &Browser) {
    ON.with(|o| o.set(b.settings.glass));
    AMOUNT.with(|a| a.set(amount()));
    volant_core::water::as_apple(b.settings.glass);
}

pub fn amount() -> f64 {
    let kept = NSUserDefaults::standardUserDefaults().objectForKey(&ns(SLIDER)).and_then(|n| n.downcast::<NSNumber>().ok());
    kept.map_or(0.5, |n| n.doubleValue().clamp(0.0, 1.0))
}

/// The slider may have been moved: what goes by it does now.
pub fn follow(b: &mut Browser) {
    let now = amount();
    if on() && AMOUNT.with(|a| a.replace(now)) != now {
        theme::refresh(b);
        super::pages::slid(b);
    }
}

/// Has Volant told which app's in front, for `watch`. (A change to what's kept isn't told of by
/// macOS until it's read again.)
pub fn attend(b: &Browser) {
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: the delegate has it, and is there as long as Volant is.
    unsafe { center.addObserver_selector_name_object(&b.delegate, sel!(otherAppInFront:), Some(NSWorkspaceDidActivateApplicationNotification), None) };
}

/// While System Settings is in front, the slider's looked at a few times a second.
pub fn watch() {
    let front = || NSWorkspace::sharedWorkspace().frontmostApplication().and_then(|a| a.bundleIdentifier());
    if !on() || WATCHING.with(|w| w.get()) || front().is_none_or(|id| id.to_string() != "com.apple.systempreferences") {
        return;
    }
    WATCHING.with(|w| w.set(true));
    super::after(0.25, || {
        WATCHING.with(|w| w.set(false));
        super::with(follow);
        watch();
    });
}

/// Where it's been seen to be (for the smoke test).
pub fn slider() -> f64 {
    AMOUNT.with(|a| a.get())
}

/// How much of something there is at that place of the slider: this at its clear end, in the middle and at its other end.
fn by_slider(clear: f64, middle: f64, tinted: f64) -> f64 {
    let a = slider() * 2.0;
    if a < 1.0 { clear + (middle - clear) * a } else { middle + (tinted - middle) * (a - 1.0) }
}

// ---------------------------------------------------------------- corners and colours

/// How round something is that has corners of `r` in Volant's own look: the small are round
/// all along their ends, and the large as much more as what's in them.
pub fn round(r: f64) -> f64 {
    if !on() {
        r
    } else if r < 10.0 {
        ENDS
    } else {
        r * 1.4
    }
}

/// The same for something that high.
pub fn corner(r: f64, high: f64) -> f64 {
    round(r).min(if on() { high / 2.0 } else { r })
}

/// The accent that's chosen in System Settings, in this look.
pub fn accent() -> Option<Rgba> {
    let c = on().then(NSColor::controlAccentColor)?;
    let c = c.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
    Some(Rgba(c.redComponent(), c.greenComponent(), c.blueComponent(), c.alphaComponent()))
}

/// The colours for what lies on glass, which lets through what's behind it.
pub fn colors(t: Theme) -> Theme {
    if !on() {
        return t;
    }
    let ink = |a: f64| if t.dark { Rgba(1.0, 1.0, 1.0, a) } else { Rgba(0.0, 0.0, 0.0, a) };
    let paper = |a: f64| Rgba(1.0, 1.0, 1.0, a);
    // (The accent is the one that's been chosen in System Settings.)
    let accent = accent().filter(|_| !theme::is_private(&t)).unwrap_or(t.accent);
    Theme {
        fill: if is_liquid() { ink(0.0) } else { ink(0.06) },
        raised: paper(if t.dark { 0.20 } else { 0.80 }),
        active: if t.dark { paper(0.15) } else { paper(0.72) },
        hover: ink(if t.dark { 0.09 } else { 0.06 }),
        text2: ink(if t.dark { 0.72 } else { 0.62 }),
        text3: ink(if t.dark { 0.48 } else { 0.42 }),
        accent,
        accent_soft: Rgba(accent.0, accent.1, accent.2, 0.22),
        scrim: Rgba(0.0, 0.0, 0.0, if t.dark { 0.28 } else { 0.12 }),
        panel: ink(0.0),
        sheet: ink(0.0),
        mark: ink(if t.dark { 0.14 } else { 0.09 }),
        ..t
    }
}

// ---------------------------------------------------------------- what it's made of

/// A sheet of glass, and what's on it.
pub struct Sheet {
    pub view: Retained<NSView>,
    pub inner: Retained<Flipped>,
}

impl Sheet {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let inner = Flipped::new(rect(0.0, 0.0, 1.0, 1.0), mtm);
        if is_liquid() {
            let g = NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(mtm), rect(0.0, 0.0, 1.0, 1.0));
            g.setContentView(Some(&inner));
            return Self { view: g.into_super(), inner };
        }
        let v = blur(NSVisualEffectMaterial::Popover, NSVisualEffectBlendingMode::WithinWindow, mtm);
        v.setWantsLayer(true);
        if let Some(l) = v.layer() {
            views::set_continuous(&l);
            l.setMasksToBounds(true);
        }
        inner.setAutoresizingMask(all());
        v.addSubview(&inner);
        Self { view: v.into_super(), inner }
    }

    pub fn paint(&self) {
        if is_liquid() {
            return tint(&self.view, false);
        }
        // Before there was glass, what floats is lighter than what it's over, with a fine line round it.
        let dark = theme::current().dark;
        views::fill(&self.inner, Rgba(1.0, 1.0, 1.0, if dark { 0.05 } else { 0.55 }));
        if let Some(l) = self.view.layer() {
            rim(&l, if dark { Rgba(1.0, 1.0, 1.0, 0.22) } else { Rgba(0.0, 0.0, 0.0, 0.16) });
        }
    }
}

fn all() -> NSAutoresizingMaskOptions {
    NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable
}

fn blur(what: NSVisualEffectMaterial, how: NSVisualEffectBlendingMode, mtm: MainThreadMarker) -> Retained<NSVisualEffectView> {
    let v = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), rect(0.0, 0.0, 1.0, 1.0));
    v.setMaterial(what);
    v.setBlendingMode(how);
    v.setState(NSVisualEffectState::FollowsWindowActiveState);
    v
}

fn as_glass(v: &NSView) -> Option<&NSGlassEffectView> {
    // (Asking for the class where there's none would end Volant.)
    if is_liquid() { v.downcast_ref() } else { None }
}

/// An edge as thin as one of the screen's own dots, on what it's the edge of.
fn rim(l: &CALayer, c: Rgba) {
    let dots = NSScreen::mainScreen(MainThreadMarker::new().expect("main thread")).map_or(1.0, |s| s.backingScaleFactor());
    l.setBorderWidth(if c.3 > 0.0 { 1.0 / dots } else { 0.0 });
    l.setBorderColor(Some(&theme::cg(c)));
}

/// Private tabs' glass is stained. Buttons' is whiter than a light window, as Safari's are; but
/// not in a window that isn't in front, where macOS makes any stain grey.
fn tint(v: &NSView, button: bool) {
    if let Some(g) = as_glass(v) {
        let t = theme::current();
        let front = v.window().is_some_and(|w| w.isMainWindow());
        let stain = if theme::is_private(&t) {
            Some(Rgba(t.side.0, t.side.1, t.side.2, 0.55))
        } else {
            (button && !t.dark && front).then(|| Rgba(1.0, 1.0, 1.0, by_slider(0.1, 0.6, 0.9)))
        };
        g.setTintColor(stain.map(theme::ns).as_deref());
    }
}

/// The window came to the front, or something else did.
pub fn front(b: &Browser) {
    if on() {
        b.ui.surfaces().iter().filter_map(|s| under(s.0)).for_each(|v| tint(&v, true));
    }
}

fn set_round(v: &NSView, r: f64) {
    match (as_glass(v), v.layer()) {
        (Some(g), _) if g.cornerRadius() != r => g.setCornerRadius(r),
        (None, Some(l)) => l.setCornerRadius(r),
        _ => {}
    }
}

fn under(host: &NSView) -> Option<Retained<NSView>> {
    host.subviews().firstObject().filter(|v| is_glass(v))
}

fn put_under(host: &NSView, v: &NSView) {
    v.setIdentifier(Some(&ns(NAME)));
    v.setFrame(host.bounds());
    v.setAutoresizingMask(all());
    host.addSubview_positioned_relativeTo(v, NSWindowOrderingMode::Below, None);
}

/// Whether that's glass or blur, or something for it.
pub fn is_glass(v: &NSView) -> bool {
    v.identifier().is_some_and(|i| i.to_string() == NAME)
}

/// Has glass behind what's in `host`, or takes it away.
pub fn behind(host: &NSView, there: bool, r: f64) {
    if let Some(l) = host.layer() {
        l.setCornerRadius(r);
    }
    match under(host) {
        Some(v) if there && on() => {
            set_round(&v, r);
            tint(&v, true);
        }
        Some(v) => v.removeFromSuperview(),
        None if there && on() && is_liquid() => {
            let v = NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(host.mtm()), host.bounds());
            put_under(host, &v);
            // Under what flows from one to another there, which is a layer and no view.
            v.setWantsLayer(true);
            if let Some(l) = v.layer() {
                l.setZPosition(-3.0);
            }
            v.setCornerRadius(r);
            tint(&v, true);
        }
        None => {}
    }
}

/// `v` is drawn out to these widths, one each frame: so is the glass in it.
pub fn stretch(v: &NSView, wide: impl Iterator<Item = f64>) {
    if let Some(g) = on().then(|| under(v)).flatten() {
        let (r, high) = (v.layer().map_or(0.0, |l| l.cornerRadius()), v.bounds().size.height);
        slide(&g, None, wide.map(|w| rect(0.0, 0.0, w, high)).collect(), r);
    }
}

/// The window is a blur of what's behind it, and what's on it is glass.
pub fn dress(b: &Browser) {
    let ui = &b.ui;
    let has = under(&ui.root);
    if on() {
        let back = has.unwrap_or_else(|| {
            let v = blur(NSVisualEffectMaterial::Sidebar, NSVisualEffectBlendingMode::BehindWindow, b.mtm);
            let stain = Flipped::new(rect(0.0, 0.0, 1.0, 1.0), b.mtm);
            stain.setAutoresizingMask(all());
            v.addSubview(&stain);
            put_under(&ui.root, &v);
            v.into_super()
        });
        if let Some(stain) = back.subviews().firstObject() {
            // (The clearer the page on it, the more this is of its own shade: see `page`.)
            let t = theme::current();
            let a = by_slider(if t.dark { 0.09 } else { 0.05 }, 0.0, 0.0);
            let shade = if t.dark { Rgba(1.0, 1.0, 1.0, a) } else { Rgba(0.0, 0.0, 0.0, a) };
            views::fill(&stain, if theme::is_private(&t) { Rgba(t.side.0, t.side.1, t.side.2, 0.62) } else { shade });
        }
        views::fill(&ui.root, Rgba(0.0, 0.0, 0.0, 0.0));
    } else if let Some(v) = has {
        v.removeFromSuperview();
    }
    for (v, r, high) in ui.surfaces() {
        behind(v, true, corner(r, high));
    }
    ui.nav.setHidden(!on());
    fit(b);
    if let Some(l) = ui.content.layer() {
        l.setCornerRadius(if on() { PAGE } else { ui::PAGE_ROUND });
    }
}

/// The new tab page has no paper of its own, as Safari's start page has none: there's a wash over
/// the window's blur, and its glass has that to bend. Any other page is on paper.
/// However clear it is, it's told from the window around it: there's always some of the wash, and
/// it has the edge that a pane has, which shows the more the less there is of that.
pub fn page(b: &Browser) {
    let sheer = on() && b.tabs.active_tab().is_some_and(|t| t.url == super::actions::NEWTAB);
    if let Some(w) = b.tabs.active.and_then(|id| b.webs.get(&id)) {
        super::web::set_paper(&w.web, !sheer);
    }
    let t = theme::current();
    // (In the dark there's little to tell two greys by, so the clear end's wash is black.)
    let (Rgba(r, g, bl, a), k) = (t.content, if sheer && t.dark { by_slider(0.0, 1.0, 1.0) } else { 1.0 });
    views::fill(&b.ui.content, Rgba(r * k, g * k, bl * k, if sheer { by_slider(0.34, if t.dark { 0.42 } else { 0.5 }, 0.85) } else { a }));
    if let Some(l) = b.ui.content.layer() {
        let ink = if t.dark { Rgba(1.0, 1.0, 1.0, by_slider(0.17, 0.1, 0.08)) } else { Rgba(0.0, 0.0, 0.0, by_slider(0.11, 0.06, 0.05)) };
        rim(&l, if sheer { ink } else { Rgba(0.0, 0.0, 0.0, 0.0) });
    }
}

/// The button for a new tab is one of the tabs at the side, and a button of its own along the top.
pub fn fit(b: &Browser) {
    let high = b.ui.new_tab.frame().size.height;
    behind(&b.ui.new_tab, b.settings.top, corner(8.0, high));
}

// ---------------------------------------------------------------- how a sheet moves

/// Something on its way through these places, a sixtieth of a second each.
struct Slide {
    view: Retained<NSView>,
    inner: Option<Retained<Flipped>>,
    all: Vec<NSRect>,
    round: f64,
    since: f64,
}

impl Slide {
    /// It's where it is after that many seconds. False once it's there.
    fn show(&self, secs: f64) -> bool {
        let (n, last) = (secs * 60.0, self.all.len() - 1);
        let (i, part) = (n as usize, n.fract());
        let r = if i >= last { self.all[last] } else { between(self.all[i], self.all[i + 1], part) };
        self.view.setFrame(r);
        set_round(&self.view, self.round.min(r.size.width / 2.0).min(r.size.height / 2.0));
        if let Some(v) = &self.inner {
            // What's on it stays where it is while it grows.
            v.setBoundsOrigin(r.origin);
        }
        self.view.layoutSubtreeIfNeeded();
        i < last
    }
}

fn between(a: NSRect, b: NSRect, k: f64) -> NSRect {
    let m = |a: f64, b: f64| a + (b - a) * k;
    rect(m(a.origin.x, b.origin.x), m(a.origin.y, b.origin.y), m(a.size.width, b.size.width), m(a.size.height, b.size.height))
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; Beat does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct Beat;

    impl Beat {
        #[unsafe(method(tick:))]
        fn tick(&self, l: &CADisplayLink) {
            // (When this is on the screen, and with it what Core Animation moves.)
            let now = l.targetTimestamp();
            let mut all = MOVING.with(|m| std::mem::take(&mut *m.borrow_mut()));
            all.retain(|s| s.show((now - s.since).max(0.0)));
            let none = MOVING.with(|m| {
                let mut m = m.borrow_mut();
                m.append(&mut all);
                m.is_empty()
            });
            if none {
                if let Some(l) = LINK.with(|l| l.borrow_mut().take()) {
                    l.invalidate();
                }
            }
        }
    }
);

/// Takes a sheet through these places, and leaves it at the last. (AppKit has to lay the
/// glass out for each size: Core Animation alone would only draw its edges further apart.)
pub fn slide(view: &NSView, inner: Option<&Flipped>, all: Vec<NSRect>, round: f64) {
    MOVING.with(|m| m.borrow_mut().retain(|s| !std::ptr::eq(&*s.view, view)));
    if all.is_empty() {
        return;
    }
    let s = Slide { view: view.retain(), inner: inner.map(|v| v.retain()), all, round, since: CACurrentMediaTime() };
    let can = anim::on() && s.all.len() > 2 && view.window().is_some() && view.respondsToSelector(sel!(displayLinkWithTarget:selector:));
    if !can {
        s.show(f64::MAX);
        return;
    }
    s.show(0.0);
    MOVING.with(|m| m.borrow_mut().push(s));
    LINK.with(|l| {
        l.borrow_mut().get_or_insert_with(|| {
            let beat: Retained<Beat> = unsafe { msg_send![super(Beat::alloc(view.mtm()).set_ivars(())), init] };
            // SAFETY: the link keeps its target, and `tick:` takes the link. It's on the window, which stays.
            unsafe {
                let on = view.window().and_then(|w| w.contentView()).unwrap_or_else(|| view.retain());
                let l = on.displayLinkWithTarget_selector(&beat, sel!(tick:));
                l.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes);
                l
            }
        });
    });
}

/// How much glass there is in the window, and how much of the blur (for the smoke test).
pub fn count(b: &Browser) -> (usize, usize) {
    fn go(v: &NSView, n: &mut (usize, usize)) {
        n.0 += as_glass(v).is_some() as usize;
        n.1 += v.downcast_ref::<NSVisualEffectView>().is_some() as usize;
        v.subviews().iter().for_each(|v| go(&v, n));
    }
    let mut n = (0, 0);
    go(&b.ui.root, &mut n);
    n
}
