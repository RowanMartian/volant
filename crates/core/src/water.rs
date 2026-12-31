//! How things flow in Volant's window. What's behind the thing in front (a tab,
//! a menu's line, a switch's knob) is a drop of water: sent somewhere else, all
//! of it goes there together, drawn out by a tail that comes after a little slower
//! and has caught up as it gets there. It gets there once: an edge that goes too far
//! and comes back does so by a pixel, which looks like a mistake. It's always one
//! thing with no waist: drawn out over both places it would look like two running
//! into each other. Sent elsewhere before it's there, it goes from where it is, as
//! fast as it was going.
//!
//! What's under the pointer is lit by another, quicker one, which goes along with
//! the pointer, under the first where they meet.
//!
//! A menu's sheet is a pond: it's poured out, and flows to the size of what's in it.
//!
//! The same on every system, which only has to fill the outline.

use std::cell::Cell;

/// Something on a spring: where it is, where it belongs and how fast it goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spring {
    pub at: f64,
    pub to: f64,
    pub speed: f64,
}

/// How hard a spring pulls (its turns a second, about), and how soon it's quiet:
/// under 1 it goes past where it belongs before it settles.
#[derive(Clone, Copy, Debug)]
pub struct Pull(pub f64, pub f64);

/// How a drop goes and its tail after it, and how a light does. (Never too far.)
const MOVE: [Pull; 2] = [Pull(30.0, 1.0), Pull(19.0, 1.0)];
const LIGHT: [Pull; 2] = [Pull(40.0, 1.0), Pull(26.0, 1.0)];
/// How it comes up and goes.
const SEEN: Pull = Pull(26.0, 1.0);
/// How long a light stays when the pointer's on nothing: there are gaps between the things in a list.
const STAYS: f64 = 0.09;
/// How a side panel comes and goes, and the page with it. (Never too far: there's nothing behind it.)
pub const PANEL: Pull = Pull(22.0, 1.0);

thread_local! {
    /// Things move as the Mac's own do, not as water: see [`Pull::now`].
    static AS_APPLE: Cell<bool> = const { Cell::new(false) };
}

pub fn as_apple(on: bool) {
    AS_APPLE.with(|a| a.set(on));
}

fn is_apple() -> bool {
    AS_APPLE.with(|a| a.get())
}

impl Pull {
    /// The same in Apple's words: how many seconds it takes, about, and how much it bounces.
    /// ("Animate with springs", WWDC23: the stiffness is (2π / seconds)² and the damping 4π (1 - bounce) / seconds.)
    pub const fn apple(secs: f64, bounce: f64) -> Self {
        Self(std::f64::consts::TAU / secs, 1.0 - bounce)
    }

    /// As it is in the look that's chosen. In Apple's it's one of the three springs Apple has:
    /// what never went too far is `smooth`, what opens is `snappy`, and what comes back from
    /// being pressed is `bouncy`. Each takes about as long as it did.
    pub fn now(self) -> Self {
        let Pull(w, z) = self;
        let secs = std::f64::consts::TAU / w;
        match z {
            _ if !is_apple() => self,
            z if z >= 1.0 => Self::apple(secs * 1.2, 0.0),
            z if z >= 0.6 => Self::apple(secs * 1.25, 0.15),
            _ => Self::apple(secs * 1.25, 0.3),
        }
    }
}

impl Spring {
    pub fn new(at: f64) -> Self {
        Self { at, to: at, speed: 0.0 }
    }

    pub fn put(&mut self, at: f64) {
        *self = Self::new(at);
    }

    /// Lets `dt` seconds go by. (Worked out, not added up: the same however often it's asked.)
    pub fn step(&mut self, dt: f64, Pull(w, z): Pull) {
        let off = self.at - self.to;
        let (at, speed) = if z >= 1.0 {
            let k = self.speed + w * off;
            let e = (-w * dt).exp();
            ((off + k * dt) * e, (k - w * (off + k * dt)) * e)
        } else {
            let wd = w * (1.0 - z * z).sqrt();
            let k = (self.speed + z * w * off) / wd;
            let (s, c) = (wd * dt).sin_cos();
            let e = (-z * w * dt).exp();
            let at = e * (off * c + k * s);
            (at, e * wd * (k * c - off * s) - z * w * at)
        };
        self.at = self.to + at;
        self.speed = speed;
    }

    /// It's as good as there: less than `near` away, and not on its way past.
    pub fn is_still(&self, near: f64) -> bool {
        (self.at - self.to).abs() < near && self.speed.abs() < near * 30.0
    }
}

/// A place: from the left, from the top, how wide and how high.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Place {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    fn edges(&self) -> [f64; 4] {
        [self.x, self.x + self.w, self.y, self.y + self.h]
    }

    /// Its middle, across and down, and its size.
    fn body(&self) -> [f64; 4] {
        [self.x + self.w / 2.0, self.y + self.h / 2.0, self.w, self.h]
    }
}

/// A closed line: where it starts, then eight curves of two bends and an end each.
/// (Always as many, and always from the left of the top and round by the right: what's
/// between two of them is drawn from what's between their points.)
pub type Outline = [[f64; 2]; 25];

/// How long the round part of a quarter circle's bends are.
const ROUND: f64 = 0.5523;

#[derive(Clone, Copy, Debug, Default)]
pub struct Drop {
    /// Its middle, across and down, and how wide and high it is when it's still.
    body: [Spring; 4],
    /// Where the middle of it would be if all of it were as slow as its end.
    tail: [Spring; 2],
    /// 1 if it's there to be seen, 0 if not.
    seen: Spring,
    /// It's what's under the pointer.
    light: bool,
    /// How long it stays before it goes.
    stays: f64,
}

impl Drop {
    /// One that goes along with the pointer.
    pub fn light() -> Self {
        Self { light: true, ..Self::default() }
    }

    /// It's there, at once.
    pub fn put(&mut self, to: Place) {
        self.place_at(to);
        self.seen.put(1.0);
        self.stays = 0.0;
    }

    /// It comes up there, from that far to the right: what was there before has gone.
    pub fn come(&mut self, to: Place, from: f64) {
        self.put(to);
        self.seen.at = 0.0;
        self.body[0].at += from;
        self.tail[0].at += from;
    }

    fn place_at(&mut self, to: Place) {
        self.body = to.body().map(Spring::new);
        self.tail = [self.body[0], self.body[1]];
    }

    /// It's there, at once, but comes up as it was going to.
    pub fn carry(&mut self, to: Place) {
        self.place_at(to);
        self.seen.to = 1.0;
        self.stays = 0.0;
    }

    /// It flows there from where it is; if it can't be seen yet it comes up there.
    pub fn flow(&mut self, to: Place) {
        if self.seen.to == 0.0 && self.seen.at < 0.05 {
            return self.come(to, 0.0);
        }
        // (On a Mac what's pointed at is lit at once: no light goes there.)
        if self.light && is_apple() {
            return self.come(to, 1.0);
        }
        self.seen.to = 1.0;
        self.stays = 0.0;
        for (s, to) in self.body.iter_mut().zip(to.body()) {
            s.to = to;
        }
        self.tail[0].to = self.body[0].to;
        self.tail[1].to = self.body[1].to;
    }

    /// It's in the way of nobody: it goes, where it is.
    pub fn dry(&mut self) {
        if self.light && !self.is_dry() {
            self.stays = STAYS;
        }
        self.seen.to = 0.0;
    }

    pub fn is_dry(&self) -> bool {
        self.seen.to == 0.0
    }

    /// Everything's where it belongs, at once.
    pub fn settle(&mut self) {
        self.body.iter_mut().chain(&mut self.tail).chain([&mut self.seen]).for_each(|s| s.put(s.to));
        self.stays = 0.0;
    }

    /// Lets `dt` seconds go by. False once it's still.
    pub fn step(&mut self, dt: f64) -> bool {
        // (A frame that was very late isn't made up for.)
        let dt = dt.clamp(0.0, 0.05);
        // (Apple's plates are drawn out less: like a gel, not like a drop.)
        let [pull, after] = match (self.light, is_apple()) {
            (false, false) => MOVE,
            (true, false) => LIGHT,
            (light, true) => [Pull::apple(if light { 0.2 } else { 0.28 }, 0.0), Pull::apple(if light { 0.22 } else { 0.34 }, 0.0)],
        };
        self.body.iter_mut().for_each(|s| s.step(dt, pull));
        self.tail.iter_mut().for_each(|s| s.step(dt, after));
        self.stays -= dt;
        if self.stays <= 0.0 {
            self.seen.step(dt, SEEN);
        }
        let still = self.stays <= 0.0 && self.body.iter().chain(&self.tail).all(|s| s.is_still(0.12)) && self.seen.is_still(0.01);
        if still {
            self.settle();
        }
        !still
    }

    /// How much of it there is to see, from 0 to 1.
    pub fn seen(&self) -> f64 {
        self.seen.at.clamp(0.0, 1.0)
    }

    fn place(&self, of: impl Fn(&Spring) -> f64) -> Place {
        let [x, y, w, h] = [0, 1, 2, 3].map(|i| of(&self.body[i]));
        let (w, h) = (w.max(0.0), h.max(0.0));
        Place::new(x - w / 2.0, y - h / 2.0, w, h)
    }

    /// The room it takes now, not counting how far it's drawn out.
    pub fn at(&self) -> Place {
        self.place(|s| s.at)
    }

    /// Where it's going, or is.
    pub fn to(&self) -> Place {
        self.place(|s| s.to)
    }

    /// How long its tail is, across and down: to the left or up if that's less than 0.
    /// (Not too long, however far it goes: it's one thing in one place.)
    fn trail(&self) -> [f64; 2] {
        [0, 1].map(|i| {
            let most = (self.body[i + 2].at.max(0.0) * 0.5).min(24.0);
            (self.tail[i].at - self.body[i].at).clamp(-most, most)
        })
    }

    /// The same as a part of the longest there is: 0 when it's still, and at most 1.
    fn lean(&self) -> [f64; 2] {
        let t = self.trail();
        [0, 1].map(|i| t[i].abs() / (self.body[i + 2].at.max(1.0) * 0.5).min(24.0))
    }

    pub fn stretch(&self) -> f64 {
        let [x, y] = self.lean();
        x.hypot(y).min(1.0)
    }

    /// Its outline, with corners of `r` when it's still.
    pub fn outline(&self, r: f64) -> Outline {
        let (p, [sx, sy]) = (self.at(), self.lean());
        // Longer the way it goes, and thinner across by a little: it's the same water. (Not to be
        // seen on something that goes along its short side, whose sides should be quiet.)
        let thin = |n: f64, on: f64| if n > on { 0.0 } else { (n * 0.12).min(5.0) };
        let more = self.trail();
        let (w, h) = ((p.w + more[0].abs() - thin(p.w, p.h) * sy).max(1.0), (p.h + more[1].abs() - thin(p.h, p.w) * sx).max(1.0));
        let (cx, cy) = (p.x + p.w / 2.0, p.y + p.h / 2.0);
        // As if it were lying down, with its tail to the right or left.
        let upright = sy > sx;
        let (mid, across, long, high, tail) = if upright { (cy, cx, h, w, more[1]) } else { (cx, cy, w, h, more[0]) };
        let mid = mid + tail / 2.0;
        let (x0, x1) = (mid - long / 2.0, mid + long / 2.0);
        // That end is a little narrower.
        let s = (sx - sy).abs();
        let (front, back) = (high / 2.0, high / 2.0 - if long < high { 0.0 } else { (high * 0.09).min(3.0) * s });
        let (a, b) = if tail < 0.0 { (back, front) } else { (front, back) };
        let round = |h: f64| (r * (1.0 + 0.7 * s)).min(h).min(long / 2.0).max(0.0);
        let (ra, rb) = (round(a), round(b));
        let (i, j) = (x0 + ra, x1 - rb);
        let (k, third, slope) = (1.0 - ROUND, (j - i) / 3.0, (a - b) / 3.0);
        let mut p: Outline = [
            [i, -a],
            // Along the top, straight.
            [i + third, -a + slope],
            [j - third, -b - slope],
            [j, -b],
            [j + rb * ROUND, -b],
            [x1, -b + rb * k],
            [x1, -b + rb],
            [x1, (-b + rb) / 3.0],
            [x1, (b - rb) / 3.0],
            [x1, b - rb],
            [x1, b - rb * k],
            [j + rb * ROUND, b],
            [j, b],
            // And back along the bottom.
            [j - third, b + slope],
            [i + third, a - slope],
            [i, a],
            [i - ra * ROUND, a],
            [x0, a - ra * k],
            [x0, a - ra],
            [x0, (a - ra) / 3.0],
            [x0, (-a + ra) / 3.0],
            [x0, -a + ra],
            [x0, -a + ra * k],
            [i - ra * ROUND, -a],
            [i, -a],
        ];
        p.iter_mut().for_each(|p| p[1] += across);
        if upright {
            // Stood up it goes round the other way, from the top of the left: that's turned back.
            let was = p;
            for (i, p) in p.iter_mut().enumerate() {
                let [x, y] = was[24 - (i + 3) % 24];
                *p = [y, x];
            }
        }
        p
    }

    /// The rounded box it is, and how round, if it's one: always for something that goes along its
    /// short side, as a tab does. (What draws boxes does so to a part of a pixel, and outlines it may not.)
    pub fn as_box(&self, r: f64) -> Option<(Place, f64)> {
        let o = self.outline(r);
        let place = Place::new(o[18][0], o[0][1], o[6][0] - o[18][0], o[12][1] - o[0][1]);
        let even = |a: f64, b: f64| (a - b).abs() < 0.01;
        (even(o[0][1], o[3][1]) && even(o[12][1], o[15][1]) && even(o[6][0], o[9][0]) && even(o[18][0], o[21][0])).then(|| (place, o[0][0] - place.x))
    }

    /// Whether it looks like any rounded box: it isn't moving, or hardly.
    pub fn is_plain(&self) -> bool {
        self.stretch() < 0.004
    }

    /// What it looks like at each frame from now until it's still, and how much of it there is to see.
    pub fn frames(&self, r: f64, a_second: f64) -> Vec<(Outline, f64)> {
        let mut d = *self;
        let mut all = vec![(d.outline(r), d.seen())];
        while all.len() < (a_second * 2.0) as usize && d.step(1.0 / a_second) {
            all.push((d.outline(r), d.seen()));
        }
        all.push((d.outline(r), d.seen()));
        all
    }
}

/// Something wide that water fills: a menu's sheet. It's poured out of what was
/// pressed, and when there's more or less in it, it flows to that size. An edge
/// that's on its way bows, as far as it's fast.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pond {
    /// Left, right, top and bottom.
    edges: [Spring; 4],
}

/// The furthest an edge of a pond goes past where it belongs, bowed or not.
pub const BANK: f64 = 14.0;

impl Pond {
    pub fn put(&mut self, at: Place) {
        for (e, at) in self.edges.iter_mut().zip(at.edges()) {
            e.put(at);
        }
    }

    pub fn flow(&mut self, to: Place) {
        for (e, to) in self.edges.iter_mut().zip(to.edges()) {
            e.to = to;
        }
    }

    pub fn settle(&mut self) {
        self.edges.iter_mut().for_each(|e| e.put(e.to));
    }

    /// Lets `dt` seconds go by. False once it's still.
    pub fn step(&mut self, dt: f64) -> bool {
        for (i, e) in self.edges.iter_mut().enumerate() {
            e.step(dt.clamp(0.0, 0.05), if i < 2 { ACROSS.now() } else { DOWN.now() });
        }
        let still = self.edges.iter().all(|e| e.is_still(0.12));
        if still {
            self.settle();
        }
        !still
    }

    pub fn at(&self) -> Place {
        let [l, r, t, b] = self.edges.map(|e| e.at);
        Place::new(l, t, (r - l).max(1.0), (b - t).max(1.0))
    }

    /// Its outline, with corners of `r`.
    pub fn outline(&self, r: f64) -> Outline {
        let p = self.at();
        let [l, r0, t, b] = p.edges();
        // How far the middle of each edge is ahead of its ends, or behind.
        let bow = |i: usize| {
            if is_apple() {
                return 0.0;
            }
            let e = &self.edges[i];
            let (out, ahead) = (if i % 2 == 0 { -1.0 } else { 1.0 }, (e.speed * 0.011).clamp(-9.0, 9.0));
            // Never further out than there's room for.
            let past = ((e.at - e.to) * out).max(0.0);
            // And a short one hardly bows.
            let long = if i < 2 { p.h } else { p.w };
            let most = (0.16 * long).min(0.2 * (long - 2.0 * r).max(0.0));
            (ahead * out).min((BANK - 2.0 - past).max(0.0)).clamp(-most, most) * out * 4.0 / 3.0
        };
        let [bl, br, bt, bb] = [0, 1, 2, 3].map(bow);
        let r = r.min(p.w / 2.0).min(p.h / 2.0);
        let (sx, sy) = (((p.w - r * 2.0) * 0.3).max(0.1), ((p.h - r * 2.0) * 0.3).max(0.1));
        // A corner goes on the way its edge got there, so there's no kink between them:
        // `along` the edge, and `out` from it.
        let lean = |s: f64, bow: f64| {
            let long = s.hypot(bow);
            (r * ROUND * s / long, r * ROUND * bow / long)
        };
        let ((tx, ty), (bx, by), (lx, ly), (rx, ry)) = (lean(sx, bt), lean(sx, bb), lean(sy, bl), lean(sy, br));
        [
            [l + r, t],
            [l + r + sx, t + bt],
            [r0 - r - sx, t + bt],
            [r0 - r, t],
            [r0 - r + tx, t - ty],
            [r0 - ry, t + r - rx],
            [r0, t + r],
            [r0 + br, t + r + sy],
            [r0 + br, b - r - sy],
            [r0, b - r],
            [r0 - ry, b - r + rx],
            [r0 - r + bx, b - by],
            [r0 - r, b],
            [r0 - r - sx, b + bb],
            [l + r + sx, b + bb],
            [l + r, b],
            [l + r - bx, b - by],
            [l - ly, b - r + lx],
            [l, b - r],
            [l + bl, b - r - sy],
            [l + bl, t + r + sy],
            [l, t + r],
            [l - ly, t + r - lx],
            [l + r - tx, t - ty],
            [l + r, t],
        ]
    }

    pub fn frames(&self, r: f64, a_second: f64) -> Vec<Outline> {
        let mut d = *self;
        let mut all = vec![d.outline(r)];
        while all.len() < (a_second * 2.0) as usize && d.step(1.0 / a_second) {
            all.push(d.outline(r));
        }
        all.push(d.outline(r));
        all
    }
}

/// How a pond's sides go, and its top and bottom.
const ACROSS: Pull = Pull(25.0, 0.78);
const DOWN: Pull = Pull(21.0, 0.7);

/// From 0 to 1 and a little over on the way, as something poured into its place
/// does: how far it is after each frame, until it's there.
pub fn pour(pull: Pull, a_second: f64) -> Vec<f64> {
    let mut s = Spring { at: 0.0, to: 1.0, speed: 0.0 };
    let mut all = vec![0.0];
    while all.len() < (a_second * 2.0) as usize {
        s.step(1.0 / a_second, pull.now());
        if s.is_still(0.002) {
            break;
        }
        all.push(s.at);
    }
    all.push(1.0);
    all
}

/// How something opens: quick, and once over.
pub const OPEN: Pull = Pull(22.0, 0.72);
/// How something pressed comes back.
pub const BACK: Pull = Pull(28.0, 0.5);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_apple_has_it_nothing_bows_and_little_goes_too_far() {
        as_apple(true);
        // Apple's own `snappy` and `bouncy`, half a second long.
        let p = Pull::apple(0.5, 0.15);
        assert!((p.0 * p.0 - (std::f64::consts::TAU / 0.5).powi(2)).abs() < 1e-9 && (p.1 - 0.85).abs() < 1e-9);
        let (over, long) = [OPEN, BACK, PANEL].map(|p| pour(p, 60.0)).iter().fold((0.0f64, 0), |(m, n), all| (all.iter().fold(m, |m, x| m.max(*x)), n.max(all.len())));
        assert!(over > 1.0 && over < 1.05 && long < 45, "{over} {long}");
        // A sheet is a rounded box all the way.
        let mut p = Pond::default();
        p.put(Place::new(40.0, 0.0, 60.0, 12.0));
        p.flow(Place::new(0.0, 0.0, 280.0, 320.0));
        for o in p.frames(24.0, 60.0) {
            assert!(o[0][1] == o[1][1] && o[1][1] == o[3][1] && o[6][0] == o[7][0], "{o:?}");
        }
        // And what's chosen gets there once, hardly drawn out.
        let mut d = Drop::default();
        d.put(Place::new(0.0, 0.0, 100.0, 26.0));
        d.flow(Place::new(300.0, 0.0, 100.0, 26.0));
        let mut far = 0.0;
        while d.step(1.0 / 60.0) {
            assert!(d.at().x >= far - 1e-9 && d.at().x <= 300.01);
            far = d.at().x;
        }
        assert_eq!(d.at(), Place::new(300.0, 0.0, 100.0, 26.0));
    }

    #[test]
    fn a_pond_pours_out_and_stays_on_its_banks() {
        let (from, to) = (Place::new(40.0, 0.0, 60.0, 12.0), Place::new(0.0, 0.0, 280.0, 320.0));
        let mut p = Pond::default();
        p.put(from);
        p.flow(to);
        let all = p.frames(17.0, 60.0);
        assert!((14..60).contains(&all.len()), "{} frames", all.len());
        let mut bowed = false;
        for o in &all {
            for [x, y] in o {
                // (A curve stays inside its bends, and a bow is three quarters of them.)
                assert!(*x > -BANK - 4.0 && *x < 280.0 + BANK + 4.0 && *y > -BANK - 4.0 && *y < 320.0 + BANK + 4.0, "{x} {y}");
            }
            bowed |= o[13][1] > o[12][1] + 4.0;
        }
        assert!(bowed);
        // It ends as the box it should be, with straight edges.
        let end = all[all.len() - 1];
        assert_eq!((end[0], end[1][1], end[6][0], end[13][1]), ([17.0, 0.0], 0.0, 280.0, 320.0));
        // More in it on the way: it goes on from where it is.
        let mut p = Pond::default();
        p.put(from);
        p.flow(to);
        (0..5).for_each(|_| { p.step(1.0 / 60.0); });
        let was = p.at();
        p.flow(from);
        assert_eq!(p.at(), was);
    }

    const A: Place = Place { x: 2.0, y: 2.0, w: 100.0, h: 26.0 };
    const B: Place = Place { x: 102.0, y: 2.0, w: 100.0, h: 26.0 };

    #[test]
    fn a_spring_is_the_same_however_often_it_is_asked() {
        for pull in [MOVE[0], MOVE[1], SEEN, PANEL, BACK] {
            let (mut a, mut b) = (Spring { at: 0.0, to: 80.0, speed: 300.0 }, Spring { at: 0.0, to: 80.0, speed: 300.0 });
            a.step(0.1, pull);
            (0..100).for_each(|_| b.step(0.001, pull));
            assert!((a.at - b.at).abs() < 1e-6 && (a.speed - b.speed).abs() < 1e-4, "{a:?} {b:?}");
            (0..200).for_each(|_| a.step(0.016, pull));
            assert!((a.at - 80.0).abs() < 1e-6);
        }
    }

    #[test]
    fn it_flows_there_and_is_still() {
        let mut d = Drop::default();
        d.put(A);
        assert!(!d.step(0.016) && d.at() == A && d.is_plain());
        d.flow(B);
        let (mut most, mut past, mut n) = (0f64, 0f64, 0);
        while d.step(1.0 / 60.0) {
            most = most.max(d.stretch());
            past = past.max(d.at().x + d.at().w - 202.0);
            n += 1;
            assert_eq!((d.at().w, d.at().y), (100.0, 2.0));
        }
        assert_eq!(d.at(), B);
        assert!(d.is_plain());
        assert!((12..60).contains(&n), "{n} frames");
        assert!(most > 0.25 && most <= 1.0, "{most}");
        assert!(past <= 0.0, "{past}");
    }

    #[test]
    fn it_is_always_one_thing() {
        // Beside each other, under each other, and far away: a tab, a switch's knob, a menu's line.
        let tab = |i: f64| Place::new(8.0, i * 38.0, 240.0, 36.0);
        let knob = |x: f64| Place::new(x, 2.0, 17.0, 17.0);
        for (from, to) in [(A, B), (B, A), (tab(0.0), tab(1.0)), (tab(9.0), tab(0.0)), (knob(2.0), knob(17.0))] {
            let mut d = Drop::default();
            d.put(from);
            d.flow(to);
            while d.step(1.0 / 120.0) {
                let (o, at) = (d.outline(8.0), d.at());
                let upright = from.x == to.x;
                let (along, across) = if upright { (1, 0) } else { (0, 1) };
                let gap = |i: usize, j: usize| o[i][across] - o[j][across];
                let (a, m, b) = if upright { (gap(6, 21), (gap(7, 20) + gap(8, 19)) / 2.0, gap(9, 18)) } else { (gap(15, 0), (gap(14, 1) + gap(13, 2)) / 2.0, gap(12, 3)) };
                // It has no waist, and hardly gets longer, however far it goes.
                assert!(m >= a.min(b) - 1e-9 && m <= a.max(b) + 1e-9, "{a} {m} {b}");
                let long = o.iter().map(|p| p[along]).fold(f64::MIN, f64::max) - o.iter().map(|p| p[along]).fold(f64::MAX, f64::min);
                let still = if upright { at.h } else { at.w };
                assert!(long >= still - 1e-9 && long <= still * 1.5 + 1e-9, "{long} for {still}");
                // The end it goes to is the wider one.
                let onward = d.trail()[along] < 0.0;
                assert!(if onward { b >= a } else { a >= b });
            }
            assert_eq!(d.at(), to);
        }
    }

    #[test]
    fn what_is_between_two_frames_is_like_them() {
        // Core Animation draws what's between two outlines point by point. So none of them may go from
        // one place on it to another, as they'd do if it began at another corner: it'd fold up.
        for (from, to) in [(A, B), (B, A), (Place::new(8.0, 0.0, 240.0, 36.0), Place::new(8.0, 38.0, 240.0, 36.0)), (Place::new(8.0, 300.0, 240.0, 36.0), Place::new(8.0, 0.0, 240.0, 36.0)), (A, Place::new(40.0, 90.0, 60.0, 60.0))] {
            let mut d = Drop::default();
            d.put(from);
            d.flow(to);
            for w in d.frames(9.0, 60.0).windows(2) {
                let far = (0..25).map(|i| (w[1].0[i][0] - w[0].0[i][0]).hypot(w[1].0[i][1] - w[0].0[i][1])).fold(0.0, f64::max);
                let most = (to.x - from.x).hypot(to.y - from.y) * 0.2 + 8.0;
                assert!(far < most, "{far} of {most}, from {:?} to {:?}", w[0].0, w[1].0);
            }
        }
    }

    #[test]
    fn no_edge_ever_goes_back() {
        // On the way to another tab, near or far, each edge only goes onward, and then stays: a
        // twitch of one pixel at the end is what's noticed of it all.
        let tab = |i: usize| Place::new(8.0, i as f64 * 38.0, 240.0, 36.0);
        for (new, from, to) in [(Drop::default as fn() -> Drop, 0, 1), (Drop::default, 7, 0), (Drop::light, 0, 1), (Drop::light, 9, 2)] {
            let mut d = new();
            d.put(tab(from));
            d.flow(tab(to));
            let way = if to > from { 1.0 } else { -1.0 };
            let ends = |d: &Drop| {
                let o = d.outline(9.0);
                let of = |i: usize| (o.iter().map(|p| p[i]).fold(f64::MAX, f64::min), o.iter().map(|p| p[i]).fold(f64::MIN, f64::max));
                (of(0), of(1))
            };
            let mut was = ends(&d);
            while d.step(1.0 / 60.0) {
                let now = ends(&d);
                assert!((now.1 .0 - was.1 .0) * way > -0.2 && (now.1 .1 - was.1 .1) * way > -0.2, "{was:?} {now:?}");
                assert!((now.0 .0 - 8.0).abs() < 1e-6 && (now.0 .1 - 248.0).abs() < 1e-6, "its sides stay: {now:?}");
                was = now;
            }
            assert_eq!(d.at(), tab(to));
        }
    }

    #[test]
    fn a_tab_s_is_always_a_box() {
        let mut d = Drop::default();
        d.put(Place::new(8.0, 0.0, 240.0, 36.0));
        d.flow(Place::new(8.0, 76.0, 240.0, 36.0));
        while d.step(1.0 / 60.0) {
            let (at, round) = d.as_box(9.0).unwrap();
            assert!(at.h >= 36.0 - 1e-6 && at.h < 54.1 && (9.0..16.0).contains(&round), "{at:?} {round}");
        }
        // A plate that's wider than high has a narrower tail.
        d.put(A);
        d.flow(B);
        (0..5).for_each(|_| { d.step(1.0 / 60.0); });
        assert!(d.as_box(7.0).is_none());
    }

    #[test]
    fn a_light_is_not_put_out_by_a_gap() {
        let mut d = Drop::light();
        d.flow(A);
        while d.step(1.0 / 60.0) {}
        d.dry();
        for _ in 0..4 {
            d.step(1.0 / 60.0);
            assert_eq!(d.seen(), 1.0);
        }
        d.flow(B);
        while d.step(1.0 / 60.0) {
            assert_eq!(d.seen(), 1.0);
        }
        assert_eq!(d.at(), B);
        // Nothing comes: it goes out.
        d.dry();
        let mut n = 0;
        while d.step(1.0 / 60.0) {
            n += 1;
        }
        assert!(d.seen() == 0.0 && n < 30, "{n}");
        // And another comes in from beside where it belongs.
        d.come(B, 36.0);
        assert_eq!((d.at().x, d.to(), d.seen()), (B.x + 36.0, B, 0.0));
    }

    #[test]
    fn a_panel_is_there_soon_and_never_too_far() {
        let mut s = Spring { at: 0.0, to: 1.0, speed: 0.0 };
        (0..18).for_each(|_| s.step(1.0 / 60.0, PANEL));
        assert!(s.at > 0.97 && s.at <= 1.0, "{}", s.at);
        (0..60).for_each(|_| {
            s.step(1.0 / 60.0, PANEL);
            assert!(s.at <= 1.0);
        });
    }

    #[test]
    fn sent_elsewhere_it_keeps_its_speed() {
        let mut d = Drop::default();
        d.put(A);
        d.flow(B);
        (0..5).for_each(|_| { d.step(1.0 / 60.0); });
        let (at, speed) = (d.at(), d.body[0].speed);
        d.flow(A);
        assert_eq!((d.at(), d.body[0].speed), (at, speed));
        d.step(1.0 / 240.0);
        assert!((d.at().x - at.x).abs() < 8.0);
        while d.step(1.0 / 60.0) {}
        assert_eq!(d.at(), A);
    }

    #[test]
    fn still_it_is_a_rounded_box() {
        let mut d = Drop::default();
        d.put(A);
        let p = d.outline(7.0);
        assert_eq!(p[0], [9.0, 2.0]);
        assert_eq!(p[6], [102.0, 9.0]);
        assert_eq!(p[12], [95.0, 28.0]);
        assert_eq!(p[18], [2.0, 21.0]);
        assert_eq!(p[24], p[0]);
        // More round than it can be: it's as round as it can.
        assert_eq!(d.outline(99.0)[0], [15.0, 2.0]);
    }

    #[test]
    fn it_comes_up_where_it_is_wanted() {
        let mut d = Drop::default();
        assert_eq!(d.seen(), 0.0);
        d.flow(A);
        assert_eq!((d.at(), d.seen()), (A, 0.0));
        while d.step(1.0 / 60.0) {}
        assert_eq!(d.seen(), 1.0);
        d.dry();
        while d.step(1.0 / 60.0) {}
        assert_eq!(d.seen(), 0.0);
        d.flow(B);
        assert_eq!(d.at(), B);
    }

    #[test]
    fn a_sheet_that_draws_in_hardly_bows() {
        let mut p = Pond::default();
        p.put(Place::new(0.0, 0.0, 270.0, 275.0));
        p.flow(Place::new(0.0, 0.0, 250.0, 85.0));
        for line in p.frames(17.0, 60.0) {
            // The middle of the lower edge, and where that ends.
            let bow = line[13][1] - line[12][1];
            assert!(bow.abs() <= 12.01, "{bow}");
        }
    }

    #[test]
    fn frames_end_where_it_does() {
        let mut d = Drop::default();
        d.put(A);
        d.flow(B);
        let all = d.frames(7.0, 60.0);
        assert!(all.len() > 12 && all.len() < 60, "{}", all.len());
        assert_eq!(all[0].0, d.outline(7.0));
        d.settle();
        assert_eq!(all.last(), Some(&(d.outline(7.0), 1.0)));
        let p = pour(OPEN, 60.0);
        assert!(p.len() < 50 && p.iter().any(|x| *x > 1.0) && p.iter().all(|x| *x < 1.1) && p.last() == Some(&1.0));
    }
}
