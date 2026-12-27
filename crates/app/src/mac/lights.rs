//! The window's red, yellow and green buttons, held level with Volant's own.
//!
//! macOS lays the title bar out again whenever it likes: when the title
//! changes, which is on every page, when the window gains or loses the focus,
//! when it looks different or changes size. Each time it puts the buttons back
//! in the corner. There's no telling when it will, so Volant doesn't guess: it
//! watches the buttons themselves, and puts them back as they're moved. macOS
//! doesn't say so every time (the green one can move without a word), so it
//! also looks each time the app has done what it had to and is about to draw.
//! (The title bar is laid out last of all, on the way to being drawn. So Volant
//! has that done first, and then looks.) That's a few comparisons, and none at
//! all while nothing happens.

use super::delegate::Delegate;
use super::rect;
use objc2::rc::Retained;
use objc2::{sel, Message};
use objc2_app_kit::{NSView, NSViewFrameDidChangeNotification, NSWindow, NSWindowButton, NSWindowStyleMask};
use objc2_core_foundation::{kCFRunLoopCommonModes, CFRunLoop, CFRunLoopActivity, CFRunLoopObserver};
use objc2_foundation::{NSNotificationCenter, NSPoint, NSRect};
use objc2_quartz_core::CATransaction;
use std::cell::{Cell, RefCell};
use std::time::Instant;

/// The middle of the row of buttons, from the top of the window: the sidebar's own are 28 tall at 13.
pub const CENTER_Y: f64 = 27.0;
const LEFT: f64 = 18.0;
/// More than this in a second, and something is pulling the other way: let go for a moment.
const MOST: u32 = 240;
/// Core Animation draws at 2,000,000 in the order of things to do before a rest.
const BEFORE_DRAWING: isize = 1_999_000;
const AFTER_DRAWING: isize = 2_001_000;

struct Held {
    window: Retained<NSWindow>,
    delegate: Retained<Delegate>,
    /// The buttons and what they're in. (macOS may swap them for others.)
    watched: Vec<Retained<NSView>>,
}

thread_local! {
    static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
    static LOOKING_AGAIN: Cell<bool> = const { Cell::new(false) };
    static PLACING: Cell<bool> = const { Cell::new(false) };
    /// Where the row of buttons ends.
    static END: Cell<f64> = const { Cell::new(72.0) };
    /// How often they've been put back, ever and within this second.
    static MOVED: Cell<u32> = const { Cell::new(0) };
    static PULLED: Cell<bool> = const { Cell::new(false) };
    /// How often the title bar's layout moved them just before they were drawn, and how often they were drawn elsewhere.
    static CAUGHT: Cell<u32> = const { Cell::new(0) };
    static DRAWN: Cell<u32> = const { Cell::new(0) };
    static LATELY: Cell<(Option<Instant>, u32)> = const { Cell::new((None, 0)) };
}

/// Holds `window`'s buttons in place from now on.
pub fn hold(window: &NSWindow, delegate: &Delegate) {
    HELD.with(|h| *h.borrow_mut() = Some(Held { window: window.retain(), delegate: delegate.retain(), watched: Vec::new() }));
    place();
    let look = |order: isize, then: fn()| {
        let look = block2::RcBlock::new(move |_: *mut CFRunLoopObserver, _: CFRunLoopActivity| then());
        let when = CFRunLoopActivity::BeforeWaiting | CFRunLoopActivity::Exit;
        let observer = unsafe { CFRunLoopObserver::with_handler(None, when.0, true, order, Some(&look)) };
        if let Some(main) = CFRunLoop::main() {
            main.add_observer(observer.as_deref(), unsafe { kCFRunLoopCommonModes });
        }
    };
    look(BEFORE_DRAWING, before_drawing);
    look(AFTER_DRAWING, after_drawing);
}

fn before_drawing() {
    moved();
    let window = HELD.with(|h| h.try_borrow().ok().and_then(|h| h.as_ref().map(|h| h.window.clone())));
    let Some(window) = window.filter(|w| w.isVisible()) else { return };
    let before = times_moved();
    window.layoutIfNeeded();
    moved();
    if times_moved() != before {
        CAUGHT.with(|c| c.set(c.get() + 1));
    }
}

/// Should they have been drawn elsewhere all the same, they're drawn again at once, not whenever there's something else to do.
fn after_drawing() {
    let before = times_moved();
    moved();
    if times_moved() != before {
        DRAWN.with(|d| d.set(d.get() + 1));
        CATransaction::flush();
    }
}

/// How often they were moved just before they were drawn (and put back in time), and how often they were drawn elsewhere.
pub fn at_drawing() -> (u32, u32) {
    (CAUGHT.with(|c| c.get()), DRAWN.with(|d| d.get()))
}

/// The x just after the last of them.
pub fn end() -> f64 {
    END.with(|e| e.get())
}

/// How often macOS moved them, and they were put back.
pub fn times_moved() -> u32 {
    MOVED.with(|m| m.get())
}

/// One of the views moved, or may have.
pub fn moved() {
    // (By Volant, just now.)
    if PLACING.with(|p| p.get()) || PULLED.with(|p| p.get()) {
        return;
    }
    if !place() {
        return;
    }
    MOVED.with(|m| m.set(m.get() + 1));
    // Whatever moved them may not be done.
    if !LOOKING_AGAIN.with(|l| l.replace(true)) {
        super::later(|| LOOKING_AGAIN.with(|l| l.set(false)));
    }
    let now = Instant::now();
    let (since, n) = LATELY.with(|l| l.get());
    let fresh = since.is_none_or(|s| now.duration_since(s).as_secs_f64() > 1.0);
    LATELY.with(|l| l.set(if fresh { (Some(now), 1) } else { (since, n + 1) }));
    if n == MOST && !fresh {
        PULLED.with(|p| p.set(true));
        super::after(1.1, || {
            PULLED.with(|p| p.set(false));
            place();
        });
    }
}

/// Puts them where they belong. True if they weren't there.
pub fn place() -> bool {
    if PLACING.with(|p| p.replace(true)) {
        return false;
    }
    let changed = HELD.with(|h| h.try_borrow_mut().ok().and_then(|mut h| h.as_mut().map(put))).unwrap_or(false);
    PLACING.with(|p| p.set(false));
    changed
}

fn buttons(window: &NSWindow) -> Option<Vec<Retained<NSView>>> {
    let all: Vec<Retained<NSView>> = [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton]
        .iter()
        .filter_map(|&k| window.standardWindowButton(k))
        .map(|b| b.into_super().into_super())
        .collect();
    (all.len() == 3).then_some(all)
}

fn put(held: &mut Held) -> bool {
    let window = &held.window;
    let Some(all) = buttons(window) else { return false };
    let Some(bar) = (unsafe { all[0].superview() }) else { return false };
    let Some(holder) = (unsafe { bar.superview() }) else { return false };
    let views: Vec<Retained<NSView>> = all.iter().cloned().chain([bar.clone(), holder.clone()]).collect();
    if views.len() != held.watched.len() || views.iter().zip(&held.watched).any(|(a, b)| !std::ptr::eq(&**a, &**b)) {
        watch(held, views);
    }
    let window = &held.window;
    if window.styleMask().contains(NSWindowStyleMask::FullScreen) {
        return false;
    }
    let mut changed = false;
    let mut set = |v: &NSView, to: NSRect| {
        if !same(v.frame(), to) {
            v.setFrame(to);
            changed = true;
        }
    };
    // A title bar twice as tall as their middle is low, at the top of the window, and the buttons in the middle of it.
    let tall = CENTER_Y * 2.0;
    let (wide, high) = (window.frame().size.width, window.frame().size.height);
    set(&holder, rect(0.0, high - tall, wide, tall));
    set(&bar, rect(0.0, 0.0, wide, tall));
    let (first, second) = (all[0].frame(), all[1].frame());
    // (Never so close, or so far, that it can only be halfway through something.)
    let gap = (second.origin.x - first.origin.x).clamp(18.0, 26.0);
    for (i, b) in all.iter().enumerate() {
        let size = b.frame().size;
        let at = NSPoint::new(LEFT + gap * i as f64, ((tall - size.height) / 2.0).round());
        set(b, NSRect::new(at, size));
    }
    END.with(|e| e.set(LEFT + gap * 2.0 + all[2].frame().size.width));
    changed
}

fn watch(held: &mut Held, views: Vec<Retained<NSView>>) {
    let center = NSNotificationCenter::defaultCenter();
    let name = unsafe { NSViewFrameDidChangeNotification };
    for v in &held.watched {
        unsafe { center.removeObserver_name_object(&held.delegate, Some(name), Some(v)) };
    }
    for v in &views {
        v.setPostsFrameChangedNotifications(true);
        unsafe { center.addObserver_selector_name_object(&held.delegate, sel!(lightsMoved:), Some(name), Some(v)) };
    }
    held.watched = views;
}

fn same(a: NSRect, b: NSRect) -> bool {
    let near = |x: f64, y: f64| (x - y).abs() < 0.5;
    near(a.origin.x, b.origin.x) && near(a.origin.y, b.origin.y) && near(a.size.width, b.size.width) && near(a.size.height, b.size.height)
}

/// Where the middle of each button is, from the top left of the window (for the smoke test).
pub fn middles(window: &NSWindow) -> Vec<(f64, f64)> {
    let high = window.frame().size.height;
    buttons(window)
        .unwrap_or_default()
        .iter()
        .map(|b| {
            let r = b.convertRect_toView(b.bounds(), None);
            (r.origin.x + r.size.width / 2.0, high - r.origin.y - r.size.height / 2.0)
        })
        .collect()
}
