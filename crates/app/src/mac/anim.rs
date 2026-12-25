//! Small movements of the window's own parts. Volant puts a thing where it
//! belongs at once, and has Core Animation show it getting there: nothing waits
//! for a movement, and nothing runs once it's over. With them turned off, here
//! or in the system's settings, everything is just where it belongs.

use super::{after, ns, Browser};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::Message;
use objc2_app_kit::{NSView, NSWorkspace};
use objc2_core_graphics::CGColor;
use objc2_foundation::{NSArray, NSNumber, NSRect, NSString, NSValue};
use objc2_quartz_core::{CABasicAnimation, CAKeyframeAnimation, CAMediaTiming, CAMediaTimingFunction, CATransform3D, NSValueCATransform3DAdditions};
use std::cell::Cell;
use volant_core::jet::smooth;
use volant_core::water::{self, Pull, BACK, OPEN};

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    /// The smoke test wants to see things move, on machines that are set not to.
    static INSISTED: Cell<bool> = const { Cell::new(false) };
    static CALM: Cell<bool> = const { Cell::new(false) };
}

/// Reads the settings, Volant's and the system's.
pub fn refresh(b: &Browser) {
    let calm = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() && !INSISTED.with(|i| i.get());
    CALM.with(|c| c.set(calm));
    ON.with(|o| o.set(b.settings.motion && !calm));
}

/// Moves things whatever the system asks (for the smoke test).
pub fn insist(b: &Browser) {
    INSISTED.with(|i| i.set(true));
    refresh(b);
}

/// Whether the system asks for things not to move.
pub fn calm() -> bool {
    CALM.with(|c| c.get())
}

pub fn on() -> bool {
    ON.with(|o| o.get())
}

/// How something is off from where it belongs: moved right and down, how big, how far turned.
#[derive(Clone, Copy)]
struct Off {
    x: f64,
    y: f64,
    size: f64,
    turn: f64,
}

const RIGHT_THERE: Off = Off { x: 0.0, y: 0.0, size: 1.0, turn: 0.0 };

/// Shows `v` off its place by `how(t)` as t goes from 0 to 1.
fn play(v: &NSView, secs: f64, how: impl Fn(f64) -> Off) {
    let n = (secs * 60.0).ceil() as usize;
    show(v, 0.0, (0..=n).map(|i| how(i as f64 / n as f64)));
}

/// The same with how far water has come: from 0 to 1 and a little over.
fn flow(v: &NSView, pull: Pull, wait: f64, how: impl Fn(f64) -> Off) {
    show(v, wait, water::pour(pull, 60.0).into_iter().map(how));
}

/// Shows `v` off its place by each of these for a sixtieth of a second, after a wait.
fn show(v: &NSView, wait: f64, all: impl Iterator<Item = Off>) {
    put(v, wait, all, false);
}

/// Shows `v` moved right and down by each of these, and has it stay at the last until it's [`release`]d.
pub fn carry(v: &NSView, all: impl Iterator<Item = (f64, f64)>) {
    put(v, 0.0, all.map(|(x, y)| Off { x, y, ..RIGHT_THERE }), true);
}

/// Shows this much of `v` at each frame, and has it stay so until it's [`release`]d.
pub fn veil(v: &NSView, all: impl Iterator<Item = f64>) {
    let Some(layer) = v.layer().filter(|_| on()) else { return };
    let whole = v.alphaValue();
    let steps: Vec<Retained<AnyObject>> = all.map(|s| NSNumber::new_f64(s * whole).into_super().into_super().into_super()).collect();
    let a = CAKeyframeAnimation::animationWithKeyPath(Some(&ns("opacity")));
    unsafe { a.setValues(Some(&NSArray::from_retained_slice(&steps))) };
    a.setDuration((steps.len().max(2) - 1) as f64 / 60.0);
    a.setRemovedOnCompletion(false);
    a.setFillMode(unsafe { objc2_quartz_core::kCAFillModeForwards });
    layer.addAnimation_forKey(&a, Some(&ns("volant.veil")));
}

/// `v` is where it is again, and all there.
pub fn release(v: &NSView) {
    if let Some(l) = v.layer() {
        l.removeAnimationForKey(&ns("volant.veil"));
        l.removeAnimationForKey(&ns("volant.move"));
    }
}

fn put(v: &NSView, wait: f64, all: impl Iterator<Item = Off>, stays: bool) {
    let Some(layer) = v.layer().filter(|_| on()) else { return };
    // Which way is down, where it is.
    let down = if unsafe { v.superview() }.is_some_and(|s| s.isFlipped()) { 1.0 } else { -1.0 };
    let (size, anchor) = (v.bounds().size, layer.anchorPoint());
    let (cx, cy) = ((0.5 - anchor.x) * size.width, (0.5 - anchor.y) * size.height);
    let mut steps: Vec<Retained<AnyObject>> = all
        .map(|o| {
            let (s, c) = (o.turn * down).sin_cos();
            let (a, b) = (c * o.size, s * o.size);
            // Turned and sized about its middle, then moved.
            let m = CATransform3D {
                m11: a,
                m12: b,
                m21: -b,
                m22: a,
                m33: 1.0,
                m44: 1.0,
                m41: cx - (a * cx - b * cy) + o.x,
                m42: cy - (b * cx + a * cy) + o.y * down,
                m13: 0.0,
                m14: 0.0,
                m23: 0.0,
                m24: 0.0,
                m31: 0.0,
                m32: 0.0,
                m34: 0.0,
                m43: 0.0,
            };
            unsafe { NSValue::valueWithCATransform3D(m) }.into_super().into_super()
        })
        .collect();
    // It waits where it comes from. (What isn't on the screen yet can't be told when to begin.)
    if let Some(first) = steps.first().cloned() {
        steps.splice(0..0, std::iter::repeat(first).take((wait * 60.0).round() as usize));
    }
    let a = CAKeyframeAnimation::animationWithKeyPath(Some(&ns("transform")));
    unsafe { a.setValues(Some(&NSArray::from_retained_slice(&steps))) };
    a.setDuration((steps.len().max(2) - 1) as f64 / 60.0);
    if stays {
        a.setRemovedOnCompletion(false);
        a.setFillMode(unsafe { objc2_quartz_core::kCAFillModeForwards });
    }
    layer.addAnimation_forKey(&a, Some(&ns("volant.move")));
}

/// `v` was that far to the right and down of where it is now: it moves here.
pub fn glide(v: &NSView, x: f64, y: f64) {
    if x.abs() + y.abs() > 0.5 {
        flow(v, OPEN, 0.0, |k| Off { x: x * (1.0 - k), y: y * (1.0 - k), ..RIGHT_THERE });
    }
}

/// `v` came up: it fades in, from a little above.
pub fn arrive(v: &NSView, from: f64) {
    fade(v, 0.0, 0.14);
    flow(v, OPEN, 0.0, |k| Off { y: -from * (1.0 - k), size: 1.0 - 0.03 * (1.0 - k), ..RIGHT_THERE });
}

/// `v` is one of a few that come up after each other, the `i`th: from that far to the right and down.
pub fn rise(v: &NSView, i: usize, x: f64, y: f64) {
    let Some(layer) = v.layer().filter(|_| on()) else { return };
    let wait = 0.03 + 0.018 * i.min(11) as f64;
    flow(v, OPEN, wait, |k| Off { x: x * (1.0 - k), y: y * (1.0 - k), ..RIGHT_THERE });
    // Not there at all till then, and quickly there.
    let a = CAKeyframeAnimation::animationWithKeyPath(Some(&ns("opacity")));
    let (secs, n) = (wait + 0.16, |x: f64| NSNumber::new_f64(x));
    let seen = [0.0, 0.0, 0.75, 1.0].map(|x| n(x).into_super().into_super().into_super());
    unsafe { a.setValues(Some(&NSArray::from_retained_slice(&seen))) };
    a.setKeyTimes(Some(&NSArray::from_retained_slice(&[0.0, wait / secs, (wait + 0.07) / secs, 1.0].map(n))));
    a.setDuration(secs);
    layer.addAnimation_forKey(&a, Some(&ns("volant.fade")));
}

/// `v` goes that far, and can't be seen any more. (What it's in goes soon after, or it comes back.)
pub fn leave(v: &NSView, x: f64) {
    play(v, 0.2, |t| Off { x: x * smooth(t), ..RIGHT_THERE });
    fade(v, 1.0, 0.13);
}

/// Goes from `from` clear to as clear as it is.
pub fn fade(v: &NSView, from: f64, secs: f64) {
    let Some(layer) = v.layer().filter(|_| on()) else { return };
    let a = CABasicAnimation::animationWithKeyPath(Some(&ns("opacity")));
    unsafe { a.setFromValue(Some(&NSNumber::new_f64(from))) };
    ease(&a, secs);
    layer.addAnimation_forKey(&a, Some(&ns("volant.fade")));
}

fn ease(a: &CABasicAnimation, secs: f64) {
    a.setDuration(secs);
    let gentle: &NSString = unsafe { objc2_quartz_core::kCAMediaTimingFunctionEaseOut };
    a.setTimingFunction(Some(&CAMediaTimingFunction::functionWithName(gentle)));
}

/// Fades `v` out, and does `then` once it can't be seen, unless it `is_back` by then.
pub fn fade_out(v: &NSView, secs: f64, is_back: impl Fn(&Browser) -> bool + 'static, then: impl FnOnce(&NSView) + 'static) {
    if !on() {
        return then(v);
    }
    v.setAlphaValue(0.0);
    fade(v, 1.0, secs);
    let v = v.retain();
    after(secs, move || {
        super::with(move |b| {
            if !is_back(b) {
                then(&v);
            }
            v.setAlphaValue(1.0);
        })
    });
}

/// `v`'s fill was `from`.
pub fn refill(v: &NSView, from: &CGColor) {
    let Some(layer) = v.layer().filter(|_| on()) else { return };
    let a = CABasicAnimation::animationWithKeyPath(Some(&ns("backgroundColor")));
    unsafe { a.setFromValue(Some(from.as_ref())) };
    ease(&a, 0.13);
    layer.addAnimation_forKey(&a, Some(&ns("volant.fill")));
}

/// `v` is about to be another width: it grows there from its left edge, from as wide as it looks now.
pub fn widen(v: &NSView, to: NSRect) {
    let from = v.layer().and_then(|l| unsafe { l.presentationLayer() }).map_or(0.0, |l| l.bounds().size.width);
    v.setFrame(to);
    let Some(layer) = v.layer().filter(|_| on() && from < to.size.width) else { return };
    let a = CABasicAnimation::animationWithKeyPath(Some(&ns("bounds.size.width")));
    unsafe { a.setFromValue(Some(&NSNumber::new_f64(from))) };
    ease(&a, 0.25);
    layer.addAnimation_forKey(&a, Some(&ns("volant.wide")));
}

/// How far down `root` the top of `v` looks to be this moment, on the way or there (for the smoke test).
pub fn seen_at(v: &NSView, root: &NSView) -> f64 {
    seen_from(v, root).1
}

/// How far to the right and down.
pub fn seen_from(v: &NSView, root: &NSView) -> (f64, f64) {
    let (Some(l), Some(r)) = (v.layer(), root.layer()) else { return (-1.0, -1.0) };
    let (Some(l), Some(r)) = (unsafe { l.presentationLayer() }, unsafe { r.presentationLayer() }) else { return (-1.0, -1.0) };
    let at = r.convertPoint_fromLayer(l.bounds().origin, Some(&l));
    (at.x, if root.isFlipped() && !r.isGeometryFlipped() && !r.contentsAreFlipped() { r.bounds().size.height - at.y } else { at.y })
}

/// What a pressed button's picture does.
#[derive(Clone, Copy, PartialEq)]
pub enum Press {
    Left,
    Right,
    /// Once round.
    Round,
    /// A quarter round.
    Quarter,
    Dip,
    /// Something wide: it hardly does.
    Give,
}

pub fn press(v: &NSView, how: Press) {
    match how {
        Press::Left | Press::Right => {
            let way = if how == Press::Left { -5.0 } else { 5.0 };
            flow(v, BACK, 0.0, |k| Off { x: way * (1.0 - k), ..RIGHT_THERE });
        }
        Press::Round => play(v, 0.5, |t| Off { turn: std::f64::consts::TAU * smooth(t), ..RIGHT_THERE }),
        Press::Quarter => flow(v, OPEN, 0.0, |k| Off { turn: -std::f64::consts::FRAC_PI_2 * (1.0 - k), ..RIGHT_THERE }),
        Press::Dip => flow(v, BACK, 0.0, |k| Off { size: 0.78 + 0.22 * k, ..RIGHT_THERE }),
        Press::Give => flow(v, BACK, 0.0, |k| Off { size: 0.95 + 0.05 * k, ..RIGHT_THERE }),
    }
}
