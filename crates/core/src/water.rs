//! How things flow in Volant's window. What's behind the thing in front (a tab,
//! a menu's line, a switch's knob) is a drop of water: sent somewhere else, all
//! of it goes there together, a little longer and rounder the faster it goes, and
//! it's itself again as it gets there, a touch further than it should be and
//! back. It's always one thing with no waist: drawn out over both places it
//! would look like two running into each other. Sent elsewhere before it's
//! there, it goes from where it is, as fast as it was going.
//!
//! A menu's sheet is a pond: it's poured out, and flows to the size of what's in it.
//!
//! The same on every system, which only has to fill the outline.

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

/// How a drop goes.
const MOVE: Pull = Pull(25.0, 0.78);
/// How it comes up and goes, and how it goes when another comes to where it is: it's out of the way by then.
const SEEN: Pull = Pull(26.0, 1.0);
const GONE: Pull = Pull(60.0, 1.0);
/// How a side panel comes and goes, and the page with it. (Never too far: there's nothing behind it.)
pub const PANEL: Pull = Pull(22.0, 1.0);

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
/// (Always as many, so one can become another.)
pub type Outline = [[f64; 2]; 25];

/// How long the round part of a quarter circle's bends are.
const ROUND: f64 = 0.5523;

#[derive(Clone, Copy, Debug, Default)]
pub struct Drop {
    /// Its middle, across and down, and how wide and high it is when it's still.
    body: [Spring; 4],
    /// 1 if it's there to be seen, 0 if not.
    seen: Spring,
    /// It goes quickly.
    makes_way: bool,
}

impl Drop {
    /// It's there, at once.
    pub fn put(&mut self, to: Place) {
        for (s, at) in self.body.iter_mut().zip(to.body()) {
            s.put(at);
        }
        self.seen.put(1.0);
    }

    /// It comes up there, from that far to the right: what was there before has gone.
    pub fn come(&mut self, to: Place, from: f64) {
        self.put(to);
        self.seen.at = 0.0;
        self.body[0].at += from;
    }

    /// It's there, at once, but comes up as it was going to.
    pub fn carry(&mut self, to: Place) {
        for (s, at) in self.body.iter_mut().zip(to.body()) {
            s.put(at);
        }
        self.seen.to = 1.0;
    }

    /// It flows there from where it is; if it can't be seen yet it comes up there.
    pub fn flow(&mut self, to: Place) {
        if self.seen.to == 0.0 && self.seen.at < 0.05 {
            return self.come(to, 0.0);
        }
        self.seen.to = 1.0;
        for (s, to) in self.body.iter_mut().zip(to.body()) {
            s.to = to;
        }
    }

    /// It's in the way of nobody: it goes, where it is.
    pub fn dry(&mut self) {
        if !self.is_dry() {
            self.makes_way = false;
        }
        self.seen.to = 0.0;
    }

    /// The same, but another one's coming to where it is.
    pub fn make_way(&mut self) {
        self.seen.to = 0.0;
        self.makes_way = true;
    }

    pub fn is_dry(&self) -> bool {
        self.seen.to == 0.0
    }

    /// Everything's where it belongs, at once.
    pub fn settle(&mut self) {
        self.body.iter_mut().chain([&mut self.seen]).for_each(|s| s.put(s.to));
    }

    /// Lets `dt` seconds go by. False once it's still.
    pub fn step(&mut self, dt: f64) -> bool {
        // (A frame that was very late isn't made up for.)
        let dt = dt.clamp(0.0, 0.05);
        self.body.iter_mut().for_each(|s| s.step(dt, MOVE));
        self.seen.step(dt, if self.is_dry() && self.makes_way { GONE } else { SEEN });
        let still = self.body.iter().all(|s| s.is_still(0.12)) && self.seen.is_still(0.01);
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

    /// How far it's drawn out, across and down: 0 when it's still, and never quite 1.
    /// (How fast that is depends on how long it is that way.)
    fn lean(&self) -> [f64; 2] {
        let fast = [0, 1].map(|i| self.body[i].speed.abs() / self.body[i + 2].at.max(8.0));
        let all = fast[0].hypot(fast[1]);
        if all < 1e-6 {
            return [0.0; 2];
        }
        let s = 1.0 - (-all / 12.0).exp();
        fast.map(|f| s * f / all)
    }

    pub fn stretch(&self) -> f64 {
        let [x, y] = self.lean();
        x.hypot(y)
    }

    /// Its outline, with corners of `r` when it's still.
    pub fn outline(&self, r: f64) -> Outline {
        let (p, [sx, sy]) = (self.at(), self.lean());
        // Longer the way it goes and thinner across, by a little: it's the same water.
        let (long, thin) = (|n: f64| (n * 0.3).min(20.0), |n: f64| (n * 0.12).min(5.0));
        let (w, h) = ((p.w + long(p.w) * sx - thin(p.w) * sy).max(1.0), (p.h + long(p.h) * sy - thin(p.h) * sx).max(1.0));
        let (cx, cy) = (p.x + p.w / 2.0, p.y + p.h / 2.0);
        // As if it were lying down, and going to the right or left.
        let upright = sy > sx;
        let (mid, across, long, high, speed) = if upright { (cy, cx, h, w, self.body[1].speed) } else { (cx, cy, w, h, self.body[0].speed) };
        let (x0, x1) = (mid - long / 2.0, mid + long / 2.0);
        // The end that comes after is a little narrower. (Not to be seen on something that goes along its short side.)
        let s = (sx - sy).abs();
        let (front, back) = (high / 2.0, high / 2.0 - (high * 0.09).min(3.0) * s * (long / high.max(1.0)).min(1.0));
        let (a, b) = if speed > 0.0 { (back, front) } else { (front, back) };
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
            [x1, -b + rb],
            [x1, b - rb],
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
            [x0, a - ra],
            [x0, -a + ra],
            [x0, -a + ra],
            [x0, -a + ra * k],
            [i - ra * ROUND, -a],
            [i, -a],
        ];
        p.iter_mut().for_each(|p| p[1] += across);
        if upright {
            p.iter_mut().for_each(|p| p.swap(0, 1));
        }
        p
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

/// What's under the pointer, lit a little. Beside a drop that marks what's
/// chosen it stays where it is, and comes up under what's pointed at next while it
/// goes from the last: two things that go about in one list, and through each
/// other, are one too many. Where there's no such drop it goes along with the pointer.
#[derive(Clone, Copy, Debug, Default)]
pub struct Glow {
    all: [Drop; 4],
    now: usize,
    /// What it's under, by any number that's only that one's.
    who: usize,
}

/// Which of these should come up at `to`, and whether it's there still: else it's the one there's least of.
pub fn next_glow(all: &[Drop], to: Place) -> (usize, bool) {
    let there = |d: &Drop| {
        let (a, b) = (d.to(), to);
        d.seen() > 0.0 && (a.x - b.x).abs() + (a.y - b.y).abs() + (a.w - b.w).abs() + (a.h - b.h).abs() < 1.0
    };
    let least = || (0..all.len()).min_by(|a, b| all[*a].seen().total_cmp(&all[*b].seen())).unwrap_or(0);
    all.iter().position(there).map_or_else(|| (least(), false), |i| (i, true))
}

impl Glow {
    /// The pointer's over `who`, which is there. `goes`: it goes along.
    pub fn over(&mut self, who: usize, to: Place, goes: bool) {
        if !goes && (who != self.who || self.all[self.now].is_dry()) {
            self.all[self.now].dry();
            let (next, there) = next_glow(&self.all, to);
            self.now = next;
            if !there {
                self.all[next].come(to, 0.0);
            }
        }
        self.who = who;
        self.all[self.now].flow(to);
    }

    /// It's over nothing, or over what's `chosen`.
    pub fn none(&mut self, chosen: bool) {
        for d in &mut self.all {
            if chosen { d.make_way() } else { d.dry() }
        }
    }

    pub fn settle(&mut self) {
        self.all.iter_mut().for_each(|d| d.settle());
    }

    /// Lets `dt` seconds go by. False once it's still.
    pub fn step(&mut self, dt: f64) -> bool {
        self.all.iter_mut().fold(false, |more, d| d.step(dt) | more)
    }

    pub fn drops(&self) -> impl Iterator<Item = &Drop> {
        self.all.iter().filter(|d| d.seen() > 0.01)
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
            e.step(dt.clamp(0.0, 0.05), if i < 2 { ACROSS } else { DOWN });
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
        s.step(1.0 / a_second, pull);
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
        for pull in [MOVE, SEEN, PANEL, BACK] {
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
        assert!(past > 0.5 && past < 4.0, "{past}");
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
                let (a, m, b) = (o[15][across] - o[0][across], (o[14][across] - o[1][across] + o[13][across] - o[2][across]) / 2.0, o[12][across] - o[3][across]);
                // It has no waist, and hardly gets longer, however far it goes.
                assert!(m >= a.min(b) - 1e-9 && m <= a.max(b) + 1e-9, "{a} {m} {b}");
                let long = o.iter().map(|p| p[along]).fold(f64::MIN, f64::max) - o.iter().map(|p| p[along]).fold(f64::MAX, f64::min);
                let still = if upright { at.h } else { at.w };
                assert!(long >= still - 1e-9 && long <= still * 1.3 + 1e-9, "{long} for {still}");
                // The end it goes to is the wider one.
                let onward = d.body[along].speed > 0.0;
                assert!(if onward { b >= a } else { a >= b });
            }
            assert_eq!(d.at(), to);
        }
    }

    #[test]
    fn it_is_gone_before_another_comes() {
        let mut d = Drop::default();
        d.put(A);
        d.make_way();
        (0..4).for_each(|_| { d.step(1.0 / 60.0); });
        assert!(d.seen() < 0.1, "{}", d.seen());
        d.come(B, 36.0);
        assert_eq!((d.at().x, d.to(), d.seen()), (B.x + 36.0, B, 0.0));
    }

    #[test]
    fn a_glow_beside_a_plate_stays_where_it_is() {
        let tab = |i: usize| Place::new(8.0, i as f64 * 38.0, 240.0, 36.0);
        let mut g = Glow::default();
        // Over a few, over a gap, over the chosen one, and back and forth as fast as it goes.
        for who in [1, 2, 3, 0, 3, 9, 1, 2, 1, 2, 1, 2, 5, 6, 7, 8] {
            match who {
                0 => g.none(false),
                9 => g.none(true),
                _ => g.over(who, tab(who), false),
            }
            for _ in 0..3 {
                g.step(1.0 / 60.0);
                // Each is right behind one of them, and as it is when it's still.
                assert!(g.drops().all(|d| d.is_plain() && (1..9).any(|i| d.at() == tab(i))));
            }
        }
        while g.step(1.0 / 60.0) {}
        assert_eq!(g.drops().map(|d| (d.at(), d.seen())).collect::<Vec<_>>(), [(tab(8), 1.0)]);
        // A gap that's crossed is hardly noticed.
        g.none(false);
        g.step(1.0 / 60.0);
        g.over(8, tab(8), false);
        let least = (0..20).map(|_| { g.step(1.0 / 60.0); g.drops().next().map_or(0.0, |d| d.seen()) }).fold(1.0, f64::min);
        assert!(least > 0.8 && g.drops().count() == 1, "{least}");
        // What it's under moves: it goes along.
        g.over(8, tab(7), false);
        g.step(1.0 / 60.0);
        assert!(g.drops().count() == 1 && !g.drops().next().unwrap().is_plain());
        // And with no plate there it goes from one to the other.
        let mut g = Glow::default();
        g.over(1, tab(1), true);
        while g.step(1.0 / 60.0) {}
        g.over(2, tab(2), true);
        g.step(1.0 / 60.0);
        assert!(g.drops().count() == 1 && !g.drops().next().unwrap().is_plain());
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
