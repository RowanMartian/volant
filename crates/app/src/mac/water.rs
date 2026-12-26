//! Water, put on the screen. How it moves is worked out in `volant_core::water`;
//! here each movement is handed to Core Animation whole, as an outline for every
//! frame of it, and the system plays it on its own: nothing of Volant's runs
//! while it does. When something else is asked for on the way, it's worked out
//! where the water had got to, and it goes on from there.

use super::theme::{self, Rgba};
use super::views::{Flipped, Hit};
use super::{anim, ns, rect};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{define_class, msg_send, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{NSEvent, NSView};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{CGMutablePath, CGPath};
use objc2_foundation::{NSArray, NSNumber, NSPoint, NSRect};
use objc2_quartz_core::{CACurrentMediaTime, CAKeyframeAnimation, CAMediaTiming, CAShapeLayer, CATransaction};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use volant_core::water::{next_glow, Drop as Water, Outline, Place, Pond};
pub use volant_core::water::BANK;

/// Outlines for each second. (Core Animation draws what's between them.)
const FRAMES: f64 = 60.0;

fn place(r: NSRect) -> Place {
    Place::new(r.origin.x, r.origin.y, r.size.width, r.size.height)
}

fn near(a: Place, b: Place) -> bool {
    [a.x - b.x, a.y - b.y, a.w - b.w, a.h - b.h].iter().all(|d| d.abs() < 0.01)
}

/// Does `f` with no movements of Core Animation's own.
pub fn at_once(f: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    f();
    CATransaction::commit();
}

/// A layer that's an outline, filled.
struct Shape {
    layer: Retained<CAShapeLayer>,
    host: Retained<NSView>,
}

impl Shape {
    fn new(host: &NSView) -> Self {
        let layer = CAShapeLayer::new();
        layer.setContentsScale(2.0);
        Self { layer, host: host.retain() }
    }

    fn path(&self, o: &Outline) -> CFRetained<CGMutablePath> {
        // Layers count from the bottom where views don't, unless AppKit has seen to it.
        let high = self.host.bounds().size.height;
        let turned = self.host.isFlipped() && self.host.convertPointToLayer(NSPoint::new(0.0, 0.0)).y > high / 2.0 && high > 0.0;
        let p = o.map(|[x, y]| [x, if turned { high - y } else { y }]);
        let path = CGMutablePath::new();
        let to = Some(&*path);
        // SAFETY: there's no transform.
        unsafe {
            CGMutablePath::move_to_point(to, std::ptr::null(), p[0][0], p[0][1]);
            for q in p[1..].chunks(3) {
                CGMutablePath::add_curve_to_point(to, std::ptr::null(), q[0][0], q[0][1], q[1][0], q[1][1], q[2][0], q[2][1]);
            }
        }
        CGMutablePath::close_subpath(to);
        path
    }

    /// It goes through these, and stays the last.
    fn play(&self, all: &[Outline], seen: Option<Vec<f64>>) {
        let Some(last) = all.last() else { return };
        at_once(|| {
            self.layer.setPath(Some(&self.path(last)));
            if let Some(s) = seen.as_ref().and_then(|s| s.last()) {
                self.layer.setOpacity(*s as f32);
            }
        });
        self.layer.removeAnimationForKey(&ns("volant.water"));
        self.layer.removeAnimationForKey(&ns("volant.seen"));
        if all.len() < 3 || !anim::on() {
            return;
        }
        let secs = (all.len() - 1) as f64 / FRAMES;
        let paths: Vec<CFRetained<CGMutablePath>> = all.iter().map(|o| self.path(o)).collect();
        let values: Vec<&AnyObject> = paths.iter().map(|p| -> &AnyObject { let p: &CGPath = p; p.as_ref() }).collect();
        let a = CAKeyframeAnimation::animationWithKeyPath(Some(&ns("path")));
        unsafe { a.setValues(Some(&NSArray::from_slice(&values))) };
        a.setDuration(secs);
        self.layer.addAnimation_forKey(&a, Some(&ns("volant.water")));
        if let Some(seen) = seen.filter(|s| s.iter().any(|x| (x - s[0]).abs() > 0.004)) {
            let values: Vec<Retained<AnyObject>> = seen.into_iter().map(|s| NSNumber::new_f64(s).into_super().into_super().into_super()).collect();
            let a = CAKeyframeAnimation::animationWithKeyPath(Some(&ns("opacity")));
            unsafe { a.setValues(Some(&NSArray::from_retained_slice(&values))) };
            a.setDuration(secs);
            self.layer.addAnimation_forKey(&a, Some(&ns("volant.seen")));
        }
    }
}

/// A drop of water behind the other things in a view, that flows from one to another.
pub struct Plate {
    shape: Shape,
    drop: Cell<Water>,
    /// When it was like that.
    since: Cell<f64>,
    round: f64,
}

impl Plate {
    pub fn new(host: &NSView, round: f64) -> Self {
        let shape = Shape::new(host);
        shape.layer.setZPosition(-1.0);
        shape.layer.setOpacity(0.0);
        if let Some(l) = host.layer() {
            l.insertSublayer_atIndex(&shape.layer, 0);
        }
        Self { shape, drop: Cell::default(), since: Cell::new(0.0), round }
    }

    pub fn paint(&self, c: Rgba) {
        let f = || self.shape.layer.setFillColor(Some(&theme::cg(c)));
        // (Another colour comes over it, where things move at all.)
        if anim::on() { f() } else { at_once(f) }
    }

    /// How it is this moment.
    fn now(&self) -> Water {
        let (mut d, mut left) = (self.drop.get(), CACurrentMediaTime() - self.since.get());
        while left > 0.0 && d.step(left.min(1.0 / FRAMES)) {
            left -= 1.0 / FRAMES;
        }
        d
    }

    fn change(&self, f: impl FnOnce(&mut Water)) {
        let mut d = self.now();
        f(&mut d);
        if !anim::on() {
            d.settle();
        }
        self.drop.set(d);
        self.since.set(CACurrentMediaTime());
        let (lines, seen) = d.frames(self.round, FRAMES).into_iter().unzip::<_, _, Vec<Outline>, Vec<f64>>();
        self.shape.play(&lines, Some(seen));
    }

    pub fn flow(&self, to: NSRect) {
        let (to, d) = (place(to), self.drop.get());
        if d.is_dry() || !near(d.to(), to) {
            self.change(|d| d.flow(to));
        }
    }

    /// It's there, at once.
    pub fn put(&self, to: NSRect) {
        self.change(|d| d.put(place(to)));
    }

    pub fn dry(&self) {
        if !self.drop.get().is_dry() {
            self.change(|d| d.dry());
        }
    }

    fn make_way(&self) {
        if self.now().seen() > 0.0 {
            self.change(|d| d.make_way());
        }
    }

    /// Whether that's where it is, or is going (for the smoke test).
    pub fn is_for(&self, r: NSRect) -> bool {
        let d = self.drop.get();
        !d.is_dry() && near(d.to(), place(r))
    }

    /// What's on the screen of it this moment: from where to where, down, and how much of it (for the smoke test).
    fn on_screen(&self) -> [f64; 3] {
        let l = &self.shape.layer;
        // SAFETY: what's given is a copy, and it's a shape as this one is.
        let l = unsafe { l.presentationLayer() }.and_then(|p| p.downcast::<CAShapeLayer>().ok()).unwrap_or_else(|| l.clone());
        let r = CGPath::path_bounding_box(l.path().as_deref());
        [r.origin.y, r.origin.y + r.size.height, l.opacity() as f64]
    }

    /// How far it's drawn out this moment (for the smoke test).
    pub fn stretch(&self) -> f64 {
        self.now().stretch()
    }
}

/// The plate behind the one that's chosen, and what's under the pointer lit a
/// little: beside a plate that stays where it is, and else it goes along (`Glow`
/// in `volant_core::water` has the reason; here each drop has a layer).
pub struct Pool {
    host: Retained<NSView>,
    pub plate: Plate,
    over: [Plate; 4],
    lit: Cell<usize>,
    /// What the pointer's over, and what's chosen, by where they are in memory.
    near: Cell<usize>,
    chosen: Cell<usize>,
}

fn who(v: &NSView) -> usize {
    v as *const NSView as usize
}

impl Pool {
    pub fn new(host: &NSView, round: f64) -> Rc<Self> {
        Rc::new(Self { host: host.retain(), over: [0; 4].map(|_| Plate::new(host, round)), lit: Cell::new(0), plate: Plate::new(host, round), near: Cell::new(0), chosen: Cell::new(0) })
    }

    /// A pool for these, which tell it when they're pointed at.
    pub fn with(host: &NSView, round: f64, all: &[&Hit]) -> Rc<Self> {
        let p = Self::new(host, round);
        for h in all {
            h.wet(&p);
        }
        p
    }

    pub fn paint(&self, plate: Rgba, over: Rgba) {
        self.plate.paint(plate);
        self.over.iter().for_each(|p| p.paint(over));
    }

    fn place_of(&self, v: &NSView) -> NSRect {
        self.host.convertRect_fromView(v.bounds(), Some(v))
    }

    /// The plate goes behind `v`, or away.
    pub fn choose(&self, v: Option<&NSView>) {
        self.chosen.set(v.map_or(0, who));
        match v {
            Some(v) => self.plate.flow(self.place_of(v)),
            None => self.plate.dry(),
        }
        if self.near.get() == self.chosen.get() {
            self.make_way();
        }
    }

    /// The plate comes up behind `v`, which slides in from that far to the right: what was there before has gone.
    pub fn come(&self, v: &NSView, from: f64) {
        self.chosen.set(who(v));
        let to = place(self.place_of(v));
        self.plate.change(|d| d.come(to, from));
        self.make_way();
    }

    /// The pointer came over `v`, or it's no longer there.
    pub fn point(&self, v: &NSView, on: bool) {
        let me = who(v);
        if on {
            let before = self.near.replace(me);
            if self.chosen.get() == me {
                return self.make_way();
            }
            let to = self.place_of(v);
            let lit = &self.over[self.lit.get()];
            if self.chosen.get() != 0 && (before != me || lit.drop.get().is_dry()) {
                lit.dry();
                let (next, there) = next_glow(&self.over.each_ref().map(|p| p.now()), place(to));
                self.lit.set(next);
                if !there {
                    return self.over[next].change(|d| d.come(place(to), 0.0));
                }
            }
            self.over[self.lit.get()].flow(to);
        } else if self.near.get() == me {
            self.leave();
        }
    }

    pub fn leave(&self) {
        self.near.set(0);
        self.over.iter().for_each(|p| p.dry());
    }

    fn make_way(&self) {
        self.over.iter().for_each(|p| p.make_way());
    }

    /// Where the plate and what's lit are on the screen this moment (for the smoke test).
    pub fn on_screen(&self) -> ([f64; 3], Vec<[f64; 3]>) {
        (self.plate.on_screen(), self.over.iter().map(|p| p.on_screen()).filter(|p| p[2] > 0.01).collect())
    }

    /// How many are lit this moment, and whether each is right behind one of these (for the smoke test).
    pub fn lit(&self, all: &[&NSView]) -> (usize, bool) {
        let on: Vec<Water> = self.over.iter().map(|p| p.now()).filter(|d| d.seen() > 0.01).collect();
        (on.len(), on.iter().all(|d| all.iter().any(|v| near(d.at(), place(self.place_of(v))))))
    }
}

/// The part of a [`Paper`] that can be pressed.
#[derive(Default)]
pub struct Room(Cell<Option<NSRect>>);

define_class!(
    /// A paper's view: only what's on the paper is there.
    // SAFETY: NSView has no subclassing requirements; Leaf does not implement Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Room]
    pub struct Leaf;

    impl Leaf {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn can_move_window(&self) -> bool {
            false
        }

        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, p: NSPoint) -> Option<Retained<NSView>> {
            let at = self.convertPoint_fromView(p, unsafe { self.superview() }.as_deref());
            let on = self.ivars().0.get().is_some_and(|r| at.x >= r.origin.x && at.y >= r.origin.y && at.x < r.origin.x + r.size.width && at.y < r.origin.y + r.size.height);
            let v: Option<Retained<NSView>> = if on { unsafe { msg_send![super(self), hitTest: p] } } else { None };
            // What isn't for pressing lets it through to the paper, which does nothing.
            v.map(|v| if v.isKindOfClass(Hit::class()) || super::views::is_editable_field(&v) { v } else { self.retain().into_super() })
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _e: &NSEvent) {}

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, _e: &NSEvent) {}
    }
);

/// Something that's poured out over the window: a menu, the command bar, the
/// find bar. When there's more or less on it, it flows to that size.
pub struct Paper {
    pub view: Retained<Leaf>,
    /// What's on it. Its corner is the paper's.
    pub body: Retained<Flipped>,
    shape: Shape,
    pond: Cell<Pond>,
    since: Cell<f64>,
    round: f64,
}

impl Paper {
    pub fn new(round: f64, mtm: MainThreadMarker) -> Self {
        let view = Leaf::alloc(mtm).set_ivars(Room::default());
        let view: Retained<Leaf> = unsafe { msg_send![super(view), initWithFrame: rect(0.0, 0.0, 1.0, 1.0)] };
        view.setWantsLayer(true);
        let body = Flipped::new(rect(BANK, BANK, 1.0, 1.0), mtm);
        view.addSubview(&body);
        let shape = Shape::new(&view);
        if let Some(l) = view.layer() {
            // SAFETY: it's nobody else's layer.
            unsafe { l.setMask(Some(&shape.layer)) };
        }
        Self { view, body, shape, pond: Cell::default(), since: Cell::new(0.0), round }
    }

    pub fn paint(&self, c: Rgba) {
        super::views::fill(&self.view, c);
    }

    /// Where it is in the view it's in, at its biggest. (There's room round it, for how far it goes over.)
    pub fn set_frame(&self, r: NSRect) {
        self.view.setFrame(rect(r.origin.x - BANK, r.origin.y - BANK, r.size.width + BANK * 2.0, r.size.height + BANK * 2.0));
        self.body.setFrame(rect(BANK, BANK, r.size.width, r.size.height));
    }

    fn change(&self, to: NSRect, f: impl FnOnce(&mut Pond)) {
        let (mut p, mut left) = (self.pond.get(), CACurrentMediaTime() - self.since.get());
        while left > 0.0 && p.step(left.min(1.0 / FRAMES)) {
            left -= 1.0 / FRAMES;
        }
        f(&mut p);
        let to = rect(to.origin.x + BANK, to.origin.y + BANK, to.size.width, to.size.height);
        self.view.ivars().0.set(Some(to));
        p.flow(place(to));
        if !anim::on() {
            p.settle();
        }
        self.pond.set(p);
        self.since.set(CACurrentMediaTime());
        self.shape.play(&p.frames(self.round, FRAMES), None);
    }

    /// It pours out of `from`, to be as big as `to`: both as its body has it.
    pub fn pour(&self, from: NSRect, to: NSRect) {
        self.change(to, |p| p.put(place(rect(from.origin.x + BANK, from.origin.y + BANK, from.size.width, from.size.height))));
    }

    /// It flows to that size.
    pub fn flow(&self, to: NSRect) {
        self.change(to, |_| {});
    }

    /// It's that size, at once.
    pub fn put(&self, to: NSRect) {
        self.pour(to, to);
    }

    /// How much of the paper there is this moment: how wide and how high (for the smoke test).
    pub fn seen(&self) -> (f64, f64) {
        let (mut p, mut left) = (self.pond.get(), CACurrentMediaTime() - self.since.get());
        while left > 0.0 && p.step(left.min(1.0 / FRAMES)) {
            left -= 1.0 / FRAMES;
        }
        (p.at().w, p.at().h)
    }
}

/// On or off: a track, and a knob that's drawn over to the other side.
pub struct Switch {
    pub track: Retained<Flipped>,
    knob: Plate,
    on: Cell<bool>,
    off: RefCell<Rgba>,
}

pub const SWITCH: (f64, f64) = (36.0, 21.0);

impl Switch {
    pub fn new(on: bool, off: Rgba, mtm: MainThreadMarker) -> Self {
        let track = super::views::plate(rect(0.0, 0.0, SWITCH.0, SWITCH.1), SWITCH.1 / 2.0, mtm);
        let knob = Plate::new(&track, (SWITCH.1 - 4.0) / 2.0);
        knob.paint(Rgba(1.0, 1.0, 1.0, 1.0));
        let s = Self { track, knob, on: Cell::new(on), off: RefCell::new(off) };
        s.knob.put(s.side(on));
        super::views::fill(&s.track, s.color(on));
        s
    }

    fn side(&self, on: bool) -> NSRect {
        let d = SWITCH.1 - 4.0;
        rect(if on { SWITCH.0 - 2.0 - d } else { 2.0 }, 2.0, d, d)
    }

    fn color(&self, on: bool) -> Rgba {
        if on { theme::current().accent } else { *self.off.borrow() }
    }

    pub fn is_on(&self) -> bool {
        self.on.get()
    }

    pub fn turn(&self, on: bool) {
        let was = self.on.replace(on);
        self.knob.flow(self.side(on));
        super::views::fill(&self.track, self.color(on));
        if was != on {
            anim::refill(&self.track, &theme::cg(self.color(was)));
        }
    }
}
