//! Small movements of the window's own parts. Volant puts a thing where it
//! belongs at once, and has Core Animation show it getting there: nothing waits
//! for a movement, and nothing runs once it's over. With them turned off, here
//! or in the system's settings, everything is just where it belongs.

use super::{after, ns, Browser};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObjectProtocol};
use objc2::{msg_send, sel, Message};
use objc2_app_kit::{NSImage, NSImageView, NSView, NSWorkspace};
use objc2_core_graphics::CGColor;
use objc2_foundation::{NSArray, NSNumber, NSRect, NSString, NSValue};
use objc2_quartz_core::{CABasicAnimation, CAKeyframeAnimation, CAMediaTiming, CAMediaTimingFunction, CATransform3D, NSValueCATransform3DAdditions};
use std::cell::Cell;
use volant_core::jet::smooth;
use volant_core::water::{self, Pull, BACK, OPEN, PANEL};

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    /// The smoke test wants to see things move, on machines that are set not to.
    static INSISTED: Cell<bool> = const { Cell::new(false) };
    /// What Volant's own setting says.
    static WANTED: Cell<bool> = const { Cell::new(true) };
    static CALM: Cell<bool> = const { Cell::new(false) };
}

/// Reads the settings, Volant's and the system's.
pub fn refresh(b: &Browser) {
    let calm = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() && !INSISTED.with(|i| i.get());
    CALM.with(|c| c.set(calm));
    WANTED.with(|w| w.set(b.settings.motion));
    ON.with(|o| o.set(b.settings.motion && !calm));
}

/// Moves things whatever the system asks (for the smoke test).
pub fn insist(b: &Browser) {
    INSISTED.with(|i| i.set(true));
    refresh(b);
}

/// Whether the person wants things to move, whatever the system asks. (Pages hear that from it themselves.)
pub fn wanted() -> bool {
    WANTED.with(|w| w.get())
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

/// How much of `v` shows this moment.
pub fn shown(v: &NSView) -> f64 {
    v.layer().and_then(|l| unsafe { l.presentationLayer() }).map_or(1.0, |l| l.opacity() as f64)
}

/// `v` is where it is again, and all there.
pub fn release(v: &NSView) {
    if let Some(l) = v.layer() {
        l.removeAnimationForKey(&ns("volant.veil"));
        l.removeAnimationForKey(&ns("volant.move"));
        l.removeAnimationForKey(&ns("volant.wide"));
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

/// The same after a wait, going there as the page beside it does.
pub fn travel(v: &NSView, x: f64, y: f64, wait: f64) {
    if x.abs() + y.abs() > 0.5 {
        flow(v, PANEL, wait, |k| Off { x: x * (1.0 - k), y: y * (1.0 - k), ..RIGHT_THERE });
    }
}

/// `v` was `from` wide: it's drawn out, or in, to how wide it is, from its left edge.
pub fn stretch(v: &NSView, from: f64, pull: Pull, wait: f64) {
    let to = v.bounds().size.width;
    let Some(layer) = v.layer().filter(|_| on() && (from - to).abs() > 0.5) else { return };
    let wide = std::iter::repeat(0.0).take((wait * 60.0).round() as usize).chain(water::pour(pull, 60.0)).map(|k| (from + (to - from) * k).max(0.0));
    super::glass::stretch(v, wide.clone());
    let steps: Vec<Retained<AnyObject>> = wide.map(|w| NSNumber::new_f64(w).into_super().into_super().into_super()).collect();
    let a = CAKeyframeAnimation::animationWithKeyPath(Some(&ns("bounds.size.width")));
    unsafe { a.setValues(Some(&NSArray::from_retained_slice(&steps))) };
    a.setDuration((steps.len().max(2) - 1) as f64 / 60.0);
    layer.addAnimation_forKey(&a, Some(&ns("volant.wide")));
}

/// How far `v` is moved this moment from where it belongs, to the right and down.
pub fn off(v: &NSView) -> (f64, f64) {
    let Some(l) = v.layer().and_then(|l| unsafe { l.presentationLayer() }) else { return (0.0, 0.0) };
    let (m, down) = (l.transform(), if unsafe { v.superview() }.is_some_and(|s| s.isFlipped()) { 1.0 } else { -1.0 });
    (m.m41, m.m42 * down)
}

/// Where in `root` `v` looks to be this moment, and how wide.
pub fn seen(v: &NSView, root: &NSView) -> NSRect {
    let mut r = v.convertRect_toView(v.bounds(), Some(root));
    if !on() {
        return r;
    }
    // SAFETY: the animation's only looked for, and what's given of the layer is a copy.
    if let Some(l) = v.layer().filter(|l| unsafe { l.animationForKey(&ns("volant.wide")) }.is_some()).and_then(|l| unsafe { l.presentationLayer() }) {
        r.size.width = l.bounds().size.width;
    }
    let mut at = Some(v.retain());
    while let Some(v) = at.filter(|v| !std::ptr::eq(&**v, root)) {
        let (x, y) = off(&v);
        r.origin.x += x;
        r.origin.y += y;
        at = unsafe { v.superview() };
    }
    r
}

/// `v` was that far to the right and down of where it is: it goes there, and comes up here.
pub fn hop(v: &NSView, x: f64, y: f64) {
    const GOES: usize = 7;
    const COMES: usize = 12;
    if x.abs() + y.abs() < 0.5 {
        return;
    }
    let rise = water::pour(OPEN, 60.0);
    let there = std::iter::repeat(Off { x, y, ..RIGHT_THERE }).take(GOES + 1);
    let gone = std::iter::repeat(Off { y: 10.0, ..RIGHT_THERE }).take(COMES - GOES - 1);
    let n = COMES + rise.len();
    put(v, 0.0, there.chain(gone).chain(rise.into_iter().map(|k| Off { y: 10.0 * (1.0 - k), ..RIGHT_THERE })), false);
    veil(v, (0..n).map(|i| if i <= GOES { 1.0 - smooth(i as f64 / GOES as f64) } else { ((i as f64 - COMES as f64) / 10.0).clamp(0.0, 1.0) }));
}

/// How long [`travel`] takes.
pub fn travels() -> f64 {
    water::pour(PANEL, 60.0).len() as f64 / 60.0
}

/// `v` came up: it fades in, from a little above.
pub fn arrive(v: &NSView, from: f64) {
    fade(v, 0.0, 0.14);
    flow(v, OPEN, 0.0, |k| Off { y: -from * (1.0 - k), size: 1.0 - 0.03 * (1.0 - k), ..RIGHT_THERE });
}

/// `v` is one of a few that come up after each other, the `i`th: from that far to the right and down.
pub fn rise(v: &NSView, i: usize, x: f64, y: f64) {
    let Some(layer) = v.layer().filter(|_| on()) else { return };
    // (Apple's come up together.)
    let wait = if super::glass::on() { 0.0 } else { 0.03 + 0.018 * i.min(11) as f64 };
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
    if symbol_effect(v, how) {
        return;
    }
    match how {
        Press::Left | Press::Right => {
            let way = if how == Press::Left { -5.0 } else { 5.0 };
            flow(v, BACK, 0.0, |k| Off { x: way * (1.0 - k), ..RIGHT_THERE });
        }
        Press::Round => play(v, 0.5, |t| Off { turn: std::f64::consts::TAU * smooth(t), ..RIGHT_THERE }),
        Press::Quarter => flow(v, OPEN, 0.0, |k| Off { turn: -std::f64::consts::FRAC_PI_2 * (1.0 - k), ..RIGHT_THERE }),
        Press::Dip => flow(v, BACK, 0.0, |k| Off { size: 0.78 + 0.22 * k, ..RIGHT_THERE }),
        // (Glass swells where it's pressed, and gives back.)
        Press::Give if super::glass::on() => flow(v, BACK, 0.0, |k| Off { size: 1.05 - 0.05 * k, ..RIGHT_THERE }),
        Press::Give => flow(v, BACK, 0.0, |k| Off { size: 0.95 + 0.05 * k, ..RIGHT_THERE }),
    }
}

/// In the Mac's own look a symbol moves as Apple has its symbols move ("SF Symbols" in the
/// Human Interface Guidelines): they bounce, turn or lean by their own parts, drawn by the
/// system. False where that isn't so: it's another look, no symbol, or a Mac that can't yet.
fn symbol_effect(v: &NSView, how: Press) -> bool {
    let Some(v) = v.downcast_ref::<NSImageView>().filter(|_| super::glass::on() && on()) else { return false };
    if !v.respondsToSelector(sel!(addSymbolEffect:options:)) {
        return false;
    }
    let bounce = (c"NSSymbolBounceEffect", sel!(bounceUpEffect));
    // (What leans and turns came a year after what bounces.)
    let all = match how {
        Press::Left => [(c"NSSymbolWiggleEffect", sel!(wiggleLeftEffect)), bounce],
        Press::Right => [(c"NSSymbolWiggleEffect", sel!(wiggleRightEffect)), bounce],
        Press::Round | Press::Quarter => [(c"NSSymbolRotateEffect", sel!(rotateClockwiseEffect)), bounce],
        Press::Dip | Press::Give => [bounce, bounce],
    };
    let Some((effect, make)) = all.into_iter().find_map(|(name, make)| AnyClass::get(name).filter(|c| c.metaclass().responds_to(make)).map(|c| (c, make))) else { return false };
    let Some(options) = AnyClass::get(c"NSSymbolEffectOptions").filter(|c| c.metaclass().responds_to(sel!(optionsWithRepeatCount:))) else { return false };
    // SAFETY: both are made by what makes them, as Apple's documentation has it, and it was looked whether they're there.
    unsafe {
        let effect: Option<Retained<AnyObject>> = msg_send![effect, performSelector: make];
        let once: Retained<AnyObject> = msg_send![options, optionsWithRepeatCount: 1isize];
        let Some(effect) = effect else { return false };
        let _: () = msg_send![v, addSymbolEffect: &*effect, options: &*once];
    }
    true
}

/// Has a symbol turn into another, as Apple has them do it where that can be.
pub fn become_symbol(v: &NSImageView, to: &NSImage) {
    let can = super::glass::on() && on() && v.respondsToSelector(sel!(setSymbolImage:withContentTransition:));
    match AnyClass::get(c"NSSymbolReplaceContentTransition").filter(|c| can && c.metaclass().responds_to(sel!(replaceDownUpTransition))) {
        // SAFETY: as above.
        Some(c) => unsafe {
            let how: Retained<AnyObject> = msg_send![c, replaceDownUpTransition];
            let _: () = msg_send![v, setSymbolImage: to, withContentTransition: &*how];
        },
        None => {
            v.setImage(Some(to));
            press(v, Press::Quarter);
        }
    }
}
