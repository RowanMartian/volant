//! How things flow in Volant's window. What's behind the thing in front (a tab,
//! a menu's line, a switch's knob) is a drop of water: sent somewhere else, its
//! near edge sets out first and the rest is pulled after it, so it's long and
//! thin on the way, with a neck, and round again as it gets there, a little
//! further than it should be and back. Sent elsewhere before that, it goes from
//! where it is, as fast as it was going.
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

/// The edge that goes first, and the one that's pulled along.
const LEAD: Pull = Pull(27.0, 0.74);
const TAIL: Pull = Pull(16.5, 0.82);
/// The edges it doesn't move along.
const SIDE: Pull = Pull(24.0, 0.9);
const SEEN: Pull = Pull(26.0, 1.0);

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
}

/// A closed line: where it starts, then eight curves of two bends and an end each.
/// (Always as many, so one can become another.)
pub type Outline = [[f64; 2]; 25];

/// How long the round part of a quarter circle's bends are.
const ROUND: f64 = 0.5523;

#[derive(Clone, Copy, Debug, Default)]
pub struct Drop {
    /// Left, right, top and bottom.
    edges: [Spring; 4],
    /// 1 if it's there to be seen, 0 if not.
    seen: Spring,
    /// It moves up and down, not to the sides.
    upright: bool,
    /// Towards the right, or down.
    onward: bool,
}

impl Drop {
    /// It's there, at once.
    pub fn put(&mut self, to: Place) {
        for (e, at) in self.edges.iter_mut().zip(to.edges()) {
            e.put(at);
        }
        self.seen.put(1.0);
    }

    /// It flows there from where it is; if it can't be seen yet it comes up there.
    pub fn flow(&mut self, to: Place) {
        if self.seen.to == 0.0 && self.seen.at < 0.05 {
            self.put(to);
            self.seen.at = 0.0;
            return;
        }
        self.seen.to = 1.0;
        let to = to.edges();
        if self.edges.iter().zip(to).all(|(e, to)| (e.to - to).abs() < 0.01) {
            return;
        }
        let by = |a: usize, b: usize| (to[a] + to[b] - self.edges[a].at - self.edges[b].at) / 2.0;
        let (across, down) = (by(0, 1), by(2, 3));
        // (One that hardly moves keeps to the way it went.)
        if across.abs().max(down.abs()) > 1.0 {
            self.upright = down.abs() > across.abs();
            self.onward = if self.upright { down > 0.0 } else { across > 0.0 };
        }
        for (e, to) in self.edges.iter_mut().zip(to) {
            e.to = to;
        }
    }

    /// It's in the way of nobody: it goes, where it is.
    pub fn dry(&mut self) {
        self.seen.to = 0.0;
    }

    pub fn is_dry(&self) -> bool {
        self.seen.to == 0.0
    }

    /// Everything's where it belongs, at once.
    pub fn settle(&mut self) {
        self.edges.iter_mut().chain([&mut self.seen]).for_each(|s| s.put(s.to));
    }

    /// Lets `dt` seconds go by. False once it's still.
    pub fn step(&mut self, dt: f64) -> bool {
        // (A frame that was very late isn't made up for.)
        let dt = dt.clamp(0.0, 0.05);
        let along = if self.upright { 2 } else { 0 };
        let first = along + self.onward as usize;
        for (i, e) in self.edges.iter_mut().enumerate() {
            e.step(dt, if i == first { LEAD } else if i / 2 == along / 2 { TAIL } else { SIDE });
        }
        self.seen.step(dt, SEEN);
        let still = self.edges.iter().all(|e| e.is_still(0.12)) && self.seen.is_still(0.01);
        if still {
            self.settle();
        }
        !still
    }

    /// How much of it there is to see, from 0 to 1.
    pub fn seen(&self) -> f64 {
        self.seen.at.clamp(0.0, 1.0)
    }

    /// The room it takes now, not counting how thin it is.
    pub fn at(&self) -> Place {
        let [l, r, t, b] = self.edges.map(|e| e.at);
        Place::new(l, t, (r - l).max(0.0), (b - t).max(0.0))
    }

    /// Where it's going, or is.
    pub fn to(&self) -> Place {
        let [l, r, t, b] = self.edges.map(|e| e.to);
        Place::new(l, t, r - l, b - t)
    }

    /// How far it's drawn out: 0 as it should be, 1 as far as it goes; under 0 it's pressed together.
    pub fn stretch(&self) -> f64 {
        let (now, to) = (self.at(), self.to());
        let (long, right) = if self.upright { (now.h, to.h) } else { (now.w, to.w) };
        if right <= 0.0 {
            return 0.0;
        }
        let over = (long - right) / right.max(48.0);
        if over > 0.0 { 1.0 - (-2.4 * over).exp() } else { over.max(-0.3) }
    }

    /// Its outline, with corners of `r` when it's still.
    pub fn outline(&self, r: f64) -> Outline {
        let (at, s) = (self.at(), self.stretch());
        // As if it were lying down: a is the end it leaves or goes to on the left.
        let (x0, x1, mid, high) = if self.upright { (at.y, at.y + at.h, at.x + at.w / 2.0, at.w) } else { (at.x, at.x + at.w, at.y + at.h / 2.0, at.h) };
        // It isn't wider than it's there for by much, however wide that is: that wouldn't look like water.
        let give = (high / 2.0).min(18.0);
        let half = |thin: f64| (high / 2.0 - give * thin).max(0.5);
        let out = s.max(0.0);
        let (front, back, neck) = (half(0.1 * out + 0.1 * s.min(0.0)), half(0.56 * out + 0.1 * s.min(0.0)), give * 0.5 * out);
        let (a, b) = if self.onward { (back, front) } else { (front, back) };
        let long = (x1 - x0).max(1.0);
        let round = |h: f64| (r + (h.min(give.max(r)) - r) * out.powf(0.6)).min(h).min(long / 2.0).max(0.0);
        let (ra, rb) = (round(a), round(b));
        let (i, j) = (x0 + ra, x1 - rb);
        let k = 1.0 - ROUND;
        let third = (j - i) / 3.0;
        let mut p: Outline = [
            [i, mid - a],
            // Along the top, with the neck in it.
            [i + third, mid - a + neck],
            [j - third, mid - b + neck],
            [j, mid - b],
            [j + rb * ROUND, mid - b],
            [x1, mid - b + rb * k],
            [x1, mid - b + rb],
            [x1, mid - b + rb],
            [x1, mid + b - rb],
            [x1, mid + b - rb],
            [x1, mid + b - rb * k],
            [j + rb * ROUND, mid + b],
            [j, mid + b],
            // And back along the bottom.
            [j - third, mid + b - neck],
            [i + third, mid + a - neck],
            [i, mid + a],
            [i - ra * ROUND, mid + a],
            [x0, mid + a - ra * k],
            [x0, mid + a - ra],
            [x0, mid + a - ra],
            [x0, mid - a + ra],
            [x0, mid - a + ra],
            [x0, mid - a + ra * k],
            [i - ra * ROUND, mid - a],
            [i, mid - a],
        ];
        if self.upright {
            p.iter_mut().for_each(|p| p.swap(0, 1));
        }
        p
    }

    /// Whether it looks like any rounded box: it isn't moving, or hardly.
    pub fn is_plain(&self) -> bool {
        self.stretch().abs() < 0.004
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
        for pull in [LEAD, TAIL, SEEN, BACK] {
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
            // Its edges are never the wrong way round.
            assert!(d.at().w > 20.0, "{:?}", d.at());
        }
        assert_eq!(d.at(), B);
        assert!(d.is_plain());
        assert!((12..60).contains(&n), "{n} frames");
        assert!(most > 0.25 && most <= 1.0, "{most}");
        assert!(past > 0.5 && past < 8.0, "{past}");
    }

    #[test]
    fn the_front_goes_first() {
        for (from, to, right) in [(A, B, true), (B, A, false)] {
            let mut d = Drop::default();
            d.put(from);
            d.flow(to);
            (0..4).for_each(|_| { d.step(1.0 / 60.0); });
            let p = d.outline(7.0);
            // How high it is on the left, and on the right.
            let (left, end) = (p[15][1] - p[0][1], p[12][1] - p[3][1]);
            assert_eq!(end > left, right, "{left} {end}");
            // And between them it's thinner than either.
            assert!(p[14][1] - p[1][1] < left.min(end));
        }
    }

    #[test]
    fn sent_elsewhere_it_keeps_its_speed() {
        let mut d = Drop::default();
        d.put(A);
        d.flow(B);
        (0..5).for_each(|_| { d.step(1.0 / 60.0); });
        let (at, speed) = (d.at(), d.edges[1].speed);
        d.flow(A);
        assert_eq!((d.at(), d.edges[1].speed), (at, speed));
        d.step(1.0 / 240.0);
        assert!((d.at().w - at.w).abs() < 8.0);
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
    fn up_and_down_too() {
        let mut d = Drop::default();
        d.put(Place::new(8.0, 0.0, 240.0, 36.0));
        d.flow(Place::new(8.0, 76.0, 240.0, 36.0));
        (0..4).for_each(|_| { d.step(1.0 / 60.0); });
        assert!(d.upright && d.stretch() > 0.2);
        let p = d.outline(9.0);
        // Wide things give a little, not half their width.
        let left = p.iter().map(|p| p[0]).fold(f64::MAX, f64::min);
        assert!((8.0..18.0).contains(&left), "{left}");
        assert!(p.iter().flatten().all(|n| n.is_finite()));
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
