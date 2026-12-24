//! Volant's jet: the 3D model from the website, and how it flies past: now and
//! then over the new tab page, each time another way, and in a flash when you
//! search. This works out what to draw, a list of flat shapes a frame; each
//! system's window only has to fill them in.
//!
//! The model is flat facets in a BSP tree, so parts that cut through each other
//! are drawn right from any side without a depth buffer. x points to the nose,
//! y to the left wing, z up.

type V = [f64; 3];

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: V) -> V {
    let l = dot(a, a).sqrt();
    if l > 0.0 { a.map(|v| v / l) } else { a }
}
fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
fn lerp3(a: V, b: V, t: f64) -> V {
    [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t)]
}
/// From 0 to 1, starting and ending gently.
pub fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ---------------------------------------------------------------- where it is

/// Turned (roll about x, then pitch with the nose up, then yaw) and moved.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    roll: f64,
    pitch: f64,
    yaw: f64,
    at: V,
}

struct Placed {
    m: [f64; 9],
    at: V,
}

impl Pose {
    fn place(&self) -> Placed {
        let ((sr, cr), (sp, cp), (sy, cy)) = (self.roll.sin_cos(), (-self.pitch).sin_cos(), self.yaw.sin_cos());
        let m = [cy * cp, cy * sp * sr - sy * cr, cy * sp * cr + sy * sr, sy * cp, sy * sp * sr + cy * cr, sy * sp * cr - cy * sr, -sp, cp * sr, cp * cr];
        Placed { m, at: self.at }
    }
}

impl Placed {
    fn spin(&self, v: V) -> V {
        let m = &self.m;
        [m[0] * v[0] + m[1] * v[1] + m[2] * v[2], m[3] * v[0] + m[4] * v[1] + m[5] * v[2], m[6] * v[0] + m[7] * v[1] + m[8] * v[2]]
    }
    fn turn(&self, v: V) -> V {
        add(self.spin(v), self.at)
    }
    /// A point of the world, as the jet has it.
    fn back(&self, v: V) -> V {
        let (m, e) = (&self.m, sub(v, self.at));
        [m[0] * e[0] + m[3] * e[1] + m[6] * e[2], m[1] * e[0] + m[4] * e[1] + m[7] * e[2], m[2] * e[0] + m[5] * e[1] + m[8] * e[2]]
    }
}

// ---------------------------------------------------------------- facets and their order

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Skin,
    Belly,
    Nose,
    Wing,
    Lead,
    Flap,
    Fin,
    Mark,
    Canard,
    Glass,
    Metal,
    Dark,
    Fire,
}

#[derive(Clone, Debug)]
struct Facet {
    v: Vec<V>,
    part: Part,
    n: V,
    d: f64,
}

fn facet(v: Vec<V>, part: Part) -> Facet {
    // Newell's way: right for any flat polygon, and near enough for one that isn't quite.
    let mut n = [0.0; 3];
    for i in 0..v.len() {
        let (a, b) = (v[i], v[(i + 1) % v.len()]);
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    let n = unit(n);
    let d = dot(n, v[0]);
    Facet { v, part, n, d }
}

const EPS: f64 = 1e-4;

/// Which sides of `by` a facet has something on: in front, and behind.
fn sides(p: &Facet, by: &Facet) -> (bool, bool) {
    p.v.iter().fold((false, false), |(f, b), v| {
        let d = dot(by.n, *v) - by.d;
        (f || d > EPS, b || d < -EPS)
    })
}

struct Node {
    here: Vec<Facet>,
    front: Option<Box<Node>>,
    back: Option<Box<Node>>,
}

fn tree(list: Vec<Facet>) -> Option<Box<Node>> {
    if list.is_empty() {
        return None;
    }
    // The facet that cuts the fewest others, of a few tried.
    let tries = list.len().min(7);
    let best = (0..tries)
        .map(|k| k * list.len() / tries)
        .min_by_key(|&i| {
            let (mut cuts, mut lean) = (0i64, 0i64);
            for p in &list {
                match sides(p, &list[i]) {
                    (true, true) => cuts += 1,
                    (true, _) => lean += 1,
                    (_, true) => lean -= 1,
                    _ => {}
                }
            }
            cuts * 5 + lean.abs()
        })
        .unwrap_or(0);
    let by = list[best].clone();
    let (mut here, mut front, mut back) = (vec![by.clone()], Vec::new(), Vec::new());
    for (i, p) in list.into_iter().enumerate() {
        if i == best {
            continue;
        }
        match sides(&p, &by) {
            (false, false) => here.push(p),
            (true, false) => front.push(p),
            (false, true) => back.push(p),
            _ => {
                let (mut f, mut b) = (Vec::new(), Vec::new());
                for i in 0..p.v.len() {
                    let (a, c) = (p.v[i], p.v[(i + 1) % p.v.len()]);
                    let (da, dc) = (dot(by.n, a) - by.d, dot(by.n, c) - by.d);
                    if da >= -EPS {
                        f.push(a);
                    }
                    if da <= EPS {
                        b.push(a);
                    }
                    if (da > EPS && dc < -EPS) || (da < -EPS && dc > EPS) {
                        let m = lerp3(a, c, da / (da - dc));
                        f.push(m);
                        b.push(m);
                    }
                }
                for (v, to) in [(f, &mut front), (b, &mut back)] {
                    if v.len() > 2 {
                        to.push(Facet { v, ..p.clone() });
                    }
                }
            }
        }
    }
    Some(Box::new(Node { here, front: tree(front), back: tree(back) }))
}

/// Calls `f` with every facet, farthest first, as seen from `eye`.
fn walk(node: &Option<Box<Node>>, eye: V, f: &mut impl FnMut(&Facet)) {
    let Some(n) = node else { return };
    let ahead = dot(n.here[0].n, eye) - n.here[0].d > 0.0;
    walk(if ahead { &n.back } else { &n.front }, eye, f);
    n.here.iter().for_each(&mut *f);
    walk(if ahead { &n.front } else { &n.back }, eye, f);
}

// ---------------------------------------------------------------- the model

const SIDES: usize = 12;

/// A ring round the body at x: how wide, how far up and down, and how square.
fn ring(x: f64, zc: f64, w: f64, up: f64, down: f64, sq: f64) -> Vec<V> {
    let p = |v: f64| v.signum() * v.abs().powf(2.0 / sq);
    (0..SIDES)
        .map(|i| {
            let (s, c) = ((i as f64 + 0.5) / SIDES as f64 * std::f64::consts::TAU).sin_cos();
            [x, p(c) * w, zc + p(s) * if s > 0.0 { up } else { down }]
        })
        .collect()
}

fn loft(rings: &[Vec<V>], part: impl Fn(usize, usize) -> Part, cap: Option<Part>, out: &mut Vec<Facet>) {
    for (i, two) in rings.windows(2).enumerate() {
        let (a, b) = (&two[0], &two[1]);
        let n = a.len().max(b.len());
        for k in 0..n {
            let l = (k + 1) % n;
            let at = |r: &Vec<V>, q: usize| r[if r.len() == 1 { 0 } else { q }];
            let (p, q, r, s) = (at(a, k), at(a, l), at(b, l), at(b, k));
            let m = part(i, k);
            if b.len() > 1 {
                out.push(facet(vec![p, r, s], m));
            }
            if a.len() > 1 {
                out.push(facet(vec![p, q, r], m));
            }
        }
    }
    if let Some(cap) = cap {
        out.push(facet(rings[rings.len() - 1].clone(), cap));
    }
}

struct Blade {
    root: [V; 2],
    tip: [V; 2],
    thick: [f64; 2],
    flap: f64,
    /// The skin, its front edge, the flap, the tip.
    parts: [Part; 4],
}

/// A thin wedge between root and tip, thickest a little over a third of the way back.
fn wing(w: Blade, out: &mut Vec<Facet>) {
    let ([rl, rt], [tl, tt], [tr, tp], flap) = (w.root, w.tip, w.thick, w.flap);
    let [skin, lead, flaps, tip] = w.parts;
    let line = |a: V, b: V, t: f64, h: f64| add(lerp3(a, b, t), [0.0, 0.0, h]);
    let flip = rl[1] > tl[1];
    let mut put = |mut v: Vec<V>, over: bool, m: Part| {
        if over {
            v.reverse();
        }
        out.push(facet(v, m));
    };
    for s in [1.0, -1.0] {
        let (rm, tm) = (line(rl, rt, 0.38, s * tr / 2.0), line(tl, tt, 0.38, s * tp / 2.0));
        let over = flip != (s < 0.0);
        put(vec![rl, rm, tm, tl], over, lead);
        if flap > 0.0 {
            let (rf, tf) = (line(rl, rt, 1.0 - flap, s * tr * flap / 1.3), line(tl, tt, 1.0 - flap, s * tp * flap / 1.3));
            put(vec![rm, rf, tf, tm], over, skin);
            put(vec![rf, rt, tt, tf], over, flaps);
        } else {
            put(vec![rm, rt, tt, tm], over, skin);
        }
    }
    put(vec![tl, line(tl, tt, 0.38, tp / 2.0), tt, line(tl, tt, 0.38, -tp / 2.0)], flip, tip);
}

fn block(x: [f64; 2], y: [f64; 2], z: [f64; 2], part: Part, out: &mut Vec<Facet>) {
    let ([x0, x1], [y0, y1], [z0, z1]) = (x, y, z);
    for v in [
        [[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]],
        [[x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1]],
        [[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]],
        [[x0, y0, z1], [x0, y0, z0], [x1, y0, z0], [x1, y0, z1]],
        [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
        [[x0, y1, z0], [x1, y1, z0], [x1, y0, z0], [x0, y0, z0]],
    ] {
        out.push(facet(v.to_vec(), part));
    }
}

/// The whole jet, its small front wings (the canard) turned by `canard`.
fn model(canard: f64) -> Option<Box<Node>> {
    use Part::*;
    let mut all = Vec::new();
    let body = [
        vec![[5.75, 0.0, -0.1]],
        ring(5.0, -0.09, 0.13, 0.12, 0.12, 2.3),
        ring(4.0, -0.05, 0.29, 0.27, 0.25, 2.3),
        ring(2.9, 0.0, 0.42, 0.42, 0.35, 2.3),
        ring(1.7, 0.0, 0.55, 0.5, 0.43, 2.7),
        ring(0.2, 0.0, 0.7, 0.53, 0.46, 3.1),
        ring(-1.7, 0.0, 0.72, 0.52, 0.45, 3.0),
        ring(-3.3, 0.02, 0.6, 0.49, 0.42, 2.5),
        ring(-4.45, 0.04, 0.45, 0.42, 0.38, 2.1),
    ];
    loft(&body, |i, k| if i == 0 { Nose } else if k >= SIDES / 2 { Belly } else { Skin }, None, &mut all);

    // The air intakes, either side.
    for right in [false, true] {
        let y = if right { [-0.86, -0.42] } else { [0.42, 0.86] };
        let b = if right { [y[0] * 0.86, y[1]] } else { [y[0], y[1] * 0.86] };
        let front = [[1.62, y[0], -0.36], [1.62, y[1], -0.36], [1.32, y[1], 0.2], [1.32, y[0], 0.2]];
        let back = [[-1.5, b[0], -0.36], [-1.5, b[1], -0.36], [-1.5, b[1], 0.2], [-1.5, b[0], 0.2]];
        all.push(facet(front.to_vec(), Dark));
        for i in 0..4 {
            let (j, m) = ((i + 1) % 4, if i == 0 { Belly } else { Skin });
            all.push(facet(vec![front[j], front[i], back[i]], m));
            all.push(facet(vec![front[j], back[i], back[j]], m));
        }
    }

    // The cockpit.
    let dome = |x: f64, w: f64, z: f64, h: f64| vec![[x, w, z], [x, w * 0.72, z + h * 0.72], [x, 0.0, z + h], [x, -w * 0.72, z + h * 0.72], [x, -w, z]];
    let hoops = [vec![[4.05, 0.0, 0.17]], dome(3.45, 0.2, 0.26, 0.24), dome(2.75, 0.27, 0.32, 0.4), dome(2.0, 0.25, 0.4, 0.33), vec![[1.1, 0.0, 0.5]]];
    for two in hoops.windows(2) {
        let (a, b) = (&two[0], &two[1]);
        for k in 0..4 {
            let at = |r: &Vec<V>, q: usize| r[if r.len() == 1 { 0 } else { q }];
            if a.len() > 1 {
                all.push(facet(vec![a[k], a[k + 1], at(b, k + 1)], Glass));
            }
            if b.len() > 1 {
                all.push(facet(vec![at(a, k), b[k + 1], b[k]], Glass));
            }
        }
    }

    // The engine.
    loft(&[ring(-4.3, 0.04, 0.4, 0.38, 0.35, 2.0), ring(-4.95, 0.04, 0.42, 0.42, 0.38, 2.0), ring(-5.35, 0.04, 0.33, 0.33, 0.3, 2.0)], |_, _| Metal, None, &mut all);
    loft(&[ring(-5.35, 0.04, 0.28, 0.28, 0.25, 2.0), ring(-4.9, 0.04, 0.2, 0.2, 0.18, 2.0)], |_, _| Dark, Some(Fire), &mut all);

    for s in [1.0, -1.0] {
        let y = |v: f64| v * s;
        wing(Blade { root: [[0.9, y(0.62), -0.12], [-3.75, y(0.62), -0.12]], tip: [[-2.75, y(3.75), -0.2], [-3.7, y(3.75), -0.2]], thick: [0.17, 0.05], flap: 0.16, parts: [Part::Wing, Lead, Flap, Lead] }, &mut all);
        block([-3.95, -1.95], if s > 0.0 { [3.72, 3.8] } else { [-3.8, -3.72] }, [-0.24, -0.16], Dark, &mut all);
        let mut small = Vec::new();
        wing(Blade { root: [[2.75, y(0.4), 0.2], [1.5, y(0.46), 0.2]], tip: [[1.45, y(1.92), 0.34], [1.0, y(1.92), 0.34]], thick: [0.11, 0.03], flap: 0.0, parts: [Canard; 4] }, &mut small);
        // It turns about a line across the jet.
        let (sn, cs) = canard.sin_cos();
        all.extend(small.into_iter().map(|p| {
            let turned = p.v.iter().map(|q| {
                let (x, z) = (q[0] - 2.0, q[2] - 0.22);
                [2.0 + x * cs - z * sn, q[1], 0.22 + x * sn + z * cs]
            });
            facet(turned.collect(), p.part)
        }));
    }

    // The fin.
    let mix = |a: [f64; 2], b: [f64; 2], t: f64| [lerp(a[0], b[0], t), lerp(a[1], b[1], t)];
    let cut = |t: f64| (mix([-1.9, 0.42], [-3.95, 2.15], t), mix([-4.2, 0.4], [-4.55, 2.15], t));
    for (t0, t1, part) in [(0.0, 0.74, Fin), (0.74, 1.0, Mark)] {
        let ((a, b), (c, d)) = (cut(t0), cut(t1));
        for s in [1.0, -1.0] {
            let thick = |p: [f64; 2], q: [f64; 2], t: f64| {
                let m = mix(p, q, 0.4);
                [m[0], s * lerp(0.07, 0.025, t), m[1]]
            };
            let flat = |p: [f64; 2]| [p[0], 0.0, p[1]];
            let (m0, m1) = (thick(a, b, t0), thick(c, d, t1));
            for mut v in [vec![flat(a), m0, m1, flat(c)], vec![m0, flat(b), flat(d), m1]] {
                if s > 0.0 {
                    v.reverse();
                }
                all.push(facet(v, part));
            }
        }
    }
    tree(all)
}

// ---------------------------------------------------------------- paint

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Look {
    /// For light pages.
    #[default]
    Day,
    /// For dark ones.
    Night,
}

/// A part's colour in the shade, and in the light.
fn paint(look: Look, part: Part) -> (u32, u32) {
    use Part::*;
    match look {
        Look::Night => match part {
            Skin | Fin => (0x4b4d59, 0xffffff),
            Belly => (0x2e2f38, 0xc9ccd6),
            Nose => (0x3a3b46, 0xe6e8ee),
            Wing => (0x43454f, 0xf1f2f6),
            Lead => (0x565863, 0xffffff),
            Flap => (0x3a3c46, 0xd3d6df),
            Mark => (0x0062c4, 0x1f95ff),
            Canard => (0x0059b3, 0x1f95ff),
            Glass => (0x0b1626, 0x3d6fa3),
            Metal => (0x2a2b33, 0x7d808c),
            Dark => (0x0a0a0e, 0x1c1c24),
            Fire => (0x4aa6ff, 0x9ccfff),
        },
        Look::Day => match part {
            Skin | Fin => (0x202129, 0x5a5c69),
            Belly => (0x15161c, 0x3c3d48),
            Nose => (0x15161c, 0x484a56),
            Wing => (0x1c1d25, 0x50525e),
            Lead => (0x262731, 0x666876),
            Flap => (0x15161c, 0x3f414c),
            Mark | Canard => (0x0062c4, 0x1f95ff),
            Glass => (0x3d6fa3, 0xa9d3fb),
            Metal => (0x3a3b46, 0x8a8d99),
            Dark => (0x050507, 0x15161c),
            Fire => (0x0088fe, 0x4aa6ff),
        },
    }
}

fn rgb(h: u32) -> V {
    [16, 8, 0].map(|s| ((h >> s) & 255) as f64 / 255.0)
}

/// A flat shape: its corners are `points[start..start + len]` of the [`Picture`].
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub start: usize,
    pub len: usize,
    /// Red, green, blue and how clear it is, from 0 to 1.
    pub color: [f64; 4],
}

/// What to draw, first to last.
#[derive(Default)]
pub struct Picture {
    pub points: Vec<[f64; 2]>,
    pub shapes: Vec<Shape>,
}

impl Picture {
    pub fn corners(&self, s: &Shape) -> &[[f64; 2]] {
        &self.points[s.start..s.start + s.len]
    }

    fn put(&mut self, points: impl IntoIterator<Item = [f64; 2]>, color: [f64; 4], solid: bool) {
        let start = self.points.len();
        self.points.extend(points);
        if solid {
            grow(&mut self.points[start..], OVERLAP);
        }
        self.shapes.push(Shape { start, len: self.points.len() - start, color });
    }

    /// The least room it all fits in: left, top, right, bottom.
    pub fn bounds(&self) -> Option<[f64; 4]> {
        self.points.iter().fold(None, |b, p| {
            let b = b.unwrap_or([p[0], p[1], p[0], p[1]]);
            Some([b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
        })
    }
}

/// How far the parts of a solid thing go under one another, in pixels: what's
/// behind would show in a hairline where two only just meet.
const OVERLAP: f64 = 0.35;

/// Moves the sides of a flat shape without dents outward by `by`.
fn grow(shape: &mut [[f64; 2]], by: f64) {
    let n = shape.len();
    let area: f64 = (0..n).map(|i| (shape[i], shape[(i + 1) % n])).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum();
    // The way out from each side, whichever way round they come.
    let out = |a: [f64; 2], b: [f64; 2]| {
        let (x, y) = (b[1] - a[1], a[0] - b[0]);
        let l = x.hypot(y) * area.signum();
        if l.abs() < 1e-6 { None } else { Some([x / l, y / l]) }
    };
    let (first, mut before) = (shape[0], shape[n - 1]);
    for i in 0..n {
        let (here, next) = (shape[i], if i + 1 < n { shape[i + 1] } else { first });
        let (Some(p), Some(q)) = (out(before, here).or(out(here, next)), out(here, next).or(out(before, here))) else { continue };
        // Where the two moved sides meet; a sharp corner doesn't run away with it.
        let (x, y) = (p[0] + q[0], p[1] + q[1]);
        let far = (by * 2.0 / (x * x + y * y).max(0.25)).min(by * 3.0);
        shape[i] = [here[0] + x * far, here[1] + y * far];
        before = here;
    }
}

// ---------------------------------------------------------------- the eye

/// How far the eye is from the middle of where the jet flies.
const AWAY: f64 = 26.0;
/// How long the jet is, near enough.
const LONG: f64 = 11.1;
/// And how much it can take at the edge of the page, where it's seen from the side.
const REACH: f64 = 11.0;
const NEAR: f64 = 1.0;

/// The eye looks along y, from -y, with x to the right: straight at the point (x, y) on screen.
struct Eye {
    x: f64,
    y: f64,
    k: f64,
}

impl Eye {
    fn at(&self) -> V {
        [0.0, -AWAY, 0.0]
    }
    /// Where a point shows, and how far away it is.
    fn see(&self, v: V) -> ([f64; 2], f64) {
        let far = (v[1] + AWAY).max(NEAR);
        ([self.x + v[0] * self.k / far, self.y - v[2] * self.k / far], far)
    }
    /// The point that shows there, that far away.
    fn find(&self, x: f64, y: f64, far: f64) -> V {
        [(x - self.x) * far / self.k, far - AWAY, (self.y - y) * far / self.k]
    }
}

// ---------------------------------------------------------------- how it flies

/// Chance: a different number each time, from 0 to 1.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Thrown now: nobody knows how they'll fall.
    pub fn now() -> Self {
        Self(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64))
    }

    pub fn roll(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn between(&mut self, least: f64, most: f64) -> f64 {
        lerp(least, most, self.roll())
    }
}

/// How long the flight takes when you search.
const DASH: f64 = 0.40;
/// The most that's left of any other when you do.
const HURRY: f64 = 0.24;

/// From one place out of sight to another.
#[derive(Clone, Copy, Debug)]
struct Flight {
    /// Where it shows at the ends, and how far away it is there.
    from: V,
    to: V,
    /// How far its way bends to the side in the middle.
    bow: f64,
    /// How it's banked at the ends, and whether it rolls over once on the way.
    bank: [f64; 2],
    over: bool,
    secs: f64,
    t: f64,
    /// How much faster than planned it goes.
    rate: f64,
}

impl Flight {
    /// How long what it leaves behind shows after it's gone.
    fn linger(&self) -> f64 {
        (self.secs * 0.3).min(0.4)
    }
}

#[derive(Default)]
pub struct Show {
    node: Option<Box<Node>>,
    look: Look,
    /// How much room there is.
    room: (f64, f64),
    flight: Option<Flight>,
}

impl Show {
    pub fn set_look(&mut self, look: Look) {
        self.look = look;
    }

    pub fn is_flying(&self) -> bool {
        self.flight.is_some()
    }

    /// Gone, at once.
    pub fn end(&mut self) {
        self.flight = None;
    }

    fn start(&mut self, room: (f64, f64)) {
        if self.node.is_none() {
            self.node = model(0.0);
        }
        self.room = (room.0.max(1.0), room.1.max(1.0));
    }

    /// Past it goes, in from anywhere around the page and out at the other side, as the dice fall.
    pub fn pass(&mut self, room: (f64, f64), dice: &mut Dice) {
        if self.is_flying() {
            return;
        }
        self.start(room);
        let (w, h) = self.room;
        // It goes through some point of the page, to one side or the other, level or climbing or diving.
        let (x, y) = (w * dice.between(0.15, 0.85), h * dice.between(0.15, 0.85));
        let way = if dice.roll() < 0.5 { -1.0 } else { 1.0 };
        let slope = dice.between(-0.95, 0.95);
        let (dx, dy) = (way * slope.cos(), slope.sin());
        let k = self.eye().k;
        let end = |out: f64, far: f64| {
            let clear = REACH * k / far;
            let until = |at: f64, by: f64, room: f64| if by.abs() < 1e-9 { f64::MAX } else if by > 0.0 { (room + clear - at) / by } else { (-clear - at) / by };
            let s = until(x, out * dx, w).min(until(y, out * dy, h));
            [x + out * dx * s, y + out * dy * s, far]
        };
        let (from, to) = (end(-1.0, dice.between(17.0, 40.0)), end(1.0, dice.between(17.0, 40.0)));
        let bank = dice.between(0.35, 0.95);
        self.flight = Some(Flight {
            from,
            to,
            bow: dice.between(-0.12, 0.12) * h,
            bank: [bank, bank + dice.between(-0.35, 0.45)],
            over: dice.roll() < 0.25,
            secs: dice.between(1.25, 1.9),
            t: 0.0,
            rate: 1.0,
        });
    }

    /// Something was asked for: straight across, near and fast. One that's on its way gets out of the way.
    pub fn dash(&mut self, room: (f64, f64)) {
        if let Some(f) = &mut self.flight {
            f.rate = f.rate.max((f.secs - f.t) / HURRY);
            return;
        }
        self.start(room);
        let (w, h) = self.room;
        let k = self.eye().k;
        let clear = |far: f64| LONG / 1.5 * k / far;
        self.flight = Some(Flight {
            from: [-clear(18.0), h * 0.56, 18.0],
            to: [w + clear(15.0), h * 0.30, 15.0],
            bow: h * 0.03,
            bank: [0.55, 1.0],
            over: false,
            secs: DASH,
            t: 0.0,
            rate: 1.0,
        });
    }

    /// Goes on by `dt` seconds. False once there's nothing left to see.
    pub fn step(&mut self, dt: f64) -> bool {
        let Some(f) = &mut self.flight else { return false };
        f.t += dt.clamp(0.0, 0.1) * f.rate;
        if f.t >= f.secs + f.linger() * f.rate {
            self.flight = None;
        }
        self.is_flying()
    }

    /// Where it is `t` seconds after it set out.
    fn pose(&self, f: &Flight, t: f64) -> Pose {
        let eye = self.eye();
        let (dx, dy) = (f.to[0] - f.from[0], f.to[1] - f.from[1]);
        let l = dx.hypot(dy).max(1.0);
        let path = |u: f64| {
            let (p, side) = (lerp3(f.from, f.to, u), f.bow * (std::f64::consts::PI * u.clamp(0.0, 1.0)).sin());
            eye.find(p[0] - dy / l * side, p[1] + dx / l * side, p[2])
        };
        let u = t / f.secs;
        let go = sub(path(u + 0.01), path(u));
        // Its back is to the eye, whichever way it goes.
        let bank = lerp(f.bank[0], f.bank[1], smooth(u)) + if f.over { std::f64::consts::TAU * smooth((u - 0.25) / 0.45) } else { 0.0 };
        Pose { roll: bank * dx.signum(), pitch: go[2].atan2(go[0].hypot(go[1])) + 0.04, yaw: go[1].atan2(go[0]), at: path(u) }
    }

    fn eye(&self) -> Eye {
        let (w, h) = self.room;
        Eye { x: w / 2.0, y: h / 2.0, k: (w * 0.15).clamp(120.0, 210.0) / LONG * AWAY }
    }

    /// Draws it as it is now into `out`.
    pub fn draw(&self, out: &mut Picture) {
        out.points.clear();
        out.shapes.clear();
        let Some(f) = &self.flight else { return };
        let eye = self.eye();
        self.wake(&eye, f, out);
        if f.t < f.secs {
            self.jet(&eye, &self.pose(f, f.t), f.t, out);
        }
    }

    fn jet(&self, eye: &Eye, pose: &Pose, t: f64, out: &mut Picture) {
        let p = pose.place();
        // What the engine leaves, right behind it.
        let flicker = 4.3 * (1.0 + 0.10 * (t * 31.0).sin() + 0.06 * (t * 53.0).sin());
        let (outer, inner) = if self.look == Look::Night { (0x0088fe, 0x9ccfff) } else { (0x4aa6ff, 0x0088fe) };
        for (long, wide, color) in [(1.0, 0.25, outer), (0.55, 0.13, inner)] {
            let line: Vec<(V, f64)> = (0..=8).map(|i| i as f64 / 8.0).map(|t| (p.turn([-5.2 - long * flicker * t, 0.0, 0.04]), wide * (1.0 - t).powf(0.75))).collect();
            ribbon(eye, &line, color, 1.0, out);
        }
        // The order is worked out where the parts are, so take the eye there.
        let from = p.back(eye.at());
        let light = unit([0.30, -0.45, 0.88]);
        walk(&self.node, from, &mut |f: &Facet| {
            if dot(f.n, from) - f.d <= 0.0 {
                return;
            }
            let lit = (0.42 + 0.62 * dot(p.spin(f.n), light)).clamp(0.0, 1.0);
            let (shade, full) = paint(self.look, f.part);
            let [r, g, b] = lerp3(rgb(shade), rgb(full), lit);
            out.put(f.v.iter().map(|v| eye.see(p.turn(*v)).0), [r, g, b, 1.0], true);
        });
    }

    /// Two lines from the wing tips and one from the engine, thinning out behind, along the way it came.
    fn wake(&self, eye: &Eye, f: &Flight, out: &mut Picture) {
        let clear = 1.0 - ((f.t - f.secs) / (f.linger() * f.rate)).clamp(0.0, 1.0);
        let color = if self.look == Look::Night { 0x0088fe } else { 0x4aa6ff };
        const N: usize = 26;
        for (part, wide, back, bright) in [([-3.9, 3.76, -0.2], 0.035, 0.40, 0.75), ([-3.9, -3.76, -0.2], 0.035, 0.40, 0.75), ([-5.3, 0.0, 0.04], 0.17, 0.32, 0.9)] {
            let line: Vec<(V, f64)> = (0..=N)
                .map(|i| i as f64 / N as f64)
                .map(|along| (f.t - along * back * f.secs, along))
                .take_while(|(t, _)| *t > 0.0)
                .map(|(t, along)| (self.pose(f, t).place().turn(part), wide * (1.0 - along).powf(0.8)))
                .collect();
            ribbon(eye, &line, color, clear * bright, out);
        }
    }
}

/// A flat ribbon along `line`, each point with half its width there.
fn ribbon(eye: &Eye, line: &[(V, f64)], color: u32, clear: f64, out: &mut Picture) {
    if line.len() < 2 || clear <= 0.0 {
        return;
    }
    let seen: Vec<([f64; 2], f64)> = line.iter().map(|(v, w)| { let (p, far) = eye.see(*v); (p, w * eye.k / far) }).collect();
    let (mut up, mut down) = (Vec::new(), Vec::new());
    for i in 0..seen.len() {
        let (a, b) = (seen[i.saturating_sub(1)].0, seen[(i + 1).min(seen.len() - 1)].0);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy).max(1e-6);
        let (p, w) = seen[i];
        up.push([p[0] - dy / l * w, p[1] + dx / l * w]);
        down.push([p[0] + dy / l * w, p[1] - dx / l * w]);
    }
    let [r, g, b] = rgb(color);
    out.put(up.into_iter().chain(down.into_iter().rev()), [r, g, b, clear], false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_grow_on_every_side_whichever_way_round() {
        for turned in [false, true] {
            let mut s = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
            if turned {
                s.reverse();
            }
            grow(&mut s, 0.5);
            if turned {
                s.reverse();
            }
            for (a, b) in s.iter().zip([[-0.5, -0.5], [10.5, -0.5], [10.5, 10.5], [-0.5, 10.5]]) {
                assert!((a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9, "{s:?}");
            }
        }
        // A needle doesn't run away.
        let mut s = [[0.0, 0.0], [100.0, 0.1], [0.0, 0.2]];
        grow(&mut s, 0.35);
        assert!(s[1][0] < 103.0, "{s:?}");
    }

    /// Everything of it that showed on the way, a sixtieth of a second at a time.
    fn frames(s: &mut Show) -> Vec<Option<[f64; 4]>> {
        let (mut all, mut p) = (Vec::new(), Picture::default());
        while s.step(1.0 / 60.0) {
            s.draw(&mut p);
            all.push(p.bounds());
        }
        s.draw(&mut p);
        assert!(p.shapes.is_empty());
        all
    }

    const ROOM: (f64, f64) = (1060.0, 844.0);

    /// Whether all of the jet itself is out of the page then.
    fn out_of_sight(s: &Show, f: &Flight, t: f64) -> bool {
        let (eye, p) = (s.eye(), s.pose(f, t).place());
        let ends = [[6.0, 0.0, 0.0], [-5.35, 0.0, 0.0], [-3.9, 3.8, 0.0], [-3.9, -3.8, 0.0]].map(|v| eye.see(p.turn(v)).0);
        let all = |f: fn([f64; 2]) -> bool| ends.iter().all(|e| f(*e));
        all(|e| e[0] <= 0.0) || all(|e| e[0] >= ROOM.0) || all(|e| e[1] <= 0.0) || all(|e| e[1] >= ROOM.1)
    }

    #[test]
    fn passes_come_from_anywhere_and_go_all_the_way() {
        // In from the left, the right, the top and the bottom.
        let mut from = [0; 4];
        let mut ways = std::collections::HashSet::new();
        for seed in 0..300 {
            let mut s = Show::default();
            s.pass(ROOM, &mut Dice::new(seed));
            let f = s.flight.unwrap();
            assert!(out_of_sight(&s, &f, 0.0) && out_of_sight(&s, &f, f.secs), "{seed}: {f:?}");
            let [x, y, _] = f.from;
            from[if x < 0.0 && (0.0..ROOM.1).contains(&y) { 0 } else if x > ROOM.0 && (0.0..ROOM.1).contains(&y) { 1 } else if y < 0.0 { 2 } else { 3 }] += 1;
            ways.insert((x as i64 / 50, y as i64 / 50));
            // No frame leaps ahead of the others.
            let at = |t: f64| s.eye().see(s.pose(&f, t).at).0;
            let mut seen = 0;
            for i in 0..(f.secs * 60.0) as usize {
                let (a, b) = (at(i as f64 / 60.0), at((i + 1) as f64 / 60.0));
                assert!((b[0] - a[0]).hypot(b[1] - a[1]) < 40.0, "{seed}");
                seen += ((0.0..ROOM.0).contains(&a[0]) && (0.0..ROOM.1).contains(&a[1])) as usize;
            }
            assert!(seen > 20, "{seed}: {seen}");
        }
        assert!(from.iter().all(|n| *n > 15), "{from:?}");
        assert!(ways.len() > 60, "{}", ways.len());
        let mut s = Show::default();
        s.pass(ROOM, &mut Dice::new(1));
        assert!((75..145).contains(&frames(&mut s).len()));
    }

    #[test]
    fn a_search_is_over_in_a_flash() {
        for room in [ROOM, (2500.0, 1300.0), (344.0, 700.0)] {
            let mut s = Show::default();
            s.dash(room);
            let f = s.flight.unwrap();
            let eye = s.eye();
            let nose = eye.see(s.pose(&f, 0.0).place().turn([6.0, 0.0, 0.0])).0[0];
            let tail = eye.see(s.pose(&f, f.secs).place().turn([-5.35, 0.0, 0.0])).0[0];
            assert!(nose <= 0.0 && tail >= room.0, "{nose} {tail}");
            let n = frames(&mut s).len();
            assert!((25..33).contains(&n), "{n}");
        }
        // One that's passing by already hurries off, and there's no second.
        let mut s = Show::default();
        s.pass(ROOM, &mut Dice::new(5));
        (0..12).for_each(|_| assert!(s.step(1.0 / 60.0)));
        s.dash(ROOM);
        s.dash(ROOM);
        let n = frames(&mut s).len();
        assert!((12..42).contains(&n), "{n}");
    }

    #[test]
    fn dice_fall_evenly() {
        let mut d = Dice::new(9);
        let mut n = [0; 10];
        (0..10000).for_each(|_| n[(d.roll() * 10.0) as usize] += 1);
        assert!(n.iter().all(|n| (850..1150).contains(n)), "{n:?}");
    }
}
