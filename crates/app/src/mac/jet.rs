//! The jet over the page: past the new tab page now and then (`shared::flights`
//! says when), and by in a flash when you search. How it looks and moves is
//! worked out in `volant_core::jet`; here it's put on the screen.
//!
//! It's a view of Volant's own over the page, not part of it: that way it flies
//! on while the page changes under it, and never keeps one waiting. Clicks go
//! through, and it's only there while something flies.

use super::{actions, anim, rect, theme, Browser};
use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSGraphicsContext, NSView, NSViewLayerContentsRedrawPolicy, NSWindowOcclusionState};
use objc2_core_graphics::CGContext;
use objc2_foundation::{NSPoint, NSRect, NSRunLoop, NSRunLoopCommonModes, NSTimer};
use objc2_quartz_core::{CADisplayLink, CAFrameRateRange};
use std::cell::{Cell, RefCell};
use std::time::Instant;
use volant_core::jet::{Dice, Look, Picture, Show};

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
                CGContext::fill_path(cg);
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
    beat: RefCell<Option<Beat>>,
    last: Cell<Instant>,
    /// How often it flew (for the smoke test).
    pub flown: Cell<u32>,
}

impl State {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let view = Air::alloc(mtm).set_ivars(Sky::default());
        let view: Retained<Air> = unsafe { msg_send![super(view), initWithFrame: rect(0.0, 0.0, 1.0, 1.0)] };
        view.setWantsLayer(true);
        view.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::OnSetNeedsDisplay);
        view.setHidden(true);
        Self { view, beat: RefCell::new(None), last: Cell::new(Instant::now()), flown: Cell::new(0) }
    }

    fn show(&self) -> std::cell::RefMut<'_, Show> {
        self.view.ivars().show.borrow_mut()
    }

    pub fn is_flying(&self) -> bool {
        self.show().is_flying()
    }
}

/// Whether anyone would see it, and wants to. (In the Mac's own look all that moves is Apple's: it rests.)
pub fn in_view(b: &Browser) -> bool {
    !super::glass::on() && !anim::calm() && b.window.isKeyWindow() && b.window.occlusionState().contains(NSWindowOcclusionState::Visible)
}

/// Past the page it goes, some way or other.
pub fn pass(b: &Browser, dice: &mut Dice) {
    set_out(b, |s, room| s.pass(room, dice));
}

/// Something was asked for on the new tab page: by it goes, over the page that's coming.
pub fn fly(b: &Browser) {
    if b.settings.flyby && !super::glass::on() && !anim::calm() && b.tabs.active_tab().is_some_and(|t| t.url == actions::NEWTAB) {
        set_out(b, |s, room| s.dash(room));
    }
}

fn set_out(b: &Browser, how: impl FnOnce(&mut Show, (f64, f64))) {
    let j = &b.jet;
    let whole = b.ui.content.bounds();
    let flying = j.is_flying();
    {
        let mut s = j.show();
        s.set_look(if theme::current().dark { Look::Night } else { Look::Day });
        how(&mut s, (whole.size.width, whole.size.height));
    }
    if flying {
        return;
    }
    j.view.setFrame(whole);
    j.flown.set(j.flown.get() + 1);
    j.last.set(Instant::now());
    raise(b);
    start(b);
}

/// Above the page, whichever that is now.
fn raise(b: &Browser) {
    let last = b.ui.content.subviews().lastObject();
    if last.is_none_or(|v| !std::ptr::eq(&*v, &**b.jet.view)) {
        b.ui.content.addSubview(&b.jet.view);
    }
    b.jet.view.setHidden(false);
}

/// Another tab came to the front: it isn't for that one.
pub fn front_changed(b: &Browser) {
    b.jet.show().end();
    b.jet.view.setHidden(true);
}

/// Has it drawn from now on, as often as the screen can.
fn start(b: &Browser) {
    let j = &b.jet;
    let mut beat = j.beat.borrow_mut();
    let beat = beat.get_or_insert_with(|| {
        if j.view.respondsToSelector(sel!(displayLinkWithTarget:selector:)) {
            let link = unsafe { j.view.displayLinkWithTarget_selector(&b.delegate, sel!(jetTick:)) };
            link.setPreferredFrameRateRange(CAFrameRateRange { minimum: 60.0, maximum: 120.0, preferred: 120.0 });
            unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };
            Beat::Screen(link)
        } else {
            let timer = unsafe { NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(1.0 / 60.0, &b.delegate, sel!(jetTick:), None, true) };
            unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
            Beat::Timer(timer)
        }
    });
    if let Beat::Screen(link) = beat {
        link.setPaused(false);
    }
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
    b.jet.view.setHidden(true);
}

/// The next frame.
pub fn tick(b: &mut Browser) {
    let j = &b.jet;
    let now = Instant::now();
    if !j.show().step(now.duration_since(j.last.replace(now)).as_secs_f64()) {
        return stop(b);
    }
    // (A page that was loaded ahead may have come in over it.)
    raise(b);
    j.view.setNeedsDisplay(true);
}
