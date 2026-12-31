//! Water, put on the screen. How it moves is worked out in `volant_core::water`;
//! here each movement is handed to Core Animation whole, as an outline for every
//! frame of it, and the system plays it on its own: nothing of Volant's runs
//! while it does. When something else is asked for on the way, it's worked out
//! where the water had got to, and it goes on from there.

use super::theme::{self, Rgba};
use super::views::{Flipped, Hit};
use super::{anim, glass, ns, rect};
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
use volant_core::water::{pour, Drop as Water, Outline, Place, Pond, Pull};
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
    /// It goes along with what it's behind: where that is at each frame.
    ride: RefCell<Vec<Place>>,
    round: f64,
    /// It was last drawn that round.
    drawn: Cell<f64>,
}

impl Plate {
    pub fn new(host: &NSView, round: f64) -> Self {
        let shape = Shape::new(host);
        shape.layer.setZPosition(-1.0);
        shape.layer.setOpacity(0.0);
        if let Some(l) = host.layer() {
            l.insertSublayer_atIndex(&shape.layer, 0);
        }
        Self { shape, drop: Cell::default(), since: Cell::new(0.0), ride: RefCell::default(), round, drawn: Cell::new(round) }
    }

    /// One that goes along with the pointer, under any other there.
    fn light(host: &NSView, round: f64) -> Self {
        let p = Self::new(host, round);
        p.shape.layer.setZPosition(-2.0);
        p.drop.set(Water::light());
        p
    }

    pub fn paint(&self, c: Rgba) {
        let f = || self.shape.layer.setFillColor(Some(&theme::cg(c)));
        // (Another colour comes over it, where things move at all.)
        if anim::on() { f() } else { at_once(f) }
        // (Another look has other corners.)
        if self.drawn.get() != glass::round(self.round) {
            self.change(|_| {});
        }
    }

    /// How it is this moment.
    fn now(&self) -> Water {
        let (mut d, mut left) = (self.drop.get(), CACurrentMediaTime() - self.since.get());
        if let Some(at) = self.ride.borrow().get((left.max(0.0) * FRAMES) as usize) {
            d.put(*at);
            return d;
        }
        while left > 0.0 && d.step(left.min(1.0 / FRAMES)) {
            left -= 1.0 / FRAMES;
        }
        d
    }

    fn change(&self, f: impl FnOnce(&mut Water)) {
        let mut d = self.now();
        self.ride.borrow_mut().clear();
        f(&mut d);
        if !anim::on() {
            d.settle();
        }
        self.drop.set(d);
        self.drawn.set(glass::round(self.round));
        self.since.set(CACurrentMediaTime());
        let (lines, seen) = d.frames(glass::round(self.round), FRAMES).into_iter().unzip::<_, _, Vec<Outline>, Vec<f64>>();
        self.shape.play(&lines, Some(seen));
    }

    pub fn flow(&self, to: NSRect) {
        let (to, d) = (place(to), self.drop.get());
        if d.is_dry() || !near(d.to(), to) {
            self.change(|d| d.flow(to));
        }
    }

    /// What it's behind goes from there to there after a wait, and it with that.
    pub fn ride(&self, from: NSRect, to: NSRect, pull: Pull, wait: f64) {
        let (a, b) = (place(from), place(to));
        self.put(to);
        if !anim::on() || near(a, b) {
            return;
        }
        let go = |k: f64| Place::new(a.x + (b.x - a.x) * k, a.y + (b.y - a.y) * k, a.w + (b.w - a.w) * k, a.h + (b.h - a.h) * k);
        let all: Vec<Place> = std::iter::repeat(0.0).take((wait * FRAMES).round() as usize).chain(pour(pull, FRAMES)).map(go).collect();
        let lines: Vec<Outline> = all
            .iter()
            .map(|p| {
                let mut d = Water::default();
                d.put(*p);
                d.outline(glass::round(self.round))
            })
            .collect();
        self.shape.play(&lines, Some(vec![1.0; lines.len()]));
        self.ride.replace(all);
    }

    /// What it's behind went somewhere else, and it goes along with that.
    pub fn follow(&self, to: NSRect, pull: Pull) {
        if !near(self.drop.get().to(), place(to)) {
            let p = self.now().at();
            self.ride(super::rect(p.x, p.y, p.w, p.h), to, pull, 0.0);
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

    /// Whether that's where it is, or is going (for the smoke test).
    pub fn is_for(&self, r: NSRect) -> bool {
        let d = self.drop.get();
        !d.is_dry() && near(d.to(), place(r))
    }

    /// What's on the screen of it this moment: from where to where, down, and how much of it (for the smoke test).
    fn on_screen(&self) -> [f64; 3] {
        let r = self.box_on_screen();
        let l = &self.shape.layer;
        // SAFETY: what's given is a copy.
        let seen = unsafe { l.presentationLayer() }.map_or(l.opacity(), |p| p.opacity());
        [r.origin.y, r.origin.y + r.size.height, seen as f64]
    }

    fn box_on_screen(&self) -> NSRect {
        let l = &self.shape.layer;
        // SAFETY: what's given is a copy, and it's a shape as this one is.
        let l = unsafe { l.presentationLayer() }.and_then(|p| p.downcast::<CAShapeLayer>().ok()).unwrap_or_else(|| l.clone());
        CGPath::path_bounding_box(l.path().as_deref())
    }

    /// How far it's drawn out this moment (for the smoke test).
    pub fn stretch(&self) -> f64 {
        self.now().stretch()
    }
}

/// The plate behind the one that's chosen, and a light that goes along with the
/// pointer, under the plate where they meet. (So what a plate's painted with here
/// should let nothing through.)
pub struct Pool {
    host: Retained<NSView>,
    pub plate: Plate,
    over: Plate,
    /// What the pointer's over, and what's chosen, by where they are in memory.
    near: Cell<usize>,
    chosen: Cell<usize>,
}

fn who(v: &NSView) -> usize {
    v as *const NSView as usize
}

impl Pool {
    pub fn new(host: &NSView, round: f64) -> Rc<Self> {
        Rc::new(Self { host: host.retain(), over: Plate::light(host, round), plate: Plate::new(host, round), near: Cell::new(0), chosen: Cell::new(0) })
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
        self.over.paint(over);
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
    }

    /// The plate comes up behind `v`, which slides in from that far to the right: what was there before has gone.
    pub fn come(&self, v: &NSView, from: f64) {
        self.chosen.set(who(v));
        let to = place(self.place_of(v));
        self.plate.change(|d| d.come(to, from));
        self.over.dry();
    }

    /// The pointer came over `v`, or it's no longer there.
    pub fn point(&self, v: &NSView, on: bool) {
        let me = who(v);
        if on {
            self.near.set(me);
            self.over.flow(self.place_of(v));
        } else if self.near.get() == me {
            self.leave();
        }
    }

    /// `v` has another place, or size: if it's under the pointer, the light goes along.
    pub fn moved(&self, v: &NSView) {
        if self.near.get() == who(v) {
            self.over.flow(self.place_of(v));
        }
    }

    pub fn leave(&self) {
        self.near.set(0);
        self.over.dry();
    }

    /// Where the plate and the light are on the screen this moment (for the smoke test).
    pub fn on_screen(&self) -> [[f64; 3]; 2] {
        [self.plate.on_screen(), self.over.on_screen()]
    }

    /// Whether the light's behind `v`, or on its way, and all there is of it (for the smoke test).
    pub fn is_lit(&self, v: &NSView) -> bool {
        self.over.is_for(self.place_of(v)) && self.over.now().seen() > 0.99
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
    /// It's of glass, and its body is on that.
    glass: RefCell<Option<glass::Sheet>>,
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
        Self { view, body, shape, pond: Cell::default(), since: Cell::new(0.0), round, glass: RefCell::default() }
    }

    pub fn paint(&self, c: Rgba) {
        super::views::fill(&self.view, c);
        if self.glass.borrow().is_some() != glass::on() {
            self.remake();
        }
        if let Some(g) = &*self.glass.borrow() {
            g.paint();
        }
    }

    /// It's of glass from now on, or no longer.
    fn remake(&self) {
        let new = glass::on().then(|| glass::Sheet::new(self.view.mtm()));
        match &new {
            Some(g) => {
                self.view.addSubview(&g.view);
                g.inner.addSubview(&self.body);
            }
            None => self.view.addSubview(&self.body),
        }
        if let Some(l) = self.view.layer() {
            // SAFETY: it's nobody else's layer.
            unsafe { l.setMask(if new.is_some() { None } else { Some(&self.shape.layer) }) };
        }
        if let Some(g) = self.glass.replace(new) {
            g.view.removeFromSuperview();
        }
        self.pond.set(self.now());
        self.since.set(CACurrentMediaTime());
        self.show();
    }

    /// What's on it is where it stays. (Glass takes in what's on it only as it's laid out, and what's typed in would lose the keys to that.)
    pub fn settle(&self) {
        self.view.layoutSubtreeIfNeeded();
    }

    /// Where it is in the view it's in, at its biggest. (There's room round it, for how far it goes over.)
    pub fn set_frame(&self, r: NSRect) {
        self.view.setFrame(rect(r.origin.x - BANK, r.origin.y - BANK, r.size.width + BANK * 2.0, r.size.height + BANK * 2.0));
        self.body.setFrame(rect(BANK, BANK, r.size.width, r.size.height));
    }

    /// How it is this moment.
    fn now(&self) -> Pond {
        let (mut p, mut left) = (self.pond.get(), CACurrentMediaTime() - self.since.get());
        while left > 0.0 && p.step(left.min(1.0 / FRAMES)) {
            left -= 1.0 / FRAMES;
        }
        p
    }

    fn change(&self, to: NSRect, f: impl FnOnce(&mut Pond)) {
        let mut p = self.now();
        f(&mut p);
        let to = rect(to.origin.x + BANK, to.origin.y + BANK, to.size.width, to.size.height);
        self.view.ivars().0.set(Some(to));
        p.flow(place(to));
        if !anim::on() {
            p.settle();
        }
        self.pond.set(p);
        self.since.set(CACurrentMediaTime());
        self.show();
    }

    /// It goes on from how it is.
    fn show(&self) {
        let (round, p) = (glass::round(self.round), self.pond.get());
        let all = p.frames(round, FRAMES);
        match &*self.glass.borrow() {
            Some(g) => glass::slide(&g.view, Some(&g.inner), all.iter().map(|o| rect(o[18][0], o[0][1], o[6][0] - o[18][0], o[12][1] - o[0][1])).collect(), round),
            None => self.shape.play(&all, None),
        }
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
