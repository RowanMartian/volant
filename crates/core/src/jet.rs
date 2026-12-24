//! Volant's jet: the 3D model from the website, how it hangs over the new tab
//! page, and how it flies off when you search. This works out what to draw, a
//! list of flat shapes a frame; each system's window only has to fill them in.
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

    fn toward(&self, to: &Pose, t: f64) -> Pose {
        Pose { roll: lerp(self.roll, to.roll, t), pitch: lerp(self.pitch, to.pitch, t), yaw: lerp(self.yaw, to.yaw, t), at: lerp3(self.at, to.at, t) }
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

/// How far the eye is from where the jet hangs.
const AWAY: f64 = 26.0;
/// How long the jet is, near enough.
const LONG: f64 = 11.1;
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
}

// ---------------------------------------------------------------- how it moves

/// Where the jet hangs: the middle of its place, and how long it is there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Perch {
    pub x: f64,
    pub y: f64,
    pub long: f64,
}

/// How long it hangs there moving after the last sign of anyone.
const AWAKE: f64 = 40.0;
/// How long the way off the screen takes, and how long what's left behind shows after.
const FLIGHT: f64 = 1.05;
const PASS: f64 = 1.05;
const LINGER: f64 = 0.4;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Doing {
    /// Not there.
    Nothing,
    Hanging,
    /// Fading from its place.
    Leaving,
    /// Off, from its place, for this long.
    Off(f64),
    /// By, from one side to the other, for this long.
    By(f64),
}

pub struct Show {
    node: Option<Box<Node>>,
    /// How far the canard is turned in the model as it is, and how far it's meant to be.
    built: f64,
    canard: f64,
    turning: f64,
    look: Look,
    /// The person would rather nothing moved: it hangs still, and doesn't fly.
    calm: bool,
    perch: Perch,
    /// How much room there is, for a flight.
    room: (f64, f64),
    doing: Doing,
    time: f64,
    /// How there it is, how much it's moving, and for how long yet.
    here: f64,
    alive: f64,
    left: f64,
    /// Which way the pointer is, and how far it has leaned that way.
    pointer: (f64, f64),
    lean: (f64, f64),
}

impl Default for Show {
    fn default() -> Self {
        let perch = Perch { x: 0.0, y: 0.0, long: 180.0 };
        Self { node: None, built: 0.0, canard: 0.0, turning: 0.0, look: Look::Day, calm: false, perch, room: (0.0, 0.0), doing: Doing::Nothing, time: 0.0, here: 0.0, alive: 0.0, left: 0.0, pointer: (0.0, 0.0), lean: (0.0, 0.0) }
    }
}

/// Always the same "random" numbers.
fn noise(n: usize) -> f64 {
    let x = (n as f64 * 127.1 + 311.7).sin() * 43758.5453;
    x - x.floor()
}

impl Show {
    pub fn set_look(&mut self, look: Look) {
        self.look = look;
    }

    pub fn set_calm(&mut self, calm: bool) {
        self.calm = calm;
        if calm {
            (self.left, self.alive, self.lean, self.canard, self.turning) = (0.0, 0.0, (0.0, 0.0), 0.0, 0.0);
        }
    }

    /// Hangs the jet there, or moves it there.
    pub fn hang(&mut self, perch: Perch) {
        self.perch = perch;
        if self.node.is_none() {
            self.node = model(0.0);
        }
        if !matches!(self.doing, Doing::Hanging) {
            self.doing = Doing::Hanging;
            self.here = if self.calm { 1.0 } else { 0.0 };
        }
        self.stir();
    }

    pub fn is_hanging(&self) -> bool {
        self.doing == Doing::Hanging
    }

    pub fn is_flying(&self) -> bool {
        matches!(self.doing, Doing::Off(_) | Doing::By(_))
    }

    /// Someone's there: it moves for a while.
    pub fn stir(&mut self) {
        if !self.calm {
            self.left = AWAKE;
        }
    }

    /// The pointer is there, from the jet's place. It leans that way a little.
    pub fn point(&mut self, x: f64, y: f64) {
        let reach = |v: f64| (v / 420.0).clamp(-1.0, 1.0);
        if self.calm {
            return;
        }
        let to = (reach(x - self.perch.x), reach(y - self.perch.y));
        if (to.0 - self.pointer.0).abs() + (to.1 - self.pointer.1).abs() > 0.01 {
            self.pointer = to;
            self.stir();
        }
    }

    /// Something was typed: the canard twitches.
    pub fn twitch(&mut self) {
        if self.calm {
            return;
        }
        self.turning += if self.canard > 0.0 { -2.6 } else { 2.6 };
        self.stir();
    }

    /// It fades from its place.
    pub fn leave(&mut self) {
        if self.is_hanging() {
            self.doing = Doing::Leaving;
        }
    }

    /// Gone, at once.
    pub fn end(&mut self) {
        self.doing = Doing::Nothing;
    }

    /// The same place, for someone whose corner is that far away.
    pub fn carry(&mut self, dx: f64, dy: f64) {
        self.perch.x += dx;
        self.perch.y += dy;
    }

    /// Its place is there.
    pub fn place(&mut self, x: f64, y: f64) {
        (self.perch.x, self.perch.y) = (x, y);
    }

    /// Off it goes, from its place, or by from the left if it wasn't in one. `room`: how wide and high the page is.
    pub fn fly(&mut self, room: (f64, f64)) {
        if self.is_flying() {
            return;
        }
        if self.calm {
            return self.leave();
        }
        if self.node.is_none() {
            self.node = model(0.0);
        }
        self.room = room;
        self.doing = if self.is_hanging() {
            Doing::Off(0.0)
        } else {
            self.perch = Perch { x: room.0 / 2.0, y: room.1 * 0.36, long: 170.0 };
            self.time = 0.0;
            self.alive = 0.0;
            self.here = 1.0;
            Doing::By(0.0)
        };
    }

    /// Goes on by `dt` seconds. False once nothing moves any more.
    pub fn step(&mut self, dt: f64) -> bool {
        let dt = dt.clamp(0.0, 0.1);
        let ease = |speed: f64| 1.0 - (-dt * speed).exp();
        self.left = (self.left - dt).max(0.0);
        match &mut self.doing {
            Doing::Nothing => return false,
            Doing::Hanging => {
                self.here = (self.here + dt / 0.7).min(1.0);
                let to = (self.left > 0.0) as u8 as f64;
                self.alive += (to - self.alive) * ease(1.4);
                if to == 0.0 && self.alive < 0.004 {
                    self.alive = 0.0;
                }
                let pull = ease(3.0);
                self.lean.0 += (self.pointer.0 - self.lean.0) * pull;
                self.lean.1 += (self.pointer.1 - self.lean.1) * pull;
            }
            Doing::Leaving => {
                self.here -= dt / 0.18;
                if self.here <= 0.0 {
                    self.doing = Doing::Nothing;
                    return false;
                }
            }
            Doing::Off(t) | Doing::By(t) => *t += dt,
        }
        if matches!(self.doing, Doing::Off(t) if t > FLIGHT + LINGER) || matches!(self.doing, Doing::By(t) if t > PASS + LINGER) {
            self.doing = Doing::Nothing;
            return false;
        }
        // Slower and slower as it comes to rest, so it never stops short.
        self.time += dt * if self.is_hanging() { self.alive } else { 1.0 };
        // A spring holds the canard level.
        self.turning += (-self.canard * 150.0 - self.turning * 11.0) * dt;
        self.canard = (self.canard + self.turning * dt).clamp(-0.4, 0.4);
        if (self.canard - self.built).abs() > 0.03 {
            self.built = self.canard;
            self.node = model(self.built);
        }
        self.is_flying() || self.doing == Doing::Leaving || self.here < 1.0 || self.alive > 0.0
    }

    /// How clear the whole picture is, from 0 to 1.
    pub fn opacity(&self) -> f64 {
        if self.is_flying() { 1.0 } else { smooth(self.here) }
    }

    /// The jet in its place, now.
    fn hanging(&self) -> Pose {
        let (t, a) = (self.time, 1.0);
        let come = 1.0 - (1.0 - self.here.clamp(0.0, 1.0)).powi(3);
        Pose {
            roll: 0.56 + a * 0.075 * (t * 0.83).sin() + 0.10 * self.lean.0 * a,
            pitch: 0.13 + a * 0.035 * (t * 0.67 + 1.9).sin() - 0.09 * self.lean.1 * a,
            yaw: -0.40 + a * 0.05 * (t * 0.47 + 0.8).sin() - 0.10 * self.lean.0 * a,
            at: [a * 0.12 * (t * 0.41).sin() - 3.5 * (1.0 - come), 0.0, a * 0.24 * (t * 1.07).sin() + 0.05],
        }
    }

    /// Where it is `t` seconds after it left its place.
    fn off(&self, t: f64) -> Pose {
        let from = self.hanging();
        if t <= 0.0 {
            return from;
        }
        let k = self.eye().k;
        // Far enough that the tail is out too, where it's that much nearer.
        let near = AWAY - 12.5;
        let right = (self.room.0 - self.perch.x).max(100.0) * near / k + 11.0;
        let path = |t: f64| {
            let u = ((t - 0.10) / (FLIGHT - 0.10)).max(0.0);
            let back = -0.75 * (std::f64::consts::PI * (t / 0.34).min(1.0)).sin();
            [from.at[0] + back + right * u.powf(2.3), from.at[1] - 12.5 * u.min(1.0).powi(2), from.at[2] + 6.4 * u.powf(2.6)]
        };
        let (at, soon) = (path(t), path(t + 0.01));
        let go = sub(soon, at);
        let u = (t / FLIGHT).min(1.2);
        let ahead = Pose {
            roll: from.roll + 0.62 * smooth(u * 1.25),
            pitch: go[2].atan2(go[0].hypot(go[1])),
            yaw: go[1].atan2(go[0].max(0.001)),
            at,
        };
        let turned = smooth((t - 0.12) / 0.5);
        let mut p = from.toward(&ahead, turned);
        p.roll = ahead.roll;
        // It sits back on its tail first.
        p.pitch += 0.16 * (std::f64::consts::PI * (t / 0.42).min(1.0)).sin();
        p.at = at;
        p
    }

    /// Where it is `t` seconds after it came into view on the left.
    fn by(&self, t: f64) -> Pose {
        let (k, u) = (self.eye().k, t / PASS);
        let near = |u: f64| -9.0 * (std::f64::consts::PI * u.clamp(0.0, 1.0)).sin();
        let half = self.room.0 / 2.0 * AWAY / k + 7.0;
        let path = |u: f64| [half * (2.0 * u - 1.0), near(u), 2.4 * u * u - 0.6];
        let go = sub(path(u + 0.01), path(u));
        Pose { roll: 0.55 + 0.5 * smooth(u), pitch: go[2].atan2(go[0].hypot(go[1])) + 0.05, yaw: go[1].atan2(go[0]), at: path(u) }
    }

    fn eye(&self) -> Eye {
        Eye { x: self.perch.x, y: self.perch.y, k: self.perch.long / LONG * AWAY }
    }

    /// Draws it as it is now into `out`.
    pub fn draw(&self, out: &mut Picture) {
        out.points.clear();
        out.shapes.clear();
        let eye = self.eye();
        match self.doing {
            Doing::Nothing => {}
            Doing::Hanging | Doing::Leaving => {
                self.air(&eye, 1.0, out);
                self.jet(&eye, &self.hanging(), 0.9, out);
            }
            Doing::Off(t) => {
                self.wake(&eye, t, FLIGHT, |t| self.off(t), out);
                if t < 0.35 {
                    self.air(&eye, 1.0 - t / 0.35, out);
                }
                if t < FLIGHT {
                    self.jet(&eye, &self.off(t), 0.9 + 3.4 * smooth(t / 0.4), out);
                }
            }
            Doing::By(t) => {
                self.wake(&eye, t, PASS, |t| self.by(t), out);
                if t < PASS {
                    self.jet(&eye, &self.by(t), 4.3, out);
                }
            }
        }
    }

    fn jet(&self, eye: &Eye, pose: &Pose, burn: f64, out: &mut Picture) {
        let p = pose.place();
        // What the engine leaves, right behind it: longer and brighter as it's lit.
        let flicker = 1.0 + 0.10 * (self.time * 31.0).sin() + 0.06 * (self.time * 53.0).sin();
        let (outer, inner) = if self.look == Look::Night { (0x0088fe, 0x9ccfff) } else { (0x4aa6ff, 0x0088fe) };
        for (long, wide, color) in [(burn, 0.25, outer), (burn * 0.55, 0.13, inner)] {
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
    fn wake(&self, eye: &Eye, t: f64, whole: f64, at: impl Fn(f64) -> Pose, out: &mut Picture) {
        let clear = 1.0 - ((t - whole) / LINGER).clamp(0.0, 1.0);
        let color = if self.look == Look::Night { 0x0088fe } else { 0x4aa6ff };
        const N: usize = 26;
        for (part, wide, back, clear) in [([-3.9, 3.76, -0.2], 0.035, 0.42, 0.75), ([-3.9, -3.76, -0.2], 0.035, 0.42, 0.75), ([-5.3, 0.0, 0.04], 0.17, 0.34, 0.9)].map(|(p, w, b, c)| (p, w, b, c * clear)) {
            let line: Vec<(V, f64)> = (0..=N)
                .map(|i| i as f64 / N as f64)
                .map(|f| (t - f * back, f))
                .take_while(|(t, _)| *t > 0.0)
                .map(|(t, f)| (at(t).place().turn(part), wide * (1.0 - f).powf(0.8) * smooth(t / 0.3)))
                .collect();
            ribbon(eye, &line, color, clear, out);
        }
    }

    /// A few streaks of air going by.
    fn air(&self, eye: &Eye, clear: f64, out: &mut Picture) {
        let color = if self.look == Look::Night { 0x5c5d68 } else { 0xb9bac2 };
        let half = LONG * 1.05;
        for i in 0..7 {
            let [a, b, c, d] = [0, 500, 900, 1400].map(|k| noise(i + k + 3));
            let (y, z) = (lerp(-4.0, 9.0, a), lerp(-2.7, 2.9, (i as f64 + b) / 7.0));
            let speed = 4.5 + 5.0 * d;
            let x = half - (c * half * 2.0 + self.time * speed) % (half * 2.0);
            // None pops in or out: they thin towards the ends of the way.
            let edge = smooth((half - x.abs()) / (half * 0.45)) * self.alive;
            if edge < 0.02 {
                continue;
            }
            let long = (2.2 + 2.6 * d) * edge;
            let w = 0.03 * edge;
            ribbon(eye, &[([x, y, z], w), ([x - long * 0.5, y, z], w * 0.75), ([x - long, y, z], w * 0.1)], color, clear * 0.8, out);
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

    fn hanging() -> Show {
        let mut s = Show::default();
        s.hang(Perch { x: 500.0, y: 160.0, long: 190.0 });
        s
    }

    fn run(s: &mut Show, secs: f64) -> bool {
        (0..(secs * 60.0) as usize).fold(true, |_, _| s.step(1.0 / 60.0))
    }

    #[test]
    fn hangs_in_its_place_and_comes_to_rest() {
        let mut s = hanging();
        let mut p = Picture::default();
        for _ in 0..600 {
            assert!(s.step(1.0 / 30.0));
            s.draw(&mut p);
            assert!(p.shapes.len() > 100);
            let b = p.bounds().unwrap();
            assert!(b[0] > 500.0 - 230.0 && b[2] < 500.0 + 230.0 && b[1] > 160.0 - 85.0 && b[3] < 160.0 + 85.0, "{b:?}");
        }
        // It keeps to a place a good deal wider than high.
        let mut most = [0.0f64; 2];
        for i in 0..4000 {
            s.point(500.0 + 600.0 * noise(i / 90) - 300.0, 160.0 + 900.0 * noise(i / 70 + 50) - 300.0);
            s.step(1.0 / 30.0);
            s.draw(&mut p);
            let b = p.bounds().unwrap();
            most = [most[0].max(160.0 - b[1]), most[1].max(b[3] - 160.0)];
        }
        assert!(most[0] < 45.0 && most[1] < 65.0, "{most:?}");
        // Nobody there: it stops, exactly.
        assert!(!run(&mut s, 45.0));
        s.draw(&mut p);
        let before = p.points.clone();
        assert!(!s.step(0.1));
        s.draw(&mut p);
        assert_eq!(before, p.points);
        s.point(900.0, 700.0);
        assert!(s.step(0.1));
    }

    #[test]
    fn flies_off_without_a_jump_and_ends() {
        for perched in [true, false] {
            let mut s = if perched { hanging() } else { Show::default() };
            run(&mut s, 3.0);
            let mut p = Picture::default();
            let middle = |s: &Show| s.eye().see(match s.doing { Doing::Off(t) => s.off(t).at, Doing::By(t) => s.by(t).at, _ => s.hanging().at }).0;
            let mut was = perched.then(|| middle(&s));
            let mut speed = 0.0;
            s.fly((1000.0, 800.0));
            let mut frames = 0;
            while s.step(1.0 / 60.0) {
                frames += 1;
                s.draw(&mut p);
                let now = middle(&s);
                if let Some(was) = was {
                    let moved = f64::hypot(now[0] - was[0], now[1] - was[1]);
                    // It gathers speed: no frame leaps ahead of the one before.
                    let there = matches!(s.doing, Doing::Off(t) | Doing::By(t) if t < PASS);
                    assert!(!there || frames < 3 || moved < speed * 1.4 + 5.0, "{frames}: {speed} then {moved}");
                    speed = moved;
                }
                was = Some(now);
            }
            assert!((60..110).contains(&frames), "{frames}");
            // The jet was all the way out of the page before it went.
            assert!(!s.is_flying() && !s.is_hanging());
        }
    }

    #[test]
    fn is_out_of_the_page_at_the_end() {
        for (x, w) in [(500.0, 1000.0), (1250.0, 2500.0), (180.0, 360.0)] {
            let mut s = Show::default();
            s.hang(Perch { x, y: 160.0, long: 190.0 });
            run(&mut s, 2.0);
            s.fly((w, 900.0));
            let (eye, p) = (s.eye(), s.off(FLIGHT).place());
            for end in [[-5.35, 0.0, 0.0], [-3.9, 3.8, 0.0], [-3.9, -3.8, 0.0]] {
                assert!(eye.see(p.turn(end)).0[0] > w, "{x} {w}");
            }
        }
    }

    #[test]
    fn keeps_still_for_who_wants_that() {
        let mut s = Show::default();
        s.set_calm(true);
        s.hang(Perch { x: 500.0, y: 160.0, long: 190.0 });
        s.point(900.0, 700.0);
        s.twitch();
        assert!(!s.step(0.1) && s.opacity() == 1.0);
        s.fly((1000.0, 800.0));
        assert!(!s.is_flying());
    }

    #[test]
    fn typing_moves_the_canard_and_it_settles() {
        let mut s = hanging();
        run(&mut s, 1.0);
        s.twitch();
        run(&mut s, 0.1);
        assert!(s.canard.abs() > 0.05);
        run(&mut s, 2.0);
        assert!(s.canard.abs() < 0.01);
    }
}
