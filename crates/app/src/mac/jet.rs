//! The jet over the new tab page, and by it when you search. How it looks and
//! moves is worked out in `volant_core::jet`; here it's put on the screen.
//!
//! It's a view of Volant's own over the page, not part of it: that way it flies
//! on while the page changes under it, and never keeps one waiting. Clicks go
//! through. The page says where the jet's place is.

use super::{actions, anim, rect, theme, Browser};
use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSGraphicsContext, NSView, NSViewLayerContentsRedrawPolicy, NSWindowOcclusionState};
use objc2_core_graphics::{CGContext, CGLineJoin, CGPathDrawingMode};
use objc2_foundation::{NSPoint, NSRect, NSRunLoop, NSRunLoopCommonModes, NSTimer};
use objc2_quartz_core::{CADisplayLink, CAFrameRateRange};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Instant;
use volant_core::jet::{Look, Perch, Picture, Show};
use volant_core::tabs::TabId;

/// The room it has where it hangs, and where in that it does.
const ROOM: (f64, f64) = (420.0, 122.0);
const LOW: f64 = 48.0;
const LONG: f64 = 180.0;

#[derive(Default)]
pub struct Sky {
    show: RefCell<Show>,
    picture: RefCell<Picture>,
}

define_class!(
    // SAFETY: NSView has no subclassing requirements; Air does not implement Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Sky]
    pub struct Air;

    impl Air {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _p: NSPoint) -> Option<Retained<NSView>> {
            None
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _r: NSRect) {
            let Some(g) = NSGraphicsContext::currentContext() else { return };
            let cg = g.CGContext();
            let cg = Some(&*cg);
            let mut p = self.ivars().picture.borrow_mut();
            self.ivars().show.borrow().draw(&mut p);
            CGContext::set_line_join(cg, CGLineJoin::Round);
            CGContext::set_line_width(cg, 0.6);
            for s in &p.shapes {
                CGContext::begin_path(cg);
                for (i, at) in p.corners(s).iter().enumerate() {
                    if i == 0 {
                        CGContext::move_to_point(cg, at[0], at[1]);
                    } else {
                        CGContext::add_line_to_point(cg, at[0], at[1]);
                    }
                }
                CGContext::close_path(cg);
                let [r, g, b, a] = s.color;
                CGContext::set_rgb_fill_color(cg, r, g, b, a);
                if s.edge {
                    CGContext::set_rgb_stroke_color(cg, r, g, b, a);
                }
                CGContext::draw_path(cg, if s.edge { CGPathDrawingMode::FillStroke } else { CGPathDrawingMode::Fill });
            }
        }
    }
);

/// What calls for the next frame: the screen itself, or before macOS 14 a timer.
enum Beat {
    Screen(Retained<CADisplayLink>),
    Timer(Retained<NSTimer>),
}

pub struct State {
    view: Retained<Air>,
    /// Where the jet's place is on each new tab page.
    places: RefCell<HashMap<TabId, (f64, f64)>>,
    beat: RefCell<Option<Beat>>,
    running: Cell<bool>,
    last: Cell<Instant>,
    /// It flew, ever (for the smoke test).
    pub flown: Cell<u32>,
}

impl State {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let view = Air::alloc(mtm).set_ivars(Sky::default());
        let view: Retained<Air> = unsafe { msg_send![super(view), initWithFrame: rect(0.0, 0.0, ROOM.0, ROOM.1)] };
        view.setWantsLayer(true);
        view.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::OnSetNeedsDisplay);
        view.setHidden(true);
        Self { view, places: RefCell::default(), beat: RefCell::new(None), running: Cell::new(false), last: Cell::new(Instant::now()), flown: Cell::new(0) }
    }

    fn show(&self) -> std::cell::RefMut<'_, Show> {
        self.view.ivars().show.borrow_mut()
    }

    pub fn is_flying(&self) -> bool {
        self.show().is_flying()
    }

    pub fn is_hanging(&self) -> bool {
        self.show().is_hanging()
    }
}

/// A new tab page says where the middle of the jet's place is, or that there's no room for it now.
pub fn perch(b: &mut Browser, tab: Option<TabId>, at: &str) {
    let Some(id) = tab else { return };
    let at = at.split_once(',').and_then(|(x, y)| Some((x.parse::<f64>().ok()?, y.parse::<f64>().ok()?))).filter(|(x, y)| x.is_finite() && y.is_finite());
    match at {
        Some(at) => b.jet.places.borrow_mut().insert(id, at),
        None => b.jet.places.borrow_mut().remove(&id),
    };
    settle(b);
}

/// Where it belongs, if the tab in front has a place for it.
fn place(b: &Browser) -> Option<(f64, f64)> {
    if !b.settings.jet {
        return None;
    }
    let tab = b.tabs.active_tab().filter(|t| t.url == actions::NEWTAB)?;
    let at = *b.jet.places.borrow().get(&tab.id)?;
    let zoom = unsafe { b.webs.get(&tab.id)?.web.pageZoom() };
    Some((at.0 * zoom, at.1 * zoom))
}

/// Hangs the jet where it should be now, or has it go from where it shouldn't.
pub fn settle(b: &Browser) {
    let j = &b.jet;
    if j.is_flying() {
        return;
    }
    let Some((x, y)) = place(b) else {
        if j.is_hanging() {
            j.show().leave();
            go_on(b);
        }
        return;
    };
    j.view.setFrame(rect((x - ROOM.0 / 2.0).round(), (y - LOW).round(), ROOM.0, ROOM.1));
    {
        let mut s = j.show();
        s.set_look(if theme::current().dark { Look::Night } else { Look::Day });
        s.set_calm(anim::calm());
        s.place(ROOM.0 / 2.0, LOW);
        if !s.is_hanging() {
            s.hang(Perch { x: ROOM.0 / 2.0, y: LOW, long: LONG });
        }
        j.view.setAlphaValue(s.opacity());
    }
    raise(b);
    go_on(b);
}

/// Above the page, whichever that is now.
fn raise(b: &Browser) {
    let last = b.ui.content.subviews().lastObject();
    if last.is_none_or(|v| !std::ptr::eq(&*v, &**b.jet.view)) {
        b.ui.content.addSubview(&b.jet.view);
    }
    b.jet.view.setHidden(false);
}

/// Something was asked for on the new tab page: off it goes, over the page that's coming.
pub fn fly(b: &mut Browser) {
    let j = &b.jet;
    if !b.settings.flyby || anim::calm() || j.is_flying() || b.tabs.active_tab().is_none_or(|t| t.url != actions::NEWTAB) {
        return;
    }
    let (from, whole) = (j.view.frame(), b.ui.content.bounds());
    {
        let mut s = j.show();
        // The same jet, seen from the corner of the whole page.
        s.set_look(if theme::current().dark { Look::Night } else { Look::Day });
        s.carry(from.origin.x, from.origin.y);
        s.fly((whole.size.width, whole.size.height));
    }
    j.view.setFrame(whole);
    j.flown.set(j.flown.get() + 1);
    raise(b);
    go_on(b);
}

/// Something was typed on the page in front.
pub fn typed(b: &Browser) {
    if b.jet.is_hanging() {
        b.jet.show().twitch();
        go_on(b);
    }
}

/// Someone's there again.
pub fn stir(b: &Browser) {
    if b.jet.is_hanging() {
        b.jet.show().stir();
        go_on(b);
    }
}

/// Another tab came to the front: a flight isn't for that one.
pub fn front_changed(b: &Browser) {
    b.jet.show().end();
    b.jet.view.setHidden(true);
}

pub fn closed(b: &Browser, id: TabId) {
    b.jet.places.borrow_mut().remove(&id);
}

/// Has it drawn from now on, until nothing moves any more.
fn go_on(b: &Browser) {
    let j = &b.jet;
    if !j.running.replace(true) {
        j.last.set(Instant::now());
    }
    let mut beat = j.beat.borrow_mut();
    let beat = beat.get_or_insert_with(|| {
        if j.view.respondsToSelector(sel!(displayLinkWithTarget:selector:)) {
            let link = unsafe { j.view.displayLinkWithTarget_selector(&b.delegate, sel!(jetTick:)) };
            unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };
            Beat::Screen(link)
        } else {
            let timer = unsafe { NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(1.0 / 60.0, &b.delegate, sel!(jetTick:), None, true) };
            unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
            Beat::Timer(timer)
        }
    });
    if let Beat::Screen(link) = beat {
        // Half as often as the screen can, but for a flight.
        let (least, most) = if j.is_flying() { (60.0, 120.0) } else { (20.0, 30.0) };
        link.setPreferredFrameRateRange(CAFrameRateRange { minimum: least, maximum: most, preferred: most });
        link.setPaused(false);
    }
    // The first frame is drawn even if there's no second.
    j.view.setNeedsDisplay(true);
}

fn stop(b: &Browser) {
    let mut beat = b.jet.beat.borrow_mut();
    match &*beat {
        Some(Beat::Screen(link)) => link.setPaused(true),
        Some(Beat::Timer(t)) => {
            t.invalidate();
            *beat = None;
        }
        None => {}
    }
    b.jet.running.set(false);
}

/// The next frame.
pub fn tick(b: &mut Browser) {
    let j = &b.jet;
    if !j.running.get() {
        return stop(b);
    }
    let flying = j.is_flying();
    // Nobody can see it hanging there.
    if !flying && !b.window.occlusionState().contains(NSWindowOcclusionState::Visible) {
        return stop(b);
    }
    if j.is_hanging() && b.window.isKeyWindow() {
        let at = j.view.convertPoint_fromView(b.window.mouseLocationOutsideOfEventStream(), None);
        j.show().point(at.x, at.y);
    }
    let now = Instant::now();
    let more = j.show().step(now.duration_since(j.last.replace(now)).as_secs_f64());
    j.view.setAlphaValue(j.show().opacity());
    j.view.setNeedsDisplay(true);
    if !more {
        if !j.is_hanging() {
            j.view.setHidden(true);
        }
        stop(b);
        if flying {
            // Nothing came of it, perhaps, and the page is still there.
            settle(b);
        }
    }
}
