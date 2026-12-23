//! Computed styles: selector matching against the DOM, the cascade (user
//! agent sheet, author sheets, inline `style`, `!important`, specificity,
//! order), inheritance, and turning property values into numbers.

use crate::css::{self, AttrOp, Combinator, Compound, Decl, Env, Pseudo, PseudoElement, Rule};
use std::collections::HashMap;
use std::rc::Rc;
use volant_core::html::{Data, Dom, NodeId};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Color = Color { r: 0, g: 0, b: 0, a: 255 };
    pub const TRANSPARENT: Color = Color { r: 0, g: 0, b: 0, a: 0 };
    pub fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Len {
    Px(f32),
    /// Percent of the containing block's width.
    Pct(f32),
    /// `calc()` of px and %: px + pct% of the containing block.
    Mix(f32, f32),
    Auto,
}

/// A sizing keyword: min-content, max-content, fit-content or stretch.
fn sizing_kw(v: &str) -> Option<Sizing> {
    match v.trim_start_matches("-moz-").trim_start_matches("-webkit-") {
        "min-content" => Some(Sizing::Min),
        "max-content" => Some(Sizing::Max),
        "fit-content" => Some(Sizing::Fit),
        "stretch" | "fill-available" | "available" => Some(Sizing::Stretch),
        _ => None,
    }
}

/// A gap's (px, percent) parts.
fn gap_parts(l: Len) -> (f32, f32) {
    match l {
        Len::Px(v) => (v.max(0.0), 0.0),
        Len::Pct(p) => (0.0, p.max(0.0)),
        Len::Mix(px, p) => (px, p),
        Len::Auto => (0.0, 0.0),
    }
}

impl Len {
    pub fn resolve(self, of: f32) -> f32 {
        match self {
            Len::Px(v) => v,
            Len::Pct(p) => of * p / 100.0,
            Len::Mix(px, p) => px + of * p / 100.0,
            Len::Auto => 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Justify {
    Start,
    Center,
    End,
    Between,
    Around,
    Evenly,
}

/// `align-content`: how wrapped flex lines share the container's spare height.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignContent {
    /// `normal` and `stretch`.
    Stretch,
    Start,
    End,
    Center,
    Between,
    Around,
    Evenly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignItems {
    Stretch,
    Start,
    Center,
    End,
    /// First baselines line up (in a flex row; elsewhere, as start).
    Baseline,
    /// Last baselines line up, the items toward the end (in a flex row; elsewhere, as end).
    LastBaseline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Static,
    Relative,
    Absolute,
    Fixed,
    /// In the flow, but held at its `top` (or `bottom`) inset while its parent scrolls past.
    Sticky,
}

/// One grid track's size (`grid-template-columns` and the like).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Track {
    Len(Len),
    /// A share of the free space, at least as wide as what's in it (`1fr`).
    Fr(f32),
    /// `minmax(min, Nfr)`: a share of the free space, at least `min` px (`minmax(0, 1fr)`).
    FrMin(f32, f32),
    /// `auto`, `min-content`, `max-content`: as big as what's in it.
    Auto,
    /// `fit-content(limit)`: as big as what's in it, up to `limit` px.
    FitContent(f32),
    /// `repeat(auto-fill | auto-fit, size)`: as many as fit, at least `min` px each;
    /// `stretch` when they share the free space (`minmax(min, 1fr)`); `fit`
    /// (auto-fit) when empty ones fold away.
    AutoFill { min: f32, stretch: bool, fit: bool },
}

/// Where a grid item starts or ends on one axis (`grid-column-start` and the like).
#[derive(Debug, Clone, PartialEq, Default)]
pub enum GridLine {
    #[default]
    Auto,
    /// A line number, from 1 (negative ones count back from the last line).
    Line(i32),
    Span(u16),
    /// A named area's edge (`grid-area: main`, `grid-column: main-start`).
    Area(Rc<str>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Display {
    Block,
    Inline,
    /// An atomic inline box: laid out as a block, placed on a line like an image.
    InlineBlock,
    ListItem,
    None,
    Flex,
    Grid,
    Table,
    TableRowGroup,
    TableRow,
    TableCell,
    TableCaption,
    /// `table-column` and `table-column-group`: no boxes, but they size and paint columns.
    TableColumn,
    TableColumnGroup,
}

/// `border-style`, in the order collapsed table borders rank them (CSS 2 17.6.2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BorderStyle {
    None,
    Hidden,
    Inset,
    Groove,
    Outset,
    Ridge,
    Dotted,
    Dashed,
    Solid,
    Double,
}

impl BorderStyle {
    fn parse(v: &str) -> Option<BorderStyle> {
        Some(match v {
            "none" => BorderStyle::None,
            "hidden" => BorderStyle::Hidden,
            "inset" => BorderStyle::Inset,
            "groove" => BorderStyle::Groove,
            "outset" => BorderStyle::Outset,
            "ridge" => BorderStyle::Ridge,
            "dotted" => BorderStyle::Dotted,
            "dashed" => BorderStyle::Dashed,
            "solid" => BorderStyle::Solid,
            "double" => BorderStyle::Double,
            _ => return None,
        })
    }

    /// Whether a border in this style is drawn (and takes room).
    pub fn visible(self) -> bool {
        !matches!(self, BorderStyle::None | BorderStyle::Hidden)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Float {
    None,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clear {
    None,
    Left,
    Right,
    Both,
}

/// The `transition-*` lists: which properties change gradually, over how long, after how
/// long, and how.
#[derive(Debug, Clone, PartialEq)]
pub struct Transitions {
    /// Property names (`all`, or `none`).
    pub props: Vec<String>,
    /// Seconds.
    pub durations: Vec<f32>,
    pub delays: Vec<f32>,
    pub timing: Vec<String>,
}

impl Default for Transitions {
    fn default() -> Self {
        Transitions { props: vec!["all".into()], durations: vec![0.0], delays: vec![0.0], timing: vec!["ease".into()] }
    }
}

impl Transitions {
    /// The duration and delay for a property that changed, if it transitions.
    pub fn of(&self, prop: &str) -> Option<(f32, f32)> {
        // (A shorthand covers its parts: `margin` → `margin-top`.)
        let k = self.props.iter().rposition(|p| p == prop || p == "all" || prop.strip_prefix(p.as_str()).is_some_and(|r| r.starts_with('-')))?;
        let d = self.durations[k % self.durations.len().max(1)];
        let w = self.delays[k % self.delays.len().max(1)];
        // (It runs when the combined duration is above zero.)
        (d.max(0.0) + w > 0.0).then_some((d, w))
    }
}

/// The `animation-*` lists, each cycling to the length of the names.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Animations {
    /// Keyframes names (`none` for none), as written.
    pub names: Vec<String>,
    /// Seconds.
    pub durations: Vec<f32>,
    pub delays: Vec<f32>,
    /// Iteration counts (`infinite` is infinity).
    pub counts: Vec<f32>,
    /// `normal`, `reverse`, `alternate`, `alternate-reverse`.
    pub directions: Vec<String>,
    /// `none`, `forwards`, `backwards`, `both`.
    pub fills: Vec<String>,
    pub paused: Vec<bool>,
    pub timing: Vec<String>,
}

/// One animation of an element, its lists resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct Anim<'a> {
    pub name: &'a str,
    pub duration: f32,
    pub delay: f32,
    pub count: f32,
    pub direction: &'a str,
    pub fill: &'a str,
    pub paused: bool,
    pub timing: &'a str,
}

impl Animations {
    /// Each named animation (not `none`), in order.
    pub fn each(&self) -> Vec<Anim<'_>> {
        fn at<T: Clone>(v: &[T], i: usize, d: T) -> T {
            if v.is_empty() {
                d
            } else {
                v[i % v.len()].clone()
            }
        }
        // (A list's entry for the i-th name, or the default when the list is empty.)
        fn pick<'a>(v: &'a [String], i: usize, d: &'static str) -> &'a str {
            if v.is_empty() {
                d
            } else {
                &v[i % v.len()]
            }
        }
        let mut out = Vec::new();
        for (i, name) in self.names.iter().enumerate() {
            if name == "none" || name.is_empty() {
                continue;
            }
            out.push(Anim {
                name,
                duration: at(&self.durations, i, 0.0).max(0.0),
                delay: at(&self.delays, i, 0.0),
                count: at(&self.counts, i, 1.0).max(0.0),
                direction: pick(&self.directions, i, "normal"),
                fill: pick(&self.fills, i, "none"),
                paused: at(&self.paused, i, false),
                timing: pick(&self.timing, i, "ease"),
            });
        }
        out
    }
}

impl Anim<'_> {
    /// Whether the animation's first iteration runs from 0% to 100%.
    fn starts_forward(&self) -> bool {
        !matches!(self.direction, "reverse" | "alternate-reverse")
    }

    /// Which keyframe (0 or 1) the element shows once things have settled, if
    /// any: a paused animation stays at its start, and a finished one that
    /// fills forwards holds its last frame. (Running ones show the underlying
    /// style: Canard draws pages at rest.)
    pub fn settled_frame(&self) -> Option<f32> {
        if let Some(at) = self.pinned_frame() {
            return Some(at);
        }
        let start = if self.starts_forward() { 0.0 } else { 1.0 };
        if self.paused {
            return (self.delay <= 0.0 || matches!(self.fill, "backwards" | "both")).then_some(start);
        }
        if !self.count.is_finite() || !matches!(self.fill, "forwards" | "both") {
            return None;
        }
        if self.count == 0.0 {
            return Some(start);
        }
        if self.count.fract() != 0.0 {
            return None;
        }
        let last = self.count as u64 - 1;
        let forward = match self.direction {
            "reverse" => false,
            "alternate" => last % 2 == 0,
            "alternate-reverse" => last % 2 == 1,
            _ => true,
        };
        Some(if forward { 1.0 } else { 0.0 })
    }
}

impl Anim<'_> {
    /// Where (0 to 1, before easing: that's per keyframe interval) an animation that hardly moves while a page is looked at
    /// stands: one paused partway in (by a negative delay), or one that lasts a thousand
    /// seconds or more, at the time the page loaded.
    pub fn pinned_frame(&self) -> Option<f32> {
        let d = self.duration;
        if d <= 0.0 || !(self.paused || d >= 1000.0) {
            return None;
        }
        let local = -self.delay;
        if local < 0.0 {
            return matches!(self.fill, "backwards" | "both").then_some(if self.starts_forward() { 0.0 } else { 1.0 });
        }
        let end = d * self.count;
        if local >= end {
            return None; // (settled_frame's forward fill takes over)
        }
        let it = (local / d).floor();
        let p = local / d - it;
        let forward = match self.direction {
            "reverse" => false,
            "alternate" => it as u64 % 2 == 0,
            "alternate-reverse" => it as u64 % 2 == 1,
            _ => true,
        };
        Some(if forward { p } else { 1.0 - p })
    }
}

/// A timing function at progress `p`.
pub fn ease(timing: &str, p: f32) -> f32 {
    let t = timing.trim().to_ascii_lowercase();
    let bezier = |x1: f32, y1: f32, x2: f32, y2: f32| -> f32 {
        // Solve x(s) = p for s by bisection, then y(s).
        let curve = |a: f32, b: f32, s: f32| 3.0 * a * s * (1.0 - s) * (1.0 - s) + 3.0 * b * s * s * (1.0 - s) + s * s * s;
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..40 {
            let mid = (lo + hi) / 2.0;
            if curve(x1, x2, mid) < p {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        curve(y1, y2, (lo + hi) / 2.0)
    };
    let steps = |n: f32, pos: &str| -> f32 {
        let n = n.max(1.0);
        let (jumps, start) = match pos {
            "start" | "jump-start" => (n, true),
            "jump-both" => (n + 1.0, true),
            "jump-none" => ((n - 1.0).max(1.0), false),
            _ => (n, false),
        };
        let mut k = (p * n).floor() + if start { 1.0 } else { 0.0 };
        if pos == "jump-none" && p >= 1.0 {
            k = n - 1.0;
        }
        (k / jumps).clamp(0.0, 1.0)
    };
    match t.as_str() {
        "linear" => p,
        "ease" => bezier(0.25, 0.1, 0.25, 1.0),
        "ease-in" => bezier(0.42, 0.0, 1.0, 1.0),
        "ease-out" => bezier(0.0, 0.0, 0.58, 1.0),
        "ease-in-out" => bezier(0.42, 0.0, 0.58, 1.0),
        "step-start" => steps(1.0, "start"),
        "step-end" => steps(1.0, "end"),
        _ => {
            let args = |f: &str| t.strip_prefix(f).and_then(|r| r.strip_suffix(')')).map(|a| a.split(',').map(|x| x.trim().to_string()).collect::<Vec<_>>());
            if let Some(a) = args("cubic-bezier(") {
                let n: Vec<f32> = a.iter().filter_map(|x| x.parse().ok()).collect();
                if n.len() == 4 {
                    return bezier(n[0], n[1], n[2], n[3]);
                }
            } else if let Some(a) = args("steps(") {
                if let Some(n) = a.first().and_then(|x| x.parse::<f32>().ok()) {
                    return steps(n, a.get(1).map_or("end", |s| s.as_str()));
                }
            }
            p
        }
    }
}

/// A value between two (each a property's value), `t` of the way from `a` to `b`:
/// numbers with the same unit move between them, and colours mix; anything else
/// (different words, or units that don't match) switches halfway.
pub fn mix_values(a: &str, b: &str, t: f32) -> String {
    let flip = || if t < 0.5 { a.to_string() } else { b.to_string() };
    let color = |c: Color, d: Color| -> String {
        let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
        let (r, g, bl, al) = (m(c.r, d.r), m(c.g, d.g), m(c.b, d.b), m(c.a, d.a));
        if al == 255 { format!("rgb({r}, {g}, {bl})") } else { format!("rgba({r}, {g}, {bl}, {})", al as f32 / 255.0) }
    };
    if let (Some(c), Some(d)) = (parse_color(a.trim()), parse_color(b.trim())) {
        return color(c, d);
    }
    #[derive(PartialEq)]
    enum Tok {
        Num(f32, String),
        Word(String),
    }
    fn toks(v: &str) -> Vec<Tok> {
        let c: Vec<char> = v.chars().collect();
        // (A number starts here: not inside a word such as `translate3d` or `#0a0`.)
        let num_at = |i: usize| -> bool {
            let starts = c[i].is_ascii_digit() || (c[i] == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit())) || ((c[i] == '-' || c[i] == '+') && c.get(i + 1).is_some_and(|d| d.is_ascii_digit() || *d == '.'));
            starts && !(i > 0 && (c[i - 1].is_alphanumeric() || c[i - 1] == '-' || c[i - 1] == '#' || c[i - 1] == '_'))
        };
        let mut out = Vec::new();
        let mut i = 0;
        while i < c.len() {
            if num_at(i) {
                let s = i;
                i += 1;
                while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                    i += 1;
                }
                let n: f32 = c[s..i].iter().collect::<String>().parse().unwrap_or(0.0);
                let u = i;
                while i < c.len() && (c[i].is_ascii_alphabetic() || c[i] == '%') {
                    i += 1;
                }
                out.push(Tok::Num(n, c[u..i].iter().collect()));
            } else {
                let s = i;
                i += 1;
                while i < c.len() && !num_at(i) {
                    i += 1;
                }
                out.push(Tok::Word(c[s..i].iter().collect()));
            }
        }
        out
    }
    // Word by word, so colours inside (a border's, a shadow's) mix too.
    let (wa, wb): (Vec<&str>, Vec<&str>) = (a.split_whitespace().collect(), b.split_whitespace().collect());
    if wa.len() == wb.len() && wa.len() > 1 {
        let mut out = Vec::new();
        for (x, y) in wa.iter().zip(&wb) {
            out.push(mix_values(x, y, t));
        }
        return out.join(" ");
    }
    let (ta, tb) = (toks(a), toks(b));
    if ta.len() != tb.len() {
        return flip();
    }
    let mut out = String::new();
    for (x, y) in ta.iter().zip(&tb) {
        match (x, y) {
            (Tok::Num(n, u), Tok::Num(m, v)) if u == v || (*n == 0.0 && u.is_empty()) || (*m == 0.0 && v.is_empty()) => {
                let unit = if u.is_empty() { v } else { u };
                let r = n + (m - n) * t;
                out.push_str(&format!("{}{unit}", (r * 1e4).round() / 1e4));
            }
            (Tok::Word(p), Tok::Word(q)) if p == q => out.push_str(p),
            _ => return flip(),
        }
    }
    out
}

/// Two values of a property written so they line up for `mix_values`: `translate` and
/// `scale` in full (`50px` is `50px 0px`, `2` is `2 2`), and `transform: none` as the
/// other side's functions doing nothing.
fn comparable(name: &str, a: &str, b: &str) -> (String, String) {
    let full = |v: &str| -> String {
        let parts = split_spaces(v.trim());
        match (name, parts.len()) {
            ("translate", 1) if v.trim() != "none" => format!("{} 0px", parts[0]),
            ("scale", 1) if v.trim() != "none" => format!("{0} {0}", parts[0]),
            _ => v.trim().to_string(),
        }
    };
    let (a, b) = (full(a), full(b));
    if name == "transform" {
        let identity = |v: &str| -> String {
            split_spaces(v)
                .iter()
                .map(|f| {
                    let Some((fname, args)) = f.split_once('(') else { return f.clone() };
                    let args = args.trim_end_matches(')');
                    let none = args
                        .split(',')
                        .map(|x| {
                            let x = x.trim();
                            let unit: String = x.chars().skip_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+')).collect();
                            if fname.starts_with("scale") { "1".to_string() } else { format!("0{unit}") }
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("{fname}({none})")
                })
                .collect::<Vec<_>>()
                .join(" ")
        };
        if a == "none" && b != "none" {
            return (identity(&b), b);
        }
        if b == "none" && a != "none" {
            let i = identity(&a);
            return (a, i);
        }
    }
    (a, b)
}

/// `animation` shorthand: each comma-separated animation's parts, in any order.
fn parse_animation_shorthand(v: &str) -> Animations {
    let mut a = Animations::default();
    for one in split_args(v) {
        let (mut name, mut times, mut count, mut dir, mut fill, mut paused, mut timing) = (None, Vec::new(), None, None, None, false, "ease".to_string());
        let words = split_spaces(&one);
        for w in &words {
            let l = w.to_ascii_lowercase();
            if let Some(t) = time(&l) {
                times.push(t);
            } else if timing_fn(&l) {
                timing = l;
            } else if l == "infinite" && count.is_none() {
                count = Some(f32::INFINITY);
            } else if count.is_none() && l.parse::<f32>().is_ok_and(|n| n >= 0.0) {
                count = l.parse().ok();
            } else if dir.is_none() && matches!(l.as_str(), "normal" | "reverse" | "alternate" | "alternate-reverse") {
                dir = Some(l);
            } else if fill.is_none() && matches!(l.as_str(), "forwards" | "backwards" | "both") || (l == "none" && fill.is_none() && words.len() > 1 && name.is_some()) {
                fill = Some(l);
            } else if matches!(l.as_str(), "running" | "paused") {
                paused = l == "paused";
            } else if name.is_none() {
                name = Some(w.trim_matches(|c| c == '"' || c == '\'').to_string());
            }
        }
        a.names.push(name.unwrap_or_else(|| "none".into()));
        a.durations.push(times.first().copied().unwrap_or(0.0).max(0.0));
        a.delays.push(times.get(1).copied().unwrap_or(0.0));
        a.counts.push(count.unwrap_or(1.0));
        a.directions.push(dir.unwrap_or_else(|| "normal".into()));
        a.fills.push(fill.unwrap_or_else(|| "none".into()));
        a.paused.push(paused);
        a.timing.push(timing);
    }
    a
}

/// A time (`1.5s`, `200ms`) in seconds.
pub fn time(v: &str) -> Option<f32> {
    let v = v.trim().to_ascii_lowercase();
    if let Some(n) = v.strip_suffix("ms") {
        return n.parse::<f32>().ok().map(|n| n / 1000.0);
    }
    v.strip_suffix('s')?.parse().ok()
}

/// Whether a word is a timing function (`ease-in`, `steps(4)`…).
fn timing_fn(w: &str) -> bool {
    matches!(w, "ease" | "linear" | "ease-in" | "ease-out" | "ease-in-out" | "step-start" | "step-end") || w.starts_with("cubic-bezier(") || w.starts_with("steps(") || w.starts_with("linear(")
}

/// One function of a `transform` (3D ones flattened onto the page).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TOp {
    /// Percentages of the border box.
    Translate(Len, Len),
    Scale(f32, f32),
    /// Radians, clockwise.
    Rotate(f32),
    Skew(f32, f32),
    /// (a, b, c, d, e, f): x' = a x + c y + e, y' = b x + d y + f.
    Matrix([f32; 6]),
}

/// An angle (`45deg`, `0.5turn`, `1rad`, `100grad`, or a bare 0) in radians.
pub fn angle(v: &str) -> Option<f32> {
    let v = v.trim().to_ascii_lowercase();
    let v = v.strip_prefix("calc(").and_then(|r| r.strip_suffix(')')).map(str::trim).unwrap_or(&v).to_string();
    let num = |s: &str| s.trim().parse::<f32>().ok();
    if let Some(n) = v.strip_suffix("deg").and_then(num) {
        return Some(n.to_radians());
    }
    if let Some(n) = v.strip_suffix("grad").and_then(num) {
        return Some(n * std::f32::consts::PI / 200.0);
    }
    if let Some(n) = v.strip_suffix("rad").and_then(num) {
        return Some(n);
    }
    if let Some(n) = v.strip_suffix("turn").and_then(num) {
        return Some(n * std::f32::consts::TAU);
    }
    num(&v).filter(|n| *n == 0.0)
}

/// A `transform` list: its functions, or `None` for `none` (or one it can't read).
pub fn transform_ops(v: &str, em: f32, rem: f32) -> Option<Vec<TOp>> {
    let v = v.trim().to_ascii_lowercase();
    if v == "none" || v.is_empty() {
        return None;
    }
    let len = |x: &str| parse_len(x, em, rem);
    let num = |x: &str| -> Option<f32> {
        let x = x.trim();
        x.strip_suffix('%').and_then(|p| p.trim().parse::<f32>().ok()).map(|p| p / 100.0).or_else(|| x.parse().ok())
    };
    let mut ops = Vec::new();
    let mut rest = v.as_str();
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        let open = rest.find('(')?;
        let name = rest[..open].trim();
        // The matching bracket (calc() and the like inside).
        let mut depth = 0;
        let mut close = None;
        for (k, c) in rest[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(open + k);
                        break;
                    }
                }
                _ => {}
            }
        }
        let close = close?;
        let inner = &rest[open + 1..close];
        let args = split_args(inner);
        let a = |k: usize| args.get(k).map(String::as_str);
        let op = match name {
            "translate" | "translate3d" => TOp::Translate(len(a(0)?)?, a(1).map(len).unwrap_or(Some(Len::Px(0.0)))?),
            "translatex" => TOp::Translate(len(a(0)?)?, Len::Px(0.0)),
            "translatey" => TOp::Translate(Len::Px(0.0), len(a(0)?)?),
            "translatez" | "perspective" => no_op()?,
            "scale" | "scale3d" => {
                let x = num(a(0)?)?;
                TOp::Scale(x, a(1).map(num).unwrap_or(Some(x))?)
            }
            "scalex" => TOp::Scale(num(a(0)?)?, 1.0),
            "scaley" => TOp::Scale(1.0, num(a(0)?)?),
            "scalez" => no_op()?,
            "rotate" | "rotatez" => TOp::Rotate(angle(a(0)?)?),
            // Turned about an axis in the page's plane: seen flat, it's narrower.
            "rotatex" => TOp::Scale(1.0, angle(a(0)?)?.cos()),
            "rotatey" => TOp::Scale(angle(a(0)?)?.cos(), 1.0),
            "rotate3d" => {
                let (x, y, z) = (num(a(0)?)?, num(a(1)?)?, num(a(2)?)?);
                let t = angle(a(3)?)?;
                if x == 0.0 && y == 0.0 {
                    TOp::Rotate(if z < 0.0 { -t } else { t })
                } else if y == 0.0 && z == 0.0 {
                    TOp::Scale(1.0, t.cos())
                } else if x == 0.0 && z == 0.0 {
                    TOp::Scale(t.cos(), 1.0)
                } else {
                    no_op()?
                }
            }
            "skew" => TOp::Skew(angle(a(0)?)?, a(1).map(angle).unwrap_or(Some(0.0))?),
            "skewx" => TOp::Skew(angle(a(0)?)?, 0.0),
            "skewy" => TOp::Skew(0.0, angle(a(0)?)?),
            "matrix" => {
                let m: Vec<f32> = args.iter().filter_map(|x| x.trim().parse().ok()).collect();
                if m.len() != 6 {
                    return None;
                }
                TOp::Matrix([m[0], m[1], m[2], m[3], m[4], m[5]])
            }
            "matrix3d" => {
                let m: Vec<f32> = args.iter().filter_map(|x| x.trim().parse().ok()).collect();
                if m.len() != 16 {
                    return None;
                }
                TOp::Matrix([m[0], m[1], m[4], m[5], m[12], m[13]])
            }
            _ => return None,
        };
        ops.push(op);
        rest = &rest[close + 1..];
    }
    Some(ops)
}

/// A transform function that changes nothing on the page (a 3D depth).
fn no_op() -> Option<TOp> {
    Some(TOp::Translate(Len::Px(0.0), Len::Px(0.0)))
}

/// `transform-origin` (or a position like it): x and y, as lengths or percentages.
pub fn origin(v: &str, em: f32, rem: f32) -> Option<(Len, Len)> {
    let words: Vec<&str> = v.split_whitespace().collect();
    let kw = |w: &str| match w {
        "left" | "top" => Some(Len::Pct(0.0)),
        "center" => Some(Len::Pct(50.0)),
        "right" | "bottom" => Some(Len::Pct(100.0)),
        _ => None,
    };
    let one = |w: &str| kw(w).or_else(|| parse_len(w, em, rem));
    match words.as_slice() {
        [w] => {
            let l = one(w)?;
            Some(if matches!(*w, "top" | "bottom") { (Len::Pct(50.0), l) } else { (l, Len::Pct(50.0)) })
        }
        [a, b, ..] => {
            // (`top left`: the vertical keyword first.)
            if matches!(*a, "top" | "bottom") || matches!(*b, "left" | "right") {
                Some((one(b)?, one(a)?))
            } else {
                Some((one(a)?, one(b)?))
            }
        }
        _ => None,
    }
}

/// An intrinsic size keyword.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sizing {
    Min,
    Max,
    Fit,
    /// `stretch` (`-webkit-fill-available`): as wide as the containing block allows.
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VAlign {
    /// The baseline, raised by `Style::raise` (a length or percentage).
    Baseline,
    Super,
    Sub,
    Middle,
    /// Against the line box's top or bottom.
    Top,
    Bottom,
    /// Against the top or bottom of the parent's font.
    TextTop,
    TextBottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    Sans,
    Serif,
    Mono,
    /// A page's web font (`@font-face`), by its number in [`crate::fonts::face`]'s table.
    Face(u16),
}

impl Family {
    /// Sans, Serif or Mono: a web font's fallback, or the family itself.
    pub fn generic(self) -> Family {
        match self {
            Family::Face(i) => crate::fonts::face_info(i).map(|(_, f)| f).unwrap_or(Family::Sans),
            f => f,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
    /// Lines (but the last) stretched to both edges at their spaces.
    Justify,
}

/// `object-fit`: how an image fills its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Fill,
    Contain,
    Cover,
    None,
    ScaleDown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Space {
    Normal,
    /// Keep spaces and line breaks, don't wrap (`pre`).
    Pre,
    /// Keep spaces and line breaks, wrap (`pre-wrap`).
    PreWrap,
    NoWrap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListStyle {
    Disc,
    Circle,
    Square,
    Decimal,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transform {
    None,
    Upper,
    Lower,
    Capitalize,
}

/// An SVG painting property the cascade gave an element.
#[derive(Debug, Clone, PartialEq)]
pub struct SvgProp {
    pub name: &'static str,
    pub value: Box<str>,
    /// Set on this element (not inherited): it beats the element's presentation attributes.
    pub own: bool,
}

/// The SVG painting properties that inherit, as `Style::svg` keeps them.
pub const SVG_PROPS: [&str; 12] = ["fill", "stroke", "stroke-width", "fill-opacity", "stroke-opacity", "fill-rule", "stroke-linecap", "stroke-linejoin", "stop-color", "stroke-dasharray", "stroke-dashoffset", "stroke-miterlimit"];

impl Style {
    /// An SVG painting property's value, and whether it was set on this element.
    pub fn svg_prop(&self, name: &str) -> Option<(&str, bool)> {
        self.svg.as_ref()?.iter().find(|p| p.name == name).map(|p| (&*p.value, p.own))
    }
}

/// Every property the engine lays out with, resolved to numbers where it can be.
#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    pub display: Display,
    pub color: Color,
    pub background: Color,
    pub font_size: f32,
    /// A font size from a keyword (`medium`, `small`, or em of one), as a multiple of
    /// `medium`: 16px, or 13px when the family is just `monospace`. 0 for a length.
    pub size_kw: f32,
    /// `font-family` is exactly the generic `monospace`.
    pub mono_generic: bool,
    /// overflow-wrap: break-word or anywhere, or word-break: break-all: a word too long for
    /// its line may break anywhere. (By default it overflows.)
    pub break_words: bool,
    /// word-break: break-all: a line may break between any two letters.
    pub break_all: bool,
    /// overflow-wrap: anywhere: as break_words, and its min-content is a letter wide too.
    pub wrap_anywhere: bool,
    /// word-break: keep-all: no breaks between ideographs (only at spaces and punctuation).
    pub keep_all: bool,
    /// white-space: break-spaces: preserved spaces wrap instead of hanging.
    pub break_spaces: bool,
    /// line-break: 0 auto or normal, 1 strict, 2 loose, 3 anywhere.
    pub line_break: u8,
    pub weight: u16,
    pub italic: bool,
    pub family: Family,
    /// Line height in px.
    pub line_height: f32,
    pub align: Align,
    /// word-spacing: extra px after each space.
    pub word_spacing: Len,
    /// text-indent: the first line's start, moved in.
    pub indent: Len,
    /// `hanging-punctuation: first`.
    pub hang_first: bool,
    /// `text-justify: none`.
    pub justify_none: bool,
    /// `unicode-bidi: plaintext`: each paragraph takes its direction from its first letter.
    pub bidi_plaintext: bool,
    /// text-align-last (or justify-all): how the last line aligns, when not as `align` says.
    pub align_last: Option<Align>,
    /// text-align-last start (Some(true)) or end (Some(false)): left or right by direction.
    pub align_last_logical: Option<bool>,
    /// `text-align: start` (Some(true)) or `end` (Some(false)): which side depends on `rtl`.
    pub align_logical: Option<bool>,
    /// `direction: rtl`: lines start at the right (Canard doesn't reorder text within them).
    pub rtl: bool,
    pub space: Space,
    pub list: ListStyle,
    pub transform: Transform,
    pub underline: bool,
    pub strike: bool,
    /// top, right, bottom, left
    pub margin: [Len; 4],
    pub padding: [Len; 4],
    pub border_width: [f32; 4],
    pub border_color: [Color; 4],
    /// The side's colour is `currentColor` (the initial value): `color`, once the cascade is done.
    pub border_current: [bool; 4],
    /// top, right, bottom, left: `border-style`.
    pub border_style: [BorderStyle; 4],
    /// The `border-width` given (`medium` unless set); `border_width` is 0 where there's no style.
    pub border_spec: [f32; 4],
    pub width: Len,
    pub max_width: Len,
    pub max_height: Len,
    pub height: Len,
    pub hidden: bool,
    pub float: Float,
    pub clear: Clear,
    pub valign: VAlign,
    /// How far this text's baseline sits below its line's (negative: raised),
    /// from `vertical-align` on it and its inline ancestors.
    pub shift: f32,
    /// `border-radius` (a percentage is of the box).
    pub radius: Len,
    /// `box-sizing: border-box`: width and height include padding and borders.
    pub border_box: bool,
    /// `caption-side: bottom` (inherited).
    pub caption_bottom: bool,
    /// `border-spacing` (horizontal, vertical), inherited.
    pub border_spacing: (f32, f32),
    /// `border-collapse: collapse`, inherited.
    pub border_collapse: bool,
    /// Which part of a table a row group is: 0 a body, 1 its header, 2 its footer.
    pub table_section: u8,
    /// `inline-table`, `inline-flex` and `inline-grid`: placed on a line like an inline-block.
    pub inline_level: bool,
    /// `table-layout: fixed`.
    pub table_fixed: bool,
    /// `empty-cells: hide` (inherited).
    pub empty_cells_hide: bool,
    /// `display: contents`: no box of its own; its children take its place.
    pub contents: bool,
    /// `display: flow-root`: a block that holds its own floats and margins.
    pub flow_root: bool,
    /// `z-index` (`None` for `auto`).
    pub z_index: Option<i32>,
    /// How far `vertical-align: <length>` raises the box.
    pub raise: f32,
    /// `aspect-ratio` as width / height, and whether `auto` came with it
    /// (an image's own ratio then wins).
    pub aspect: Option<(f32, bool)>,
    /// `width: min-content | max-content | fit-content` (`width` is then auto).
    pub width_kw: Option<Sizing>,
    /// A sizing keyword for the height (`stretch`: as tall as the containing block allows).
    pub height_kw: Option<Sizing>,
    /// `max-height: min-content` (or max- or fit-content): no taller than the content.
    pub max_height_content: bool,
    /// `contain: size` (or `strict`): the box sizes as if empty, or to `contain-intrinsic-size`.
    pub contain_size: bool,
    /// `contain-intrinsic-size` (width, height) in px.
    pub intrinsic_size: (Option<f32>, Option<f32>),
    /// `object-fit` and `object-position` (x, y) for images.
    pub object_fit: Fit,
    pub object_pos: (Len, Len),
    /// 0 (invisible) to 1.
    pub opacity: f32,
    /// Painted through a CSS mask (icons): the background alone would be a solid square.
    pub masked: bool,
    /// The mask's images and how they're placed, as background layers are.
    pub mask: Option<Box<Bg>>,
    /// `appearance: none`: a control drawn by the page alone (a select without its arrow).
    pub plain: bool,
    /// Background images and how they're placed (none for most boxes).
    pub bg: Option<Box<Bg>>,
    /// A table's `cellpadding`, passed down to its cells.
    pub cell_padding: Option<f32>,
    /// The table has a (non-zero) `border` attribute: its cells get a 1px inset border.
    pub table_border: bool,
    /// Whether CSS set the padding (then `cellpadding` doesn't apply).
    pub padding_set: bool,
    /// `overflow` other than `visible`: content is clipped to the padding box.
    pub overflow_clip: bool,
    /// `overflow-x` and `overflow-y`: 0 visible, 1 hidden, 2 clip, 3 scroll, 4 auto.
    pub overflow_xy: [u8; 2],
    /// `transform: translate(x, y)` (percentages of the box's own size).
    pub translate: Option<(Len, Len)>,
    /// The `translate` property (applied with the transform's).
    pub translate_own: Option<(Len, Len)>,
    /// A transform that does more than move the box (rotates, scales, skews), as its
    /// functions in order; `translate` is then `None` and the moves are among them.
    pub xform: Option<Rc<[TOp]>>,
    /// `transform-origin`, of the border box.
    pub transform_origin: (Len, Len),
    /// The `rotate` property (as seen flat on the page).
    pub rotate: Option<TOp>,
    /// The `scale` property.
    pub scale: Option<(f32, f32)>,
    /// `transition-*` (lists that cycle), when any is set.
    pub transitions: Option<Rc<Transitions>>,
    /// `animation-*` (lists that cycle), when any is set. Not inherited.
    pub animations: Option<Rc<Animations>>,
    pub min_width: Len,
    /// min-width and max-width as min-content, max-content, fit-content (the Len is then auto).
    pub min_kw: Option<Sizing>,
    pub max_kw: Option<Sizing>,
    pub min_height: Len,
    /// Custom properties (`--name`), inherited.
    pub vars: Vars,
    /// SVG painting properties (`fill`, `stroke` and the like), as written; inherited.
    pub svg: Option<Rc<Vec<SvgProp>>>,
    // Flexbox and grid containers.
    pub column: bool,
    pub reverse: bool,
    pub wrap: bool,
    pub align_content: AlignContent,
    pub justify: Justify,
    pub align_items: AlignItems,
    pub row_gap: f32,
    pub column_gap: f32,
    /// The percentage parts of the gaps (of the container's height and width).
    pub gap_pct: [f32; 2],
    pub columns: Vec<Track>,
    /// `grid-template-rows`.
    pub rows: Vec<Track>,
    /// `grid-auto-rows` and `grid-auto-columns`: the implicit tracks' sizes, in turn.
    pub auto_rows: Vec<Track>,
    pub auto_columns: Vec<Track>,
    /// `grid-auto-flow`: fill columns rather than rows; fill holes.
    pub flow_column: bool,
    pub dense: bool,
    /// `justify-items`.
    pub justify_items: AlignItems,
    // Flex and grid items.
    pub grow: f32,
    pub shrink: f32,
    pub basis: Len,
    pub order: i32,
    pub align_self: Option<AlignItems>,
    pub justify_self: Option<AlignItems>,
    /// `content` of a `::before` / `::after`.
    pub content: Option<String>,
    pub position: Position,
    /// top, right, bottom, left
    pub inset: [Len; 4],
    /// Clipped away entirely (`clip: rect(...)`, `clip-path: inset(50%)`): the
    /// "visually hidden" pattern.
    pub clipped: bool,
    /// `grid-template-areas`, row by row.
    pub areas: Vec<Vec<String>>,
    /// Where a grid item goes: row start and end, column start and end.
    pub grid_row: [GridLine; 2],
    pub grid_column: [GridLine; 2],
}

impl Default for Style {
    fn default() -> Self {
        Style {
            display: Display::Inline,
            color: Color::BLACK,
            background: Color::TRANSPARENT,
            font_size: 16.0,
            size_kw: 1.0,
            mono_generic: false,
            break_words: false,
            break_all: false,
            wrap_anywhere: false,
            keep_all: false,
            break_spaces: false,
            line_break: 0,
            weight: 400,
            italic: false,
            family: Family::Sans,
            line_height: 16.0 * 1.25,
            align: Align::Left,
            word_spacing: Len::Px(0.0),
            indent: Len::Px(0.0),
            hang_first: false,
            justify_none: false,
            bidi_plaintext: false,
            align_last: None,
            align_last_logical: None,
            align_logical: Some(true),
            rtl: false,
            space: Space::Normal,
            list: ListStyle::Disc,
            transform: Transform::None,
            underline: false,
            strike: false,
            margin: [Len::Px(0.0); 4],
            padding: [Len::Px(0.0); 4],
            border_width: [0.0; 4],
            border_style: [BorderStyle::None; 4],
            border_spec: [3.0; 4],
            border_color: [Color::BLACK; 4],
            border_current: [true; 4],
            width: Len::Auto,
            max_width: Len::Auto,
            max_height: Len::Auto,
            height: Len::Auto,
            hidden: false,
            float: Float::None,
            clear: Clear::None,
            valign: VAlign::Baseline,
            shift: 0.0,
            radius: Len::Px(0.0),
            border_box: false,
            caption_bottom: false,
            border_spacing: (0.0, 0.0),
            border_collapse: false,
            table_section: 0,
            inline_level: false,
            table_fixed: false,
            empty_cells_hide: false,
            contents: false,
            flow_root: false,
            z_index: None,
            aspect: None,
            width_kw: None,
            height_kw: None,
            max_height_content: false,
            contain_size: false,
            intrinsic_size: (None, None),
            raise: 0.0,
            object_fit: Fit::Fill,
            object_pos: (Len::Pct(50.0), Len::Pct(50.0)),
            opacity: 1.0,
            masked: false,
            mask: None,
            plain: false,
            bg: None,
            cell_padding: None,
            table_border: false,
            padding_set: false,
            overflow_clip: false,
            overflow_xy: [0, 0],
            translate: None,
            translate_own: None,
            xform: None,
            transform_origin: (Len::Pct(50.0), Len::Pct(50.0)),
            rotate: None,
            scale: None,
            transitions: None,
            animations: None,
            min_width: Len::Auto,
            min_kw: None,
            max_kw: None,
            min_height: Len::Auto,
            vars: Vars::default(),
            svg: None,
            column: false,
            reverse: false,
            wrap: false,
            align_content: AlignContent::Stretch,
            justify: Justify::Start,
            align_items: AlignItems::Stretch,
            row_gap: 0.0,
            column_gap: 0.0,
            gap_pct: [0.0; 2],
            columns: Vec::new(),
            grow: 0.0,
            shrink: 1.0,
            basis: Len::Auto,
            order: 0,
            align_self: None,
            justify_self: None,
            content: None,
            position: Position::Static,
            inset: [Len::Auto; 4],
            clipped: false,
            areas: Vec::new(),
            grid_row: Default::default(),
            grid_column: Default::default(),
            rows: Vec::new(),
            auto_rows: Vec::new(),
            auto_columns: Vec::new(),
            flow_column: false,
            dense: false,
            justify_items: AlignItems::Stretch,
        }
    }
}

/// The user-agent stylesheet: HTML's defaults, the parts the engine draws.
pub const UA: &str = r#"
html, address, blockquote, body, center, dialog, div, figure, figcaption, footer, form, header, hr, legend, listing,
main, p, plaintext, pre, xmp, search, details, summary, dl, dt, dd, ol, ul, menu, dir, h1, h2, h3, h4, h5, h6, hgroup,
article, aside, nav, section, fieldset, picture, video, canvas { display: block }
li { display: list-item }
slot { display: contents }
[dir="ltr" i] { direction: ltr }
[dir="rtl" i] { direction: rtl }
table { display: table; border-spacing: 2px; box-sizing: border-box; border-color: gray }
thead, tbody, tfoot { display: table-row-group }
tr { display: table-row }
td, th { display: table-cell; vertical-align: inherit }
thead, tbody, tfoot { vertical-align: middle }
tr { vertical-align: inherit }
th { font-weight: bold; text-align: center }
caption { display: table-caption; text-align: center }
colgroup { display: table-column-group }
col { display: table-column }
thead { display: table-header-group }
tfoot { display: table-footer-group }
head, script, style, title, meta, link, base, template, noscript, area, datalist, param, source, track, [hidden],
iframe, object, embed, audio, map, dialog:not([open]), input[type=hidden], datalist, option, optgroup { display: none }
button { display: inline-block; text-align: center; padding: 1px 6px; background: #e9e9ed; border-radius: 4px }
input, select, textarea { display: inline-block; border: 1px solid #8f8f9d; border-radius: 4px; padding: 2px 4px; background: #fff; color: #000; font-size: 13.3333px; white-space: pre; vertical-align: middle }
input, select { min-width: 150px }
select { white-space: nowrap }
textarea { min-width: 180px; min-height: 2.6em; white-space: pre-wrap; font-family: monospace }
input[type=submit], input[type=button], input[type=reset], input[type=image] { min-width: 0; background: #e9e9ed; padding: 1px 6px }
input[type=checkbox], input[type=radio] { min-width: 0; width: 13px; height: 13px; padding: 0; text-align: center; line-height: 13px; font-size: 11px; border-radius: 3px }
input[type=radio] { border-radius: 50% }
input[type=checkbox][checked], input[type=radio][checked] { background: #0a66d8; border-color: #0a66d8; color: #fff }
.-volant-placeholder { color: #757575 }
.-volant-caret { display: inline-block; width: 1.5px; height: 1.1em; margin-right: -1.5px; vertical-align: text-bottom; background: #0a66d8 }
input[type=range] { min-width: 120px; height: 4px; padding: 0; background: #ddd; border: 0; margin: 8px 0 }
progress, meter { display: inline-block; width: 160px; height: 8px; background: #ddd; border-radius: 4px }
sup { vertical-align: super }
sub { vertical-align: sub }
body { margin: 8px }
p, dl, multicol { margin: 1em 0 }
blockquote, figure { margin: 1em 40px }
ul, ol, menu, dir { margin: 1em 0; padding-left: 40px }
ul ul, ol ul, ul ol, ol ol { margin-top: 0; margin-bottom: 0 }
ol { list-style-type: decimal }
dd { margin-left: 40px }
h1 { font-size: 2em; margin: .67em 0; font-weight: bold }
h2 { font-size: 1.5em; margin: .83em 0; font-weight: bold }
h3 { font-size: 1.17em; margin: 1em 0; font-weight: bold }
h4 { margin: 1.33em 0; font-weight: bold }
h5 { font-size: .83em; margin: 1.67em 0; font-weight: bold }
h6 { font-size: .67em; margin: 2.33em 0; font-weight: bold }
pre, listing, xmp, plaintext { white-space: pre; margin: 1em 0 }
code, kbd, samp, pre, tt, listing, xmp, plaintext { font-family: monospace }
b, strong, th { font-weight: bold }
i, em, cite, var, dfn, address { font-style: italic }
u, ins { text-decoration: underline }
s, strike, del { text-decoration: line-through }
small, sub, sup { font-size: smaller }
big { font-size: larger }
center { text-align: center }
center table { text-align: left; margin-left: auto; margin-right: auto }
a:link { color: #0000ee; text-decoration: underline }
hr { border-top: 1px solid #888; margin: .5em 0 }
mark { background-color: yellow; color: black }
"#;

pub fn parse_color(v: &str) -> Option<Color> {
    let v = v.trim().to_ascii_lowercase();
    if let Some(hex) = v.strip_prefix('#') {
        let d: Vec<u8> = hex.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
        return match d.len() {
            3 | 4 => Some(Color { r: d[0] * 17, g: d[1] * 17, b: d[2] * 17, a: d.get(3).map(|a| a * 17).unwrap_or(255) }),
            6 | 8 => Some(Color { r: d[0] << 4 | d[1], g: d[2] << 4 | d[3], b: d[4] << 4 | d[5], a: if d.len() == 8 { d[6] << 4 | d[7] } else { 255 } }),
            _ => None,
        };
    }
    if v.contains('(') {
        return crate::color::function(&v);
    }
    if v == "transparent" {
        return Some(Color::TRANSPARENT);
    }
    NAMED.binary_search_by(|(n, _)| (*n).cmp(v.as_str())).ok().map(|i| {
        let c = NAMED[i].1;
        Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
    })
}

/// The CSS named colours, sorted for binary search.
const NAMED: [(&str, u32); 148] = [
    ("aliceblue", 0xf0f8ff),
    ("antiquewhite", 0xfaebd7),
    ("aqua", 0x00ffff),
    ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff),
    ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4),
    ("black", 0x000000),
    ("blanchedalmond", 0xffebcd),
    ("blue", 0x0000ff),
    ("blueviolet", 0x8a2be2),
    ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887),
    ("cadetblue", 0x5f9ea0),
    ("chartreuse", 0x7fff00),
    ("chocolate", 0xd2691e),
    ("coral", 0xff7f50),
    ("cornflowerblue", 0x6495ed),
    ("cornsilk", 0xfff8dc),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("darkblue", 0x00008b),
    ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9),
    ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b),
    ("darkolivegreen", 0x556b2f),
    ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000),
    ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f),
    ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1),
    ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493),
    ("deepskyblue", 0x00bfff),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222),
    ("floralwhite", 0xfffaf0),
    ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff),
    ("gainsboro", 0xdcdcdc),
    ("ghostwhite", 0xf8f8ff),
    ("gold", 0xffd700),
    ("goldenrod", 0xdaa520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xadff2f),
    ("grey", 0x808080),
    ("honeydew", 0xf0fff0),
    ("hotpink", 0xff69b4),
    ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd),
    ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff),
    ("lightgoldenrodyellow", 0xfafad2),
    ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3),
    ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa),
    ("lightskyblue", 0x87cefa),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de),
    ("lightyellow", 0xffffe0),
    ("lime", 0x00ff00),
    ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd),
    ("mediumorchid", 0xba55d3),
    ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee),
    ("mediumspringgreen", 0x00fa9a),
    ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xf5fffa),
    ("mistyrose", 0xffe4e1),
    ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead),
    ("navy", 0x000080),
    ("oldlace", 0xfdf5e6),
    ("olive", 0x808000),
    ("olivedrab", 0x6b8e23),
    ("orange", 0xffa500),
    ("orangered", 0xff4500),
    ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa),
    ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9),
    ("peru", 0xcd853f),
    ("pink", 0xffc0cb),
    ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xff0000),
    ("rosybrown", 0xbc8f8f),
    ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460),
    ("seagreen", 0x2e8b57),
    ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d),
    ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb),
    ("slateblue", 0x6a5acd),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4),
    ("tan", 0xd2b48c),
    ("teal", 0x008080),
    ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("wheat", 0xf5deb3),
    ("white", 0xffffff),
    ("whitesmoke", 0xf5f5f5),
    ("yellow", 0xffff00),
    ("yellowgreen", 0x9acd32),
];

/// A length in px (or %/auto), with `em` relative to `em` and `rem` to `rem`.
/// The properties the engine lays out or paints with (besides logical ones,
/// which it maps to these), as `@supports` and `CSS.supports()` answer.
const PROPERTIES: &[&str] = &[
    "align-content", "align-items", "align-self", "aspect-ratio", "background", "background-attachment", "background-clip", "background-color", "background-image", "background-origin",
    "background-position", "background-repeat", "background-size", "border", "border-bottom", "border-bottom-color", "border-bottom-left-radius",
    "border-bottom-right-radius", "border-bottom-style", "border-bottom-width", "border-collapse", "border-color", "border-left", "border-left-color", "border-left-style", "border-left-width",
    "border-radius", "border-right", "border-right-color", "border-right-style", "border-right-width", "border-spacing", "border-style", "border-top", "border-top-color", "border-top-left-radius",
    "border-top-right-radius", "border-top-style", "border-top-width", "border-width", "bottom", "box-sizing", "caption-side", "clear", "clip", "clip-path", "color", "column-gap", "contain",
    "contain-intrinsic-size", "content", "display", "empty-cells", "flex", "flex-basis", "flex-direction", "flex-flow", "flex-grow", "flex-shrink", "flex-wrap", "float", "font", "font-family",
    "font-size", "font-style", "font-weight", "gap", "grid", "grid-area", "grid-auto-columns", "grid-auto-flow", "grid-auto-rows", "grid-column", "grid-column-end",
    "grid-column-start", "grid-row", "grid-row-end", "grid-row-start", "grid-template", "grid-template-areas", "grid-template-columns", "grid-template-rows", "height",
    "justify-items", "justify-self", "place-items", "place-self", "place-content", "inset", "justify-content", "left", "line-height", "list-style",
    "list-style-type", "margin", "margin-bottom", "margin-left", "margin-right", "margin-top", "mask", "mask-image", "max-height", "max-width", "min-height", "min-width", "object-fit",
    "object-position", "opacity", "order", "overflow", "overflow-wrap", "overflow-x", "overflow-y", "padding", "padding-bottom", "padding-left", "padding-right", "padding-top", "position", "right", "row-gap", "table-layout", "text-align", "text-align-last", "text-decoration", "text-decoration-line",
    "text-indent", "text-transform", "top", "transform", "translate", "rotate", "scale", "vertical-align", "visibility", "white-space", "width", "word-break", "word-spacing", "word-wrap",
    "z-index",
    // Read but not drawn, and harmless to answer for.
    "animation", "animation-delay", "animation-duration", "animation-name", "box-shadow", "cursor", "letter-spacing", "outline", "outline-color", "outline-offset", "outline-style", "outline-width",
    "pointer-events", "text-overflow", "text-shadow", "transform-origin", "transition", "transition-delay", "transition-duration", "transition-property", "transition-timing-function",
    "user-select", "will-change", "color-scheme", "accent-color", "caret-color", "scroll-behavior", "touch-action", "resize", "appearance", "quotes", "tab-size", "font-variant",
    "font-feature-settings", "font-display", "text-rendering", "content-visibility", "isolation",
];

/// Whether the engine takes `name: value` (`@supports (name: value)`).
/// Every property `supports_declaration` takes (the names a style object has).
pub fn property_names() -> Vec<String> {
    let mut out: Vec<String> = PROPERTIES.iter().map(|p| p.to_string()).collect();
    for n in ["inline-size", "block-size", "min-inline-size", "max-inline-size", "min-block-size", "max-block-size"] {
        out.push(n.into());
    }
    for head in ["margin", "padding", "inset", "border"] {
        for axis in ["inline", "block"] {
            for end in ["", "-start", "-end"] {
                let base = format!("{head}-{axis}{end}");
                if head == "border" {
                    for part in ["-width", "-style", "-color"] {
                        out.push(format!("{base}{part}"));
                    }
                }
                out.push(base);
            }
        }
    }
    out.retain(|n| logical(n).is_some() || PROPERTIES.contains(&n.as_str()));
    out
}

pub fn supports_declaration(name: &str, value: &str) -> bool {
    if name.starts_with("--") {
        return true;
    }
    let lower = value.trim().to_ascii_lowercase();
    if matches!(lower.as_str(), "inherit" | "initial" | "unset" | "revert" | "revert-layer") {
        return logical(name).is_some() || PROPERTIES.contains(&name);
    }
    if !crate::cssmath::valid(name, value) {
        return false;
    }
    // Functions it doesn't know.
    if ["anchor(", "anchor-size(", "if(", "attr(", "sibling-index(", "sibling-count(", "progress(", "-webkit-image-set(", "paint("].iter().any(|f| lower.contains(f)) {
        return false;
    }
    match name {
        "display" => lower.split_whitespace().all(|w| {
            matches!(w, "none" | "block" | "inline" | "inline-block" | "flex" | "inline-flex" | "grid" | "inline-grid" | "flow-root" | "contents" | "list-item" | "flow")
                || w.starts_with("table") || w == "inline-table"
        }),
        "position" => matches!(lower.as_str(), "static" | "relative" | "absolute" | "fixed" | "sticky" | "-webkit-sticky"),
        "grid-template-columns" | "grid-template-rows" => !lower.contains("subgrid") && !lower.contains("masonry"),
        _ => logical(name).is_some() || PROPERTIES.contains(&name),
    }
}

thread_local! {
    /// What `ch` and `ex` are, in ems, for the font of the element being styled.
    static FONT_UNITS: std::cell::Cell<(f32, f32)> = const { std::cell::Cell::new((0.5, 0.5)) };
}

/// `ch` and `ex` in ems for a family: Ahem's glyphs are 1em squares with a 0.8em
/// x-height; other fonts are taken as about half an em.
fn font_units(f: Family) -> (f32, f32) {
    match f {
        Family::Face(i) if crate::fonts::face_info(i).is_some_and(|(n, _)| n == "ahem") => (1.0, 0.8),
        _ => (0.5, 0.5),
    }
}

/// (`ch`, `ex`) in ems now (see `FONT_UNITS`).
pub fn font_unit_ems() -> (f32, f32) {
    FONT_UNITS.with(|u| u.get())
}

thread_local! {
    /// The viewport viewport-relative lengths (`vw`, `vh`...) are measured against,
    /// set while a document's styles are worked out.
    static VIEWPORT: std::cell::Cell<(f32, f32)> = const { std::cell::Cell::new((1280.0, 800.0)) };
}

/// Sets the viewport that `vw`, `vh` and the like are measured against on this thread.
pub fn set_viewport(width: f32, height: f32) {
    VIEWPORT.with(|v| v.set((width, height)));
}

pub fn parse_len(v: &str, em: f32, rem: f32) -> Option<Len> {
    let v = v.trim().to_ascii_lowercase();
    for f in ["calc(", "-webkit-calc("] {
        if let Some(inner) = v.strip_prefix(f).and_then(|r| r.strip_suffix(')')) {
            let (px, pct) = calc(inner, em, rem)?;
            return Some(if pct == 0.0 { Len::Px(px) } else if px == 0.0 { Len::Pct(pct) } else { Len::Mix(px, pct) });
        }
    }
    // clamp() of lengths in px; of mixed units, the preferred value is a fair stand-in.
    if let Some(inner) = v.strip_prefix("clamp(").and_then(|r| r.strip_suffix(')')) {
        let parts: Vec<Option<Len>> = split_args(inner).iter().map(|p| parse_len(p, em, rem)).collect();
        return match parts.as_slice() {
            [Some(Len::Px(lo)), Some(Len::Px(v)), Some(Len::Px(hi))] => Some(Len::Px(v.min(*hi).max(*lo))),
            [_, v, _] => *v,
            _ => None,
        };
    }
    for f in ["min(", "max("] {
        if let Some(inner) = v.strip_prefix(f).and_then(|r| r.strip_suffix(')')) {
            let vals: Vec<Len> = split_args(inner).iter().filter_map(|p| parse_len(p, em, rem)).collect();
            let all_px: Option<Vec<f32>> = vals.iter().map(|l| if let Len::Px(p) = l { Some(*p) } else { None }).collect();
            return match all_px {
                Some(px) if !px.is_empty() => Some(Len::Px(if f == "min(" { px.iter().cloned().fold(f32::MAX, f32::min) } else { px.iter().cloned().fold(f32::MIN, f32::max) })),
                _ => vals.into_iter().next(),
            };
        }
    }
    if v == "auto" {
        return Some(Len::Auto);
    }
    if v == "0" {
        return Some(Len::Px(0.0));
    }
    let split = v.find(|c: char| c.is_ascii_alphabetic() || c == '%').unwrap_or(v.len());
    let n: f32 = v[..split].parse().ok()?;
    Some(match &v[split..] {
        "px" => Len::Px(n),
        "em" => Len::Px(n * em),
        "rem" => Len::Px(n * rem),
        "%" => Len::Pct(n),
        "pt" => Len::Px(n * 4.0 / 3.0),
        "pc" => Len::Px(n * 16.0),
        "in" => Len::Px(n * 96.0),
        "cm" => Len::Px(n * 96.0 / 2.54),
        "mm" => Len::Px(n * 96.0 / 25.4),
        "ch" => Len::Px(n * em * font_unit_ems().0),
        "ex" => Len::Px(n * em * font_unit_ems().1),
        "" if n == 0.0 => Len::Px(0.0),
        "" => return None, // unitless non-zero lengths are invalid
        u => {
            let (w, h) = VIEWPORT.with(|v| v.get());
            Len::Px(n * css::viewport_unit(u, w, h)? / 100.0)
        }
    })
}

/// How a background image repeats along one axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rep {
    Repeat,
    NoRepeat,
    Space,
    Round,
}

/// A box's border, padding or content area (`background-origin`, `background-clip`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Border,
    Padding,
    Content,
}

/// `background-size`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BgSize {
    Cover,
    Contain,
    /// Width and height; `Len::Auto` keeps the image's proportions.
    Len(Len, Len),
}

/// One axis of `background-position`: an offset from the start edge, or (`true`) from the end.
pub type BgPos = (bool, Len);

/// The background image layers, as lists that cycle to the number of images.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bg {
    /// Image URLs as written (empty for `none`); the first is drawn on top.
    pub images: Vec<String>,
    pub repeat: Vec<(Rep, Rep)>,
    pub pos: Vec<[BgPos; 2]>,
    pub size: Vec<BgSize>,
    pub origin: Vec<Area>,
    pub clip: Vec<Area>,
    pub fixed: Vec<bool>,
}

/// One background layer, with every list's value for it.
#[derive(Debug, Clone, PartialEq)]
pub struct BgLayer<'a> {
    pub image: &'a str,
    pub repeat: (Rep, Rep),
    pub pos: [BgPos; 2],
    pub size: BgSize,
    pub origin: Area,
    pub clip: Area,
    pub fixed: bool,
}

impl Bg {
    /// The layers, bottom first (the order they're painted in).
    pub fn layers(&self) -> Vec<BgLayer<'_>> {
        fn at<T: Copy>(v: &[T], k: usize, d: T) -> T {
            if v.is_empty() {
                d
            } else {
                v[k % v.len()]
            }
        }
        (0..self.images.len())
            .rev()
            .map(|k| BgLayer {
                image: &self.images[k],
                repeat: at(&self.repeat, k, (Rep::Repeat, Rep::Repeat)),
                pos: at(&self.pos, k, [(false, Len::Pct(0.0)), (false, Len::Pct(0.0))]),
                size: at(&self.size, k, BgSize::Len(Len::Auto, Len::Auto)),
                origin: at(&self.origin, k, Area::Padding),
                clip: at(&self.clip, k, Area::Border),
                fixed: at(&self.fixed, k, false),
            })
            .collect()
    }

    /// Where the background colour is painted: the bottom layer's clip.
    pub fn color_clip(&self) -> Area {
        if self.clip.is_empty() {
            Area::Border
        } else {
            self.clip[(self.images.len().max(1) - 1) % self.clip.len()]
        }
    }
}

/// The URL in `url(...)`, unquoted.
pub fn url_of(v: &str) -> Option<String> {
    let v = v.trim();
    let inner = v.strip_prefix("url(").or_else(|| v.strip_prefix("URL(")).and_then(|r| r.strip_suffix(')'))?.trim();
    let inner = inner.strip_prefix('"').and_then(|r| r.strip_suffix('"')).or_else(|| inner.strip_prefix('\'').and_then(|r| r.strip_suffix('\''))).unwrap_or(inner);
    Some(inner.trim().to_string())
}

fn rep_of(v: &str) -> Option<Rep> {
    Some(match v {
        "repeat" => Rep::Repeat,
        "no-repeat" => Rep::NoRepeat,
        "space" => Rep::Space,
        "round" => Rep::Round,
        _ => return None,
    })
}

/// `background-repeat` for one layer, from its keywords.
fn repeat_of(words: &[&str]) -> Option<(Rep, Rep)> {
    match words {
        ["repeat-x"] => Some((Rep::Repeat, Rep::NoRepeat)),
        ["repeat-y"] => Some((Rep::NoRepeat, Rep::Repeat)),
        [a] => rep_of(a).map(|r| (r, r)),
        [a, b] => Some((rep_of(a)?, rep_of(b)?)),
        _ => None,
    }
}

fn area_of(v: &str) -> Option<Area> {
    Some(match v {
        "border-box" => Area::Border,
        "padding-box" => Area::Padding,
        "content-box" => Area::Content,
        _ => return None,
    })
}

/// `background-position` for one layer: one to four keywords and lengths.
fn position_of(words: &[&str], em: f32, rem: f32) -> Option<[BgPos; 2]> {
    let len = |w: &str| parse_len(w, em, rem).filter(|l| *l != Len::Auto);
    let kw = |w: &str| -> Option<(Option<usize>, BgPos)> {
        Some(match w {
            "left" => (Some(0), (false, Len::Pct(0.0))),
            "right" => (Some(0), (false, Len::Pct(100.0))),
            "top" => (Some(1), (false, Len::Pct(0.0))),
            "bottom" => (Some(1), (false, Len::Pct(100.0))),
            "center" => (None, (false, Len::Pct(50.0))),
            _ => return None,
        })
    };
    let center = (false, Len::Pct(50.0));
    match words.len() {
        1 => {
            if let Some(l) = len(words[0]) {
                return Some([(false, l), center]);
            }
            let (axis, p) = kw(words[0])?;
            Some(if axis == Some(1) { [center, p] } else { [p, center] })
        }
        2 => {
            let a = len(words[0]).map(|l| (Some(0), (false, l))).or_else(|| kw(words[0]))?;
            let b = len(words[1]).map(|l| (Some(1), (false, l))).or_else(|| kw(words[1]))?;
            // `top left` and `center left` name the vertical one first.
            if a.0 == Some(1) || b.0 == Some(0) {
                if a.0 == Some(0) || b.0 == Some(1) || len(words[0]).is_some() || len(words[1]).is_some() {
                    return None;
                }
                Some([b.1, a.1])
            } else {
                Some([a.1, b.1])
            }
        }
        3 | 4 => {
            // Keywords, each maybe followed by an offset from that edge.
            let mut out: [Option<BgPos>; 2] = [None, None];
            let mut centers = 0;
            let mut i = 0;
            while i < words.len() {
                let w = words[i];
                let off = words.get(i + 1).and_then(|n| len(n));
                let (axis, end) = match w {
                    "left" => (0, false),
                    "right" => (0, true),
                    "top" => (1, false),
                    "bottom" => (1, true),
                    "center" => {
                        centers += 1;
                        i += 1;
                        continue;
                    }
                    _ => return None,
                };
                if out[axis].is_some() {
                    return None;
                }
                out[axis] = Some(match off {
                    Some(l) => {
                        i += 1;
                        (end, l)
                    }
                    None => (false, Len::Pct(if end { 100.0 } else { 0.0 })),
                });
                i += 1;
            }
            if centers > 1 {
                return None;
            }
            Some([out[0].unwrap_or(center), out[1].unwrap_or(center)])
        }
        _ => None,
    }
}

/// `background-size` for one layer.
fn size_of(words: &[&str], em: f32, rem: f32) -> Option<BgSize> {
    let len = |w: &str| parse_len(w, em, rem).filter(|l| !negative(*l));
    match words {
        ["cover"] => Some(BgSize::Cover),
        ["contain"] => Some(BgSize::Contain),
        [a] => Some(BgSize::Len(len(a)?, Len::Auto)),
        [a, b] => Some(BgSize::Len(len(a)?, len(b)?)),
        _ => None,
    }
}

/// Applies a `background` longhand (a comma-separated list, one entry per layer).
fn apply_bg_list(s: &mut Style, name: &str, v: &str, lower: &str, em: f32, rem: f32) {
    let items = split_args(lower);
    let words = |item: &str| -> Vec<String> { split_spaces(item) };
    let bg = s.bg.get_or_insert_with(Default::default);
    macro_rules! list {
        ($field:ident, $f:expr) => {{
            let parsed: Option<Vec<_>> = items.iter().map(|it| {
                let w = words(it);
                let w: Vec<&str> = w.iter().map(|x| x.as_str()).collect();
                $f(&w[..])
            }).collect();
            if let Some(p) = parsed {
                bg.$field = p;
            }
        }};
    }
    match name {
        "background-image" => {
            let raw = split_args(v);
            let parsed: Option<Vec<String>> = raw.iter().map(|it| if it.eq_ignore_ascii_case("none") { Some(String::new()) } else { url_of(it).or_else(|| it.contains("gradient(").then(String::new)) }).collect();
            if let Some(p) = parsed {
                bg.images = p;
            }
        }
        "background-repeat" => list!(repeat, |w: &[&str]| repeat_of(w)),
        "background-position" => list!(pos, |w: &[&str]| position_of(w, em, rem)),
        "background-size" => list!(size, |w: &[&str]| size_of(w, em, rem)),
        "background-origin" => list!(origin, |w: &[&str]| if let [a] = w { area_of(a) } else { None }),
        "background-clip" => list!(clip, |w: &[&str]| if let [a] = w { area_of(a) } else { None }),
        "background-attachment" => list!(fixed, |w: &[&str]| match w {
            ["fixed"] => Some(true),
            ["scroll"] | ["local"] => Some(false),
            _ => None,
        }),
        _ => {}
    }
}

/// The `background` shorthand: every layer's parts, and the colour (last layer only).
fn apply_bg_shorthand(s: &mut Style, v: &str, em: f32, rem: f32) -> bool {
    let layers = split_args(v);
    let mut bg = Bg::default();
    let mut color = Color::TRANSPARENT;
    for (k, layer) in layers.iter().enumerate() {
        // "/" separates position and size; give it room.
        let mut spaced = String::new();
        let mut depth = 0;
        for c in layer.chars() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                '/' if depth == 0 => {
                    spaced.push_str(" / ");
                    continue;
                }
                _ => {}
            }
            spaced.push(c);
        }
        let toks = split_spaces(&spaced);
        let (mut image, mut reps, mut boxes, mut fixed) = (String::new(), Vec::new(), Vec::new(), false);
        let (mut pos, mut size, mut after_slash) = (Vec::new(), Vec::new(), false);
        for t in &toks {
            let l = t.to_ascii_lowercase();
            if let Some(u) = url_of(t) {
                image = u;
            } else if l == "none" || l.contains("gradient(") {
            } else if l == "/" {
                after_slash = true;
            } else if after_slash && size.len() < 2 && (l == "cover" || l == "contain" || l == "auto" || parse_len(&l, em, rem).is_some()) {
                size.push(l);
            } else if rep_of(&l).is_some() || l == "repeat-x" || l == "repeat-y" {
                reps.push(l);
            } else if let Some(a) = area_of(&l) {
                boxes.push(a);
            } else if l == "fixed" || l == "scroll" || l == "local" {
                fixed = l == "fixed";
            } else if matches!(l.as_str(), "left" | "right" | "top" | "bottom" | "center") || parse_len(&l, em, rem).is_some() {
                after_slash = false;
                pos.push(l);
            } else if let Some(c) = parse_color(&l).filter(|_| k + 1 == layers.len()) {
                color = c;
            } else {
                return false;
            }
        }
        fn w(v: &[String]) -> Vec<&str> {
            v.iter().map(|x| x.as_str()).collect()
        }
        bg.images.push(image);
        bg.repeat.push(if reps.is_empty() { (Rep::Repeat, Rep::Repeat) } else { match repeat_of(&w(&reps)) { Some(r) => r, None => return false } });
        bg.pos.push(if pos.is_empty() { [(false, Len::Pct(0.0)); 2] } else { match position_of(&w(&pos), em, rem) { Some(p) => p, None => return false } });
        bg.size.push(if size.is_empty() { BgSize::Len(Len::Auto, Len::Auto) } else { match size_of(&w(&size), em, rem) { Some(z) => z, None => return false } });
        bg.origin.push(boxes.first().copied().unwrap_or(Area::Padding));
        bg.clip.push(boxes.get(1).or(boxes.first()).copied().unwrap_or(Area::Border));
        bg.fixed.push(fixed);
    }
    s.background = color;
    s.bg = if bg.images.iter().all(|i| i.is_empty()) && bg.clip.iter().all(|c| *c == Area::Border) { None } else { Some(Box::new(bg)) };
    true
}

/// Splits function arguments on top-level commas.
fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(std::mem::take(&mut cur).trim().to_string());
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// `calc()`: sums and differences of lengths, scaled by plain numbers; as (px, %).
fn calc(expr: &str, em: f32, rem: f32) -> Option<(f32, f32)> {
    /// (px, %, is a plain number)
    type V = (f32, f32, bool);
    struct P<'a> {
        s: &'a [u8],
        i: usize,
        em: f32,
        rem: f32,
    }
    impl P<'_> {
        fn ws(&mut self) {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
        }
        fn sum(&mut self) -> Option<V> {
            let mut v = self.product()?;
            loop {
                self.ws();
                let op = match self.s.get(self.i) {
                    Some(b'+') => 1.0,
                    Some(b'-') => -1.0,
                    _ => return Some(v),
                };
                self.i += 1;
                let r = self.product()?;
                v = (v.0 + op * r.0, v.1 + op * r.1, v.2 && r.2);
            }
        }
        fn product(&mut self) -> Option<V> {
            let mut v = self.unit()?;
            loop {
                self.ws();
                let op = match self.s.get(self.i) {
                    Some(b'*') => b'*',
                    Some(b'/') => b'/',
                    _ => return Some(v),
                };
                self.i += 1;
                let r = self.unit()?;
                v = match (op, v.2, r.2) {
                    (b'*', true, _) => (r.0 * v.0, r.1 * v.0, r.2),
                    (b'*', false, true) => (v.0 * r.0, v.1 * r.0, false),
                    (b'/', _, true) if r.0 != 0.0 => (v.0 / r.0, v.1 / r.0, v.2),
                    _ => return None,
                };
            }
        }
        fn unit(&mut self) -> Option<V> {
            self.ws();
            if self.s.get(self.i) == Some(&b'(') {
                self.i += 1;
                let v = self.sum()?;
                self.ws();
                if self.s.get(self.i) != Some(&b')') {
                    return None;
                }
                self.i += 1;
                return Some(v);
            }
            let start = self.i;
            if matches!(self.s.get(self.i), Some(b'+' | b'-')) {
                self.i += 1;
            }
            while self.i < self.s.len() && (self.s[self.i].is_ascii_digit() || self.s[self.i] == b'.') {
                self.i += 1;
            }
            let num: f32 = std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok()?;
            let ustart = self.i;
            while self.i < self.s.len() && (self.s[self.i].is_ascii_alphabetic() || self.s[self.i] == b'%') {
                self.i += 1;
            }
            let unit = std::str::from_utf8(&self.s[ustart..self.i]).ok()?;
            if unit.is_empty() {
                return Some((num, 0.0, true));
            }
            match parse_len(&format!("{num}{unit}"), self.em, self.rem)? {
                Len::Px(p) => Some((p, 0.0, false)),
                Len::Pct(p) => Some((0.0, p, false)),
                _ => None,
            }
        }
    }
    let mut p = P { s: expr.as_bytes(), i: 0, em, rem };
    let v = p.sum()?;
    p.ws();
    (p.i == p.s.len()).then_some((v.0, v.1))
}

/// The custom properties in scope at an element: its own declarations laid
/// over its parent's, which are shared rather than copied (pages declare
/// hundreds at the root and a few on many elements).
#[derive(Clone, Default, Debug)]
pub struct Vars(Option<Rc<VarLayer>>);

#[derive(Debug)]
pub struct VarLayer {
    own: HashMap<Rc<str>, Rc<str>>,
    up: Option<Rc<VarLayer>>,
    /// Layers below this one, so lookups stay short (deeper chains are merged).
    depth: u32,
}

impl Vars {
    /// The value of `name`, from the nearest layer declaring it.
    pub fn get(&self, name: &str) -> Option<&str> {
        let mut l = self.0.as_deref();
        while let Some(layer) = l {
            if let Some(v) = layer.own.get(name) {
                return Some(v);
            }
            l = layer.up.as_deref();
        }
        None
    }

    /// These with `own` declared on top (later entries win).
    pub fn with(&self, own: &[(&str, &str)]) -> Vars {
        // Already so (an element repeating what it inherits): share the parent's.
        if own.iter().all(|(n, v)| self.get(n) == Some(*v)) && own.iter().enumerate().all(|(i, (n, _))| own[i + 1..].iter().all(|(m, _)| m != n)) {
            return self.clone();
        }
        let depth = self.0.as_ref().map_or(0, |l| l.depth + 1);
        if depth > 8 {
            // Flatten into one layer.
            let mut all = self.all();
            for (n, v) in own {
                all.insert((*n).into(), (*v).into());
            }
            return Vars(Some(Rc::new(VarLayer { own: all, up: None, depth: 0 })));
        }
        let map = own.iter().map(|(n, v)| (Rc::from(*n), Rc::from(*v))).collect();
        Vars(Some(Rc::new(VarLayer { own: map, up: self.0.clone(), depth })))
    }

    /// Every custom property in scope.
    fn all(&self) -> HashMap<Rc<str>, Rc<str>> {
        let mut layers = Vec::new();
        let mut l = self.0.as_deref();
        while let Some(layer) = l {
            layers.push(layer);
            l = layer.up.as_deref();
        }
        let mut out = HashMap::new();
        for layer in layers.into_iter().rev() {
            for (n, v) in &layer.own {
                out.insert(n.clone(), v.clone());
            }
        }
        out
    }
}

impl PartialEq for Vars {
    fn eq(&self, other: &Vars) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) if Rc::ptr_eq(a, b) => true,
            _ => self.all() == other.all(),
        }
    }
}

/// Replaces `var(--name, fallback)` with the custom property's value; `None`
/// if one is missing and has no fallback (the declaration is then ignored).
pub fn substitute(value: &str, vars: &Vars, depth: u32) -> Option<String> {
    if depth > 16 {
        return None;
    }
    let Some(at) = value.find("var(") else { return Some(value.to_string()) };
    let rest = &value[at + 4..];
    let mut level = 1;
    let mut end = None;
    for (i, c) in rest.char_indices() {
        match c {
            '(' => level += 1,
            ')' => {
                level -= 1;
                if level == 0 {
                    end = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let end = end?;
    let inner = &rest[..end];
    let (name, fallback) = match inner.split_once(',') {
        Some((n, f)) => (n.trim(), Some(f.trim())),
        None => (inner.trim(), None),
    };
    let found = match vars.get(name) {
        Some(v) => substitute(v, vars, depth + 1)?,
        None => substitute(fallback?, vars, depth + 1)?,
    };
    let tail = substitute(&rest[end + 1..], vars, depth + 1)?;
    Some(format!("{}{}{}", &value[..at], found, tail))
}

/// `content: "→ " attr(title) open-quote` → the text (icon-font glyphs dropped).
fn content_text(v: &str, attrs: &[(Box<str>, String)]) -> Option<String> {
    let v = v.trim();
    if v == "none" || v == "normal" || v.is_empty() {
        return None;
    }
    let mut out = String::new();
    let chars: Vec<char> = v.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' {
            let q = c;
            i += 1;
            while i < chars.len() && chars[i] != q {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    // \201C style escapes.
                    let hex: String = chars[i + 1..].iter().take_while(|c| c.is_ascii_hexdigit()).take(6).collect();
                    if !hex.is_empty() {
                        if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                            out.push(ch);
                        }
                        i += 1 + hex.len();
                        if chars.get(i) == Some(&' ') {
                            i += 1;
                        }
                        continue;
                    }
                    out.push(chars[i + 1]);
                    i += 2;
                    continue;
                }
                out.push(chars[i]);
                i += 1;
            }
            i += 1;
        } else if v[v.char_indices().nth(i).map(|x| x.0).unwrap_or(0)..].starts_with("attr(") {
            let rest: String = chars[i + 5..].iter().collect();
            let end = rest.find(')')?;
            let name = rest[..end].trim();
            out.push_str(attr(attrs, name).unwrap_or(""));
            i += 5 + end + 1;
        } else if v[v.char_indices().nth(i).map(|x| x.0).unwrap_or(0)..].starts_with("open-quote") {
            out.push('“');
            i += 10;
        } else if v[v.char_indices().nth(i).map(|x| x.0).unwrap_or(0)..].starts_with("close-quote") {
            out.push('”');
            i += 11;
        } else {
            i += 1;
        }
    }
    // Icon fonts put their glyphs in the Private Use Area; without the font they're boxes.
    // (Empty content still makes the box: a sized `content: ""` draws as a shape.)
    Some(out.chars().filter(|c| !('\u{e000}'..='\u{f8ff}').contains(c)).collect())
}

fn family_of(v: &str) -> Option<Family> {
    let names = css_split_commas(v);
    for (k, f) in names.iter().enumerate() {
        let f = f.trim().trim_matches(|c| c == '"' || c == '\'').to_ascii_lowercase();
        // A web font the page loaded (or Ahem, the box font CSS tests take as installed):
        // it, with the rest of the list as its fallback.
        if crate::fonts::is_declared(&f) || f == "ahem" {
            let fallback = family_of(&names[k + 1..].join(",")).map(Family::generic).unwrap_or(Family::Sans);
            return Some(crate::fonts::face(&f, fallback));
        }
        if f.contains("mono") || ["courier", "courier new", "menlo", "monaco", "consolas", "sf mono", "ui-monospace"].contains(&f.as_str()) {
            return Some(Family::Mono);
        }
        if f == "serif" || f == "ui-serif" || ["georgia", "times", "times new roman", "new york", "charter", "palatino", "garamond", "iowan old style"].contains(&f.as_str()) {
            return Some(Family::Serif);
        }
        if f == "sans-serif" || f == "system-ui" || f == "ui-sans-serif" || f == "-apple-system" || f == "blinkmacsystemfont" {
            return Some(Family::Sans);
        }
        if ["helvetica", "helvetica neue", "arial", "verdana", "roboto", "inter", "segoe ui", "sf pro text"].contains(&f.as_str()) {
            return Some(Family::Sans);
        }
    }
    None
}

fn css_split_commas(v: &str) -> Vec<&str> {
    v.split(',').collect()
}

/// A font size keyword's multiple of `medium` (and em and % of one): what
/// `font-size: v` makes `size_kw`, given the parent's.
fn size_kw(v: &str, parent_kw: f32) -> f32 {
    let v = v.trim().to_ascii_lowercase();
    let rel = |f: f32| if parent_kw > 0.0 { parent_kw * f } else { 0.0 };
    match v.as_str() {
        "xx-small" => 9.0 / 16.0,
        "x-small" => 10.0 / 16.0,
        "small" => 13.0 / 16.0,
        "medium" => 1.0,
        "large" => 18.0 / 16.0,
        "x-large" => 1.5,
        "xx-large" => 2.0,
        "smaller" => rel(1.0 / 1.2),
        "larger" => rel(1.2),
        _ => match (v.strip_suffix("em").and_then(|n| n.parse::<f32>().ok()), v.strip_suffix('%').and_then(|n| n.parse::<f32>().ok())) {
            (Some(n), _) if !v.ends_with("rem") => rel(n),
            (_, Some(n)) => rel(n / 100.0),
            _ => 0.0,
        },
    }
}

/// The generic family list is just `monospace` (unquoted), which has a smaller medium size.
fn just_monospace(v: &str) -> bool {
    v.trim().eq_ignore_ascii_case("monospace")
}

fn font_size(v: &str, parent: f32, rem: f32) -> Option<f32> {
    Some(match v.trim().to_ascii_lowercase().as_str() {
        "xx-small" => 9.0,
        "x-small" => 10.0,
        "small" => 13.0,
        "medium" => 16.0,
        "large" => 18.0,
        "x-large" => 24.0,
        "xx-large" => 32.0,
        "smaller" => parent / 1.2,
        "larger" => parent * 1.2,
        other => parse_len(other, parent, rem)?.resolve(parent),
    })
}

fn weight(v: &str, parent: u16) -> Option<u16> {
    Some(match v.trim().to_ascii_lowercase().as_str() {
        "normal" => 400,
        "bold" => 700,
        "bolder" => (parent + 300).min(900),
        "lighter" => parent.saturating_sub(300).max(100),
        n => n.parse::<u16>().ok().filter(|w| (1..=1000).contains(w))?,
    })
}

fn line_height(v: &str, size: f32, rem: f32) -> Option<f32> {
    let v = v.trim();
    if v.eq_ignore_ascii_case("normal") {
        return Some(size * 1.25);
    }
    if let Ok(n) = v.parse::<f32>() {
        return Some(size * n);
    }
    match parse_len(v, size, rem)? {
        Len::Px(p) => Some(p),
        Len::Pct(p) => Some(size * p / 100.0),
        Len::Mix(px, p) => Some(px + size * p / 100.0),
        Len::Auto => None,
    }
}

/// `1px solid red` → (width, colour, style); what's left out is `medium`, `currentColor`, `none`.
fn border(v: &str, em: f32, rem: f32) -> Option<(f32, Option<Color>, BorderStyle)> {
    let mut width = 3.0; // `medium`
    let mut color = None; // `currentColor`
    let mut style = BorderStyle::None;
    for part in split_spaces(v) {
        let p = part.to_ascii_lowercase();
        if let Some(st) = BorderStyle::parse(&p) {
            style = st;
        } else if let Some(w) = border_len(&p, em, rem) {
            width = w;
        } else if p == "currentcolor" {
            color = None;
        } else if let Some(c) = parse_color(&p) {
            color = Some(c);
        } else {
            return None;
        }
    }
    Some((width, color, style))
}

/// A border width: a length or `thin`, `medium`, `thick`.
fn border_len(p: &str, em: f32, rem: f32) -> Option<f32> {
    match p {
        "thin" => Some(1.0),
        "medium" => Some(3.0),
        "thick" => Some(5.0),
        _ => match parse_len(p, em, rem)? {
            Len::Px(w) if w >= 0.0 => Some(w),
            _ => None,
        },
    }
}

/// Splits a value on spaces outside parentheses (so `rgb(1, 2, 3)` stays whole).
fn negative(l: Len) -> bool {
    matches!(l, Len::Px(v) | Len::Pct(v) if v < 0.0)
}

fn split_spaces(v: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0;
    for c in v.chars() {
        match c {
            '(' => {
                depth += 1;
                cur.push(c)
            }
            ')' => {
                depth -= 1;
                cur.push(c)
            }
            c if c.is_whitespace() && depth == 0 => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The quoted rows of `grid-template-areas`.
fn area_rows(v: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut rest = v;
    while let Some(start) = rest.find(['"', '\'']) {
        let q = rest[start..].chars().next().unwrap_or('"');
        let after = &rest[start + 1..];
        let Some(end) = after.find(q) else { break };
        out.push(after[..end].split_whitespace().map(String::from).collect());
        rest = &after[end + 1..];
    }
    out
}

/// `grid-template-columns` → tracks (line names dropped, `repeat()` expanded).
fn tracks(v: &str, em: f32, rem: f32) -> Vec<Track> {
    let px = |t: &str| match parse_len(t, em, rem) {
        Some(Len::Px(p)) => Some(p),
        _ => None,
    };
    let one = |t: &str| -> Option<Track> {
        let t = t.trim().to_ascii_lowercase();
        if let Some(fr) = t.strip_suffix("fr") {
            return fr.parse().ok().filter(|f: &f32| *f >= 0.0).map(Track::Fr);
        }
        if let Some(inner) = t.strip_prefix("minmax(").and_then(|r| r.strip_suffix(')')) {
            let args = split_args(inner);
            let (min, max) = (args.first()?.trim().to_string(), args.get(1)?.trim().to_string());
            if let Some(fr) = max.strip_suffix("fr").and_then(|f| f.parse::<f32>().ok()) {
                return Some(match min.as_str() {
                    "auto" | "min-content" | "max-content" => Track::Fr(fr),
                    m => Track::FrMin(px(m).unwrap_or(0.0), fr),
                });
            }
            if matches!(max.as_str(), "auto" | "max-content" | "min-content") {
                return Some(Track::Auto);
            }
            return parse_len(&max, em, rem).map(Track::Len).or_else(|| parse_len(&min, em, rem).map(Track::Len));
        }
        if let Some(limit) = t.strip_prefix("fit-content(").and_then(|r| r.strip_suffix(')')) {
            return Some(px(limit).map(Track::FitContent).unwrap_or(Track::Auto));
        }
        if matches!(t.as_str(), "auto" | "min-content" | "max-content" | "fit-content") {
            return Some(Track::Auto);
        }
        parse_len(&t, em, rem).map(Track::Len)
    };
    let mut out = Vec::new();
    for part in split_spaces(v) {
        if part.starts_with('[') {
            continue;
        }
        if let Some(inner) = part.strip_prefix("repeat(").and_then(|r| r.strip_suffix(')')) {
            let args = split_args(inner);
            let (Some(count), Some(what)) = (args.first(), args.get(1)) else { continue };
            if count == "auto-fill" || count == "auto-fit" {
                // Counted out when laid out, from the size's fixed part.
                let size = split_spaces(what).into_iter().find(|t| !t.starts_with('[')).unwrap_or_default();
                let (min, stretch) = match size.strip_prefix("minmax(").and_then(|r| r.strip_suffix(')')) {
                    Some(r) => {
                        let a = split_args(r);
                        let max = a.get(1).map(|m| m.trim().to_ascii_lowercase()).unwrap_or_default();
                        let min = a.first().and_then(|m| px(m)).or_else(|| px(&max)).unwrap_or(0.0);
                        (min, max.ends_with("fr") || max == "auto")
                    }
                    None => (px(&size).unwrap_or(0.0), false),
                };
                if min > 0.0 {
                    out.push(Track::AutoFill { min, stretch, fit: count == "auto-fit" });
                }
                continue;
            }
            let n: usize = count.parse().unwrap_or(1).clamp(1, 256);
            let inner_tracks: Vec<Track> = split_spaces(what).iter().filter(|t| !t.starts_with('[')).filter_map(|t| one(t)).collect();
            for _ in 0..n {
                out.extend(inner_tracks.iter().copied());
            }
        } else if let Some(t) = one(&part) {
            out.push(t);
        }
    }
    out
}

/// A `grid-row-start`-like value.
fn grid_line(v: &str) -> GridLine {
    let words: Vec<&str> = v.split_whitespace().collect();
    if words.iter().any(|w| w.eq_ignore_ascii_case("span")) {
        let n = words.iter().find_map(|w| w.parse::<i32>().ok()).unwrap_or(1);
        return GridLine::Span(n.clamp(1, 1000) as u16);
    }
    if let Some(n) = words.iter().find_map(|w| w.parse::<i32>().ok()).filter(|n| *n != 0) {
        return GridLine::Line(n.clamp(-1000, 1000));
    }
    match words.first() {
        Some(w) if !w.eq_ignore_ascii_case("auto") => {
            let name = w.strip_suffix("-start").or_else(|| w.strip_suffix("-end")).unwrap_or(w);
            GridLine::Area(name.into())
        }
        _ => GridLine::Auto,
    }
}

/// `start / end` (`grid-row`, `grid-column`): a lone name stands for both ends.
fn grid_lines(v: &str) -> [GridLine; 2] {
    let mut parts = v.split('/').map(str::trim);
    let a = grid_line(parts.next().unwrap_or(""));
    let b = match parts.next() {
        Some(e) => grid_line(e),
        None if matches!(a, GridLine::Area(_)) => a.clone(),
        None => GridLine::Auto,
    };
    [a, b]
}

fn parse_align(v: &str) -> Option<AlignItems> {
    Some(match v.trim_start_matches("safe ").trim_start_matches("unsafe ").trim_start_matches("legacy ").trim() {
        "center" => AlignItems::Center,
        "flex-start" | "start" | "self-start" | "left" => AlignItems::Start,
        "baseline" | "first baseline" => AlignItems::Baseline,
        "flex-end" | "end" | "self-end" | "right" => AlignItems::End,
        "last baseline" => AlignItems::LastBaseline,
        "stretch" | "normal" | "legacy" => AlignItems::Stretch,
        _ => return None,
    })
}

/// The rows part of `grid-template`: area strings, each with its row's size after it.
fn template_rows(s: &mut Style, v: &str, em: f32, rem: f32) {
    if !v.contains(['"', '\'']) {
        s.rows = tracks(v, em, rem);
        s.areas.clear();
        return;
    }
    s.areas = area_rows(v);
    s.rows.clear();
    // What follows each string, up to the next, is its row's size.
    let mut rest = v;
    while let Some(start) = rest.find(['"', '\'']) {
        let q = rest[start..].chars().next().unwrap_or('"');
        let after = &rest[start + 1..];
        let Some(end) = after.find(q) else { break };
        let tail = &after[end + 1..];
        let size = &tail[..tail.find(['"', '\'']).unwrap_or(tail.len())];
        s.rows.push(tracks(size, em, rem).first().copied().unwrap_or(Track::Auto));
        rest = tail;
    }
}

/// Expands 1–4 values to top, right, bottom, left.
fn four<T: Copy>(v: &[T]) -> Option<[T; 4]> {
    Some(match v.len() {
        1 => [v[0]; 4],
        2 => [v[0], v[1], v[0], v[1]],
        3 => [v[0], v[1], v[2], v[1]],
        4 => [v[0], v[1], v[2], v[3]],
        _ => return None,
    })
}

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

/// Logical properties as physical ones, for horizontal, left-to-right text:
/// (name, [(physical name, which of the value's two parts)]).
pub(crate) fn logical(name: &str) -> Option<Vec<(String, usize)>> {
    let one = |p: &str| Some(vec![(p.to_string(), 0)]);
    match name {
        "inline-size" => return one("width"),
        "block-size" => return one("height"),
        "min-inline-size" => return one("min-width"),
        "max-inline-size" => return one("max-width"),
        "min-block-size" => return one("min-height"),
        "max-block-size" => return one("max-height"),
        _ => {}
    }
    let (head, rest) = ["margin", "padding", "inset", "border"].iter().find_map(|h| name.strip_prefix(h).map(|r| (*h, r)))?;
    let rest = rest.strip_prefix('-')?;
    let (axis, tail) = rest.split_once('-').unwrap_or((rest, ""));
    let (start, end) = match axis {
        "inline" => ("left", "right"),
        "block" => ("top", "bottom"),
        _ => return None,
    };
    let (sides, tail) = match tail.split_once('-') {
        Some(("start", t)) => (vec![(start, 0)], t),
        Some(("end", t)) => (vec![(end, 0)], t),
        _ if tail == "start" => (vec![(start, 0)], ""),
        _ if tail == "end" => (vec![(end, 0)], ""),
        // Both sides: `margin-inline: a b` is start then end; a border's value goes to both.
        _ if head == "border" => (vec![(start, 0), (end, 0)], tail),
        _ if tail.is_empty() => (vec![(start, 0), (end, 1)], ""),
        _ => return None,
    };
    let phys = |side: &str| match head {
        "inset" => side.to_string(),
        _ if tail.is_empty() => format!("{head}-{side}"),
        _ => format!("{head}-{side}-{tail}"),
    };
    Some(sides.into_iter().map(|(side, k)| (phys(side), k)).collect())
}

/// Applies one declaration to `s` (whose inherited values come from `parent`).
fn apply(s: &mut Style, d: &Decl, parent: &Style, rem: f32) {
    // `currentColor` inside colour functions: the element's colour (its parent's, for `color` itself).
    crate::color::set_current(if d.name == "color" { parent.color } else { s.color });
    FONT_UNITS.with(|u| u.set(font_units(if d.name == "font-size" || d.name == "font" { parent.family } else { s.family })));
    if let Some(targets) = logical(&d.name) {
        let parts = split_spaces(d.value.trim());
        let two = targets.iter().any(|t| t.1 == 1);
        for (name, k) in targets {
            let value = if two { parts.get(k).or(parts.first()).cloned().unwrap_or_default() } else { d.value.clone() };
            apply(s, &Decl { name, value, important: d.important }, parent, rem);
        }
        return;
    }
    let v = d.value.trim();
    // Math functions (calc(), min(), round()…), worked out to plain values where they can be.
    let worked;
    let v = if crate::cssmath::has_math(v) {
        let em = if matches!(d.name.as_str(), "font-size" | "font") { parent.font_size } else { s.font_size };
        let (vw, vh) = VIEWPORT.with(|v| v.get());
        worked = crate::cssmath::computed(&d.name, v, crate::cssmath::Rel { em: em as f64, rem: rem as f64, vw: vw as f64, vh: vh as f64 });
        match &worked {
            Some(w) => w.as_str(),
            None if crate::cssmath::valid(&d.name, v) => v,
            None => return,
        }
    } else {
        v
    };
    let lower = v.to_ascii_lowercase();
    if lower == "inherit" {
        inherit_one(s, &d.name, parent);
        return;
    }
    let em = s.font_size;
    let len = |x: &str| parse_len(x, em, rem);
    if d.name.starts_with("padding") {
        s.padding_set = true;
    }
    match d.name.as_str() {
        "display" => {
            s.inline_level = matches!(lower.as_str(), "inline-table" | "inline-flex" | "inline-grid");
            s.contents = lower == "contents";
            s.flow_root = lower == "flow-root";
            s.table_section = match lower.as_str() {
                "table-header-group" => 1,
                "table-footer-group" => 2,
                _ => 0,
            };
            s.display = match lower.as_str() {
                "none" => Display::None,
                "table-column" => Display::TableColumn,
                "table-column-group" => Display::TableColumnGroup,
                "inline" | "contents" | "math" | "inline math" => Display::Inline,
                "inline-block" => Display::InlineBlock,
                "list-item" => Display::ListItem,
                "flex" | "inline-flex" | "-webkit-box" | "-webkit-flex" => Display::Flex,
                "grid" | "inline-grid" => Display::Grid,
                "table" | "inline-table" => Display::Table,
                "table-row-group" | "table-header-group" | "table-footer-group" => Display::TableRowGroup,
                "table-row" => Display::TableRow,
                "table-cell" => Display::TableCell,
                "table-caption" => Display::TableCaption,
                _ => Display::Block,
            }
        }
        "color" => {
            if let Some(c) = parse_color(v) {
                s.color = c
            }
        }
        "background-color" if lower == "currentcolor" => s.background = s.color,
        "background-color" => {
            if let Some(c) = parse_color(v) {
                s.background = c
            }
        }
        "background" => {
            // Every part is reset, then set from what's given.
            if !apply_bg_shorthand(s, v, em, rem) {
                if let Some(c) = split_spaces(v).iter().rev().find_map(|p| parse_color(p)) {
                    s.background = c;
                }
            }
        }
        "background-image" | "background-repeat" | "background-position" | "background-size" | "background-origin" | "background-clip" | "background-attachment" => {
            apply_bg_list(s, &d.name, v, &lower, em, rem);
        }
        "font-size" => {
            if let Some(px) = font_size(v, parent.font_size, rem) {
                // Keep the line-height ratio when only the size changes.
                let ratio = s.line_height / s.font_size;
                s.font_size = px;
                s.line_height = px * ratio;
                s.size_kw = size_kw(v, parent.size_kw);
            }
        }
        "font-weight" => {
            if let Some(w) = weight(v, parent.weight) {
                s.weight = w
            }
        }
        "font-style" => s.italic = lower == "italic" || lower == "oblique",
        "font-family" => {
            if let Some(f) = family_of(v) {
                s.family = f;
                s.mono_generic = just_monospace(v);
            }
        }
        "font" => {
            // [style] [weight] size[/line-height] family
            let parts = split_spaces(v);
            let Some(size_at) = parts.iter().position(|p| font_size(p.split('/').next().unwrap_or(""), parent.font_size, rem).is_some() && p.chars().next().map(|c| c.is_ascii_digit() || c == '.').unwrap_or(false))
            else {
                return;
            };
            s.italic = false;
            s.weight = 400;
            for p in &parts[..size_at] {
                match p.to_ascii_lowercase().as_str() {
                    "italic" | "oblique" => s.italic = true,
                    w => {
                        if let Some(w) = weight(w, parent.weight) {
                            s.weight = w
                        }
                    }
                }
            }
            let (size, lh) = parts[size_at].split_once('/').map(|(a, b)| (a, Some(b))).unwrap_or((&parts[size_at], None));
            if let Some(px) = font_size(size, parent.font_size, rem) {
                s.font_size = px;
                s.line_height = px * 1.25;
                s.size_kw = size_kw(size, parent.size_kw);
            }
            if let Some(lh) = lh.and_then(|l| line_height(l, s.font_size, rem)) {
                s.line_height = lh;
            }
            let family = parts[size_at + 1..].join(" ");
            if let Some(f) = family_of(&family) {
                s.family = f;
                s.mono_generic = just_monospace(&family);
            }
        }
        "line-height" => {
            if let Some(lh) = line_height(v, s.font_size, rem) {
                s.line_height = lh
            }
        }
        "text-align" => {
            s.align = match lower.as_str() {
                "center" | "-webkit-center" => Align::Center,
                "right" | "end" | "-webkit-right" => Align::Right,
                "justify" | "justify-all" => Align::Justify,
                _ => Align::Left,
            };
            s.align_logical = match lower.as_str() {
                "start" => Some(true),
                "end" => Some(false),
                _ => None,
            };
            // (match-parent: the parent's, its start or end made left or right by its direction.)
            if lower == "match-parent" {
                s.align = parent.text_align();
                s.align_logical = None;
            }
            s.align_last = (lower == "justify-all").then_some(Align::Justify);
            s.align_last_logical = None;
        }
        "direction" => {
            if matches!(lower.as_str(), "ltr" | "rtl") {
                s.rtl = lower == "rtl";
            }
        }
        "word-spacing" => {
            if lower == "normal" {
                s.word_spacing = Len::Px(0.0);
            } else if let Some(l) = len(v).filter(|l| *l != Len::Auto) {
                // (A percentage is of the font size, kept so each element resolves its own.)
                s.word_spacing = l;
            }
        }
        "text-indent" => {
            if let Some(l) = split_spaces(v).first().and_then(|p| len(p)).filter(|l| *l != Len::Auto) {
                s.indent = l;
            }
        }
        "text-justify" => s.justify_none = lower == "none",
        "unicode-bidi" => s.bidi_plaintext = lower == "plaintext",
        "hanging-punctuation" => s.hang_first = lower.split_whitespace().any(|w| w == "first"),
        "text-align-last" => {
            s.align_last = match lower.as_str() {
                "center" => Some(Align::Center),
                "right" | "end" => Some(Align::Right),
                "left" | "start" => Some(Align::Left),
                "justify" => Some(Align::Justify),
                _ => None,
            };
            s.align_last_logical = match lower.as_str() {
                "start" => Some(true),
                "end" => Some(false),
                _ => None,
            };
        }
        "overflow-wrap" | "word-wrap" => {
            s.break_words = matches!(lower.as_str(), "break-word" | "anywhere");
            s.wrap_anywhere = lower == "anywhere";
        }
        "line-break" => {
            s.line_break = match lower.as_str() {
                "strict" => 1,
                "loose" => 2,
                "anywhere" => 3,
                _ => 0,
            }
        }
        "word-break" => {
            s.break_all = lower == "break-all";
            s.keep_all = lower == "keep-all";
            if lower == "break-word" {
                s.break_words = true;
            }
        }
        "white-space" => {
            s.break_spaces = lower == "break-spaces";
            s.space = match lower.as_str() {
                "pre" => Space::Pre,
                "pre-wrap" | "pre-line" | "break-spaces" => Space::PreWrap,
                "nowrap" => Space::NoWrap,
                _ => Space::Normal,
            }
        }
        "list-style-type" | "list-style" => {
            for p in lower.split_whitespace() {
                s.list = match p {
                    "disc" => ListStyle::Disc,
                    "circle" => ListStyle::Circle,
                    "square" => ListStyle::Square,
                    "decimal" | "decimal-leading-zero" | "lower-alpha" | "upper-alpha" | "lower-roman" | "upper-roman" | "lower-latin" | "upper-latin" => {
                        ListStyle::Decimal
                    }
                    "none" => ListStyle::None,
                    _ => continue,
                };
            }
        }
        "text-transform" => {
            s.transform = match lower.as_str() {
                "uppercase" => Transform::Upper,
                "lowercase" => Transform::Lower,
                "capitalize" => Transform::Capitalize,
                _ => Transform::None,
            }
        }
        "text-decoration" | "text-decoration-line" => {
            s.underline = lower.contains("underline");
            s.strike = lower.contains("line-through");
        }
        "visibility" => s.hidden = lower == "hidden" || lower == "collapse",
        name if SVG_PROPS.contains(&name) => {
            let name = SVG_PROPS[SVG_PROPS.iter().position(|n| *n == name).unwrap_or(0)];
            let mut list: Vec<SvgProp> = s.svg.as_ref().map(|l| l.iter().filter(|p| p.name != name).cloned().collect()).unwrap_or_default();
            list.push(SvgProp { name, value: v.into(), own: true });
            s.svg = Some(Rc::new(list));
        }
        "box-sizing" => s.border_box = lower == "border-box",
        "caption-side" => s.caption_bottom = lower == "bottom",
        "table-layout" => s.table_fixed = lower == "fixed",
        "empty-cells" => s.empty_cells_hide = lower == "hide",
        "border-collapse" => s.border_collapse = lower == "collapse",
        "z-index" => s.z_index = lower.trim().parse::<i32>().ok(),
        "transition-property" | "transition-duration" | "transition-delay" | "transition-timing-function" => {
            let mut t = s.transitions.as_deref().cloned().unwrap_or_default();
            let parts = split_args(&lower);
            match d.name.as_str() {
                "transition-property" => t.props = parts,
                "transition-duration" => t.durations = parts.iter().map(|p| time(p).unwrap_or(0.0).max(0.0)).collect(),
                "transition-delay" => t.delays = parts.iter().map(|p| time(p).unwrap_or(0.0)).collect(),
                _ => t.timing = parts,
            }
            s.transitions = Some(Rc::new(t));
        }
        "animation" => {
            // (Only times, numbers, keywords, names and timing functions: anything else is invalid.)
            if split_spaces(&d.value.replace(',', " ")).iter().any(|w| w.contains('(') && !timing_fn(&w.to_ascii_lowercase())) {
                return;
            }
            let a = parse_animation_shorthand(&d.value);
            // (Its timings stay even when it names none: a later `animation-name` may name one.)
            s.animations = (a.names.iter().any(|n| n != "none") || split_spaces(&d.value).len() > 1).then(|| Rc::new(a));
        }
        "animation-name" | "animation-duration" | "animation-delay" | "animation-iteration-count" | "animation-direction" | "animation-fill-mode" | "animation-play-state"
        | "animation-timing-function" => {
            // A name is an identifier or a string (`none` for none).
            let ident = |n: &str| {
                let n = n.trim();
                let quoted = n.len() >= 2 && (n.starts_with('"') && n.ends_with('"') || n.starts_with('\'') && n.ends_with('\''));
                let first = n.trim_start_matches('-').chars().next();
                quoted || (first.is_some_and(|c| c.is_alphabetic() || c == '_' || !c.is_ascii()) && n.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_' || !c.is_ascii()))
            };
            if d.name == "animation-name" && !split_args(&d.value).iter().all(|n| ident(n)) {
                return;
            }
            let mut a = s.animations.as_deref().cloned().unwrap_or_default();
            let parts = split_args(&lower);
            match d.name.as_str() {
                "animation-name" => a.names = split_args(&d.value).into_iter().map(|n| n.trim_matches(|c| c == '"' || c == '\'').to_string()).collect(),
                "animation-duration" => a.durations = parts.iter().map(|p| time(p).unwrap_or(0.0).max(0.0)).collect(),
                "animation-delay" => a.delays = parts.iter().map(|p| time(p).unwrap_or(0.0)).collect(),
                "animation-iteration-count" => a.counts = parts.iter().map(|p| if p == "infinite" { f32::INFINITY } else { p.parse().unwrap_or(1.0) }).collect(),
                "animation-direction" => a.directions = parts,
                "animation-fill-mode" => a.fills = parts,
                "animation-play-state" => a.paused = parts.iter().map(|p| p == "paused").collect(),
                _ => a.timing = parts,
            }
            s.animations = Some(Rc::new(a));
        }
        "transition" => {
            let mut t = Transitions { props: Vec::new(), durations: Vec::new(), delays: Vec::new(), timing: Vec::new() };
            for one in split_args(&lower) {
                let (mut prop, mut times, mut timing) = ("all".to_string(), Vec::new(), "ease".to_string());
                for w in split_spaces(&one) {
                    if let Some(x) = time(&w) {
                        times.push(x);
                    } else if timing_fn(&w) {
                        timing = w;
                    } else if w != "normal" && w != "allow-discrete" {
                        prop = w;
                    }
                }
                t.props.push(prop);
                t.durations.push(times.first().copied().unwrap_or(0.0).max(0.0));
                t.delays.push(times.get(1).copied().unwrap_or(0.0));
                t.timing.push(timing);
            }
            s.transitions = (!t.props.is_empty()).then(|| Rc::new(t));
        }
        "object-fit" => {
            s.object_fit = match lower.trim() {
                "contain" => Fit::Contain,
                "cover" => Fit::Cover,
                "none" => Fit::None,
                "scale-down" => Fit::ScaleDown,
                _ => Fit::Fill,
            }
        }
        "object-position" => {
            let (mut x, mut y) = (None, None);
            let mut rest = Vec::new();
            for p in split_spaces(&lower) {
                match p.as_str() {
                    "left" => x = Some(Len::Pct(0.0)),
                    "right" => x = Some(Len::Pct(100.0)),
                    "top" => y = Some(Len::Pct(0.0)),
                    "bottom" => y = Some(Len::Pct(100.0)),
                    "center" => rest.push(Len::Pct(50.0)),
                    p => rest.extend(len(p)),
                }
            }
            let mut rest = rest.into_iter();
            let x = x.or_else(|| rest.next()).unwrap_or(Len::Pct(50.0));
            let y = y.or_else(|| rest.next()).unwrap_or(Len::Pct(50.0));
            s.object_pos = (x, y);
        }
        "aspect-ratio" => {
            let auto = lower.split_whitespace().any(|w| w == "auto");
            let rest = lower.replace("auto", "");
            let mut nums = rest.split('/').map(|p| p.trim().parse::<f32>().ok());
            s.aspect = match (nums.next().flatten(), nums.next(), nums.next()) {
                (Some(w), None, None) if w > 0.0 => Some((w, auto)),
                (Some(w), Some(Some(h)), None) if w > 0.0 && h > 0.0 => Some((w / h, auto)),
                _ => None,
            };
        }
        "border-spacing" => {
            let parts: Vec<f32> = split_spaces(v).iter().filter_map(|p| len(p)).map(|l| l.resolve(0.0).max(0.0)).collect();
            match parts[..] {
                [a] => s.border_spacing = (a, a),
                [a, b] => s.border_spacing = (a, b),
                _ => {}
            }
        }
        "appearance" | "-webkit-appearance" | "-moz-appearance" => s.plain = lower.trim() == "none",
        "mask" | "mask-image" | "-webkit-mask" | "-webkit-mask-image" | "mask-size" | "-webkit-mask-size" | "mask-position" | "-webkit-mask-position" | "mask-repeat" | "-webkit-mask-repeat" => {
            // Parsed as background layers are, without disturbing the background.
            let (bg, color) = (s.bg.take(), s.background);
            s.bg = s.mask.take();
            match d.name.trim_start_matches("-webkit-") {
                "mask" => {
                    s.bg = None;
                    apply_bg_shorthand(s, v, em, rem);
                }
                name => apply_bg_list(s, &name.replace("mask", "background"), v, &lower, em, rem),
            }
            s.mask = s.bg.take();
            (s.bg, s.background) = (bg, color);
            if matches!(d.name.trim_start_matches("-webkit-"), "mask" | "mask-image") {
                s.masked = lower.contains("url(") || lower.contains("gradient(");
            }
        }
        "opacity" => {
            let t = lower.trim();
            let v = match t.strip_suffix('%') {
                Some(p) => p.trim().parse::<f32>().ok().map(|p| p / 100.0),
                None => t.parse::<f32>().ok(),
            };
            if let Some(v) = v {
                s.opacity = v.clamp(0.0, 1.0);
            }
        }
        "overflow" | "overflow-x" | "overflow-y" => {
            let kw = |w: &str| match w {
                "visible" => Some(0),
                "hidden" => Some(1),
                "clip" => Some(2),
                "scroll" => Some(3),
                "auto" | "overlay" => Some(4),
                _ => None,
            };
            let words: Vec<u8> = lower.split_whitespace().map(kw).collect::<Option<Vec<u8>>>().unwrap_or_default();
            match (d.name.as_str(), words.as_slice()) {
                ("overflow", [a]) => s.overflow_xy = [*a, *a],
                ("overflow", [a, b]) => s.overflow_xy = [*a, *b],
                ("overflow-x", [a]) => s.overflow_xy[0] = *a,
                ("overflow-y", [a]) => s.overflow_xy[1] = *a,
                _ => return,
            }
            // (Visible or clip beside a scrolling side computes to auto or hidden.)
            let [x, y] = s.overflow_xy;
            let fix = |a: u8, b: u8| if matches!(b, 1 | 3 | 4) { match a { 0 => 4, 2 => 1, a => a } } else { a };
            s.overflow_xy = [fix(x, y), fix(y, x)];
            s.overflow_clip = s.overflow_xy != [0, 0];
        }
        "translate" => {
            let parts: Vec<&str> = lower.split_whitespace().collect();
            s.translate_own = match parts.as_slice() {
                ["none"] => None,
                [x] => len(x).map(|x| (x, Len::Px(0.0))),
                [x, y, ..] => len(x).zip(len(y)),
                _ => None,
            };
        }
        "transform-origin" => {
            if let Some(o) = origin(&lower, em, rem) {
                s.transform_origin = o;
            }
        }
        "rotate" => {
            let words: Vec<&str> = lower.split_whitespace().collect();
            // `<angle>`, `x|y|z <angle>` or `<x> <y> <z> <angle>` (either way round): as rotate3d().
            let (axis, a): (Vec<&str>, Option<&str>) = match words.as_slice() {
                [first, rest @ ..] if angle(first).is_some() && !rest.is_empty() => (rest.to_vec(), Some(*first)),
                [rest @ .., last] => (rest.to_vec(), Some(*last)),
                [] => (Vec::new(), None),
            };
            let axis = match axis.as_slice() {
                [] | ["z"] => Some("0,0,1".to_string()),
                ["x"] => Some("1,0,0".to_string()),
                ["y"] => Some("0,1,0".to_string()),
                [x, y, z] => Some(format!("{x},{y},{z}")),
                _ => None,
            };
            s.rotate = if lower == "none" {
                None
            } else {
                match (axis, a) {
                    (Some(axis), Some(a)) => transform_ops(&format!("rotate3d({axis},{a})"), em, rem).and_then(|o| o.first().copied()).or(s.rotate),
                    _ => s.rotate,
                }
            };
        }
        "scale" => {
            let nums: Vec<f32> = lower
                .split_whitespace()
                .filter_map(|w| w.strip_suffix('%').and_then(|p| p.parse::<f32>().ok()).map(|p| p / 100.0).or_else(|| w.parse().ok()))
                .collect();
            s.scale = match nums.as_slice() {
                _ if lower == "none" => None,
                [x] => Some((*x, *x)),
                [x, y, ..] => Some((*x, *y)),
                _ => s.scale,
            };
        }
        "transform" if transform_ops(&lower, em, rem).is_some_and(|ops| ops.iter().any(|o| !matches!(o, TOp::Translate(..)))) => {
            // More than a move: kept as the list, for painting.
            s.translate = None;
            s.xform = transform_ops(&lower, em, rem).map(Rc::from);
        }
        "transform" => {
            s.xform = None;
            // Only moves: added up into one.
            s.translate = transform_ops(&lower, em, rem).filter(|ops| !ops.is_empty()).map(|ops| {
                let add = |a: Len, b: Len| match (a, b) {
                    (Len::Px(x), Len::Px(y)) => Len::Px(x + y),
                    (Len::Pct(x), Len::Pct(y)) => Len::Pct(x + y),
                    (a, b) => {
                        let parts = |l: Len| match l {
                            Len::Px(v) => (v, 0.0),
                            Len::Pct(p) => (0.0, p),
                            Len::Mix(v, p) => (v, p),
                            Len::Auto => (0.0, 0.0),
                        };
                        let ((x1, p1), (x2, p2)) = (parts(a), parts(b));
                        Len::Mix(x1 + x2, p1 + p2)
                    }
                };
                ops.iter().fold((Len::Px(0.0), Len::Px(0.0)), |(x, y), o| match o {
                    TOp::Translate(dx, dy) => (add(x, *dx), add(y, *dy)),
                    _ => (x, y),
                })
            });
        }
        "min-width" => {
            if let Some(kw) = sizing_kw(&lower) {
                (s.min_width, s.min_kw) = (Len::Auto, Some(kw));
            } else if let Some(l) = len(v) {
                (s.min_width, s.min_kw) = (l, None);
            }
        }
        "min-height" => {
            if let Some(l) = len(v) {
                s.min_height = l
            }
        }
        "flex-direction" => {
            s.column = lower.starts_with("column");
            s.reverse = lower.ends_with("reverse");
        }
        "flex-wrap" => s.wrap = lower.starts_with("wrap"),
        "align-content" => {
            s.align_content = match lower.trim_start_matches("safe ").trim_start_matches("unsafe ") {
                "flex-start" | "start" => AlignContent::Start,
                "flex-end" | "end" => AlignContent::End,
                "center" => AlignContent::Center,
                "space-between" => AlignContent::Between,
                "space-around" => AlignContent::Around,
                "space-evenly" => AlignContent::Evenly,
                "normal" | "stretch" => AlignContent::Stretch,
                _ => s.align_content,
            }
        }
        "flex-flow" => {
            for p in lower.split_whitespace() {
                match p {
                    "row" | "row-reverse" | "column" | "column-reverse" => {
                        s.column = p.starts_with("column");
                        s.reverse = p.ends_with("reverse");
                    }
                    "wrap" | "wrap-reverse" => s.wrap = true,
                    "nowrap" => s.wrap = false,
                    _ => {}
                }
            }
        }
        "justify-content" => {
            s.justify = match lower.trim_start_matches("safe ").trim_start_matches("unsafe ") {
                "center" => Justify::Center,
                "flex-end" | "end" | "right" => Justify::End,
                "space-between" => Justify::Between,
                "space-around" => Justify::Around,
                "space-evenly" => Justify::Evenly,
                _ => Justify::Start,
            }
        }
        "align-items" | "align-self" => {
            if d.name == "align-self" && lower == "auto" {
                s.align_self = None;
            }
            let a = parse_align(&lower).filter(|_| !matches!(lower.as_str(), "left" | "right"));
            if let Some(a) = a {
                if d.name == "align-items" {
                    s.align_items = a;
                } else {
                    s.align_self = Some(a);
                }
            }
        }
        "gap" | "grid-gap" => {
            let parts = split_spaces(v);
            let r = parts.first().and_then(|p| len(p)).map(gap_parts);
            let c = parts.get(1).and_then(|p| len(p)).map(gap_parts).or(r);
            if let (Some(r), Some(c)) = (r, c) {
                (s.row_gap, s.gap_pct[0]) = r;
                (s.column_gap, s.gap_pct[1]) = c;
            }
        }
        "row-gap" | "grid-row-gap" => {
            if let Some(l) = len(v) {
                (s.row_gap, s.gap_pct[0]) = gap_parts(l);
            }
        }
        "column-gap" | "grid-column-gap" => {
            if let Some(l) = len(v) {
                (s.column_gap, s.gap_pct[1]) = gap_parts(l);
            }
        }
        "flex-grow" => s.grow = v.parse().unwrap_or(s.grow),
        "flex-shrink" => s.shrink = v.parse().unwrap_or(s.shrink),
        "flex-basis" => {
            if let Some(l) = len(v).or((lower == "content").then_some(Len::Auto)) {
                s.basis = l
            }
        }
        "flex" => {
            // none | auto | <grow> [<shrink>] [<basis>]
            match lower.as_str() {
                "none" => (s.grow, s.shrink, s.basis) = (0.0, 0.0, Len::Auto),
                "auto" => (s.grow, s.shrink, s.basis) = (1.0, 1.0, Len::Auto),
                "initial" => (s.grow, s.shrink, s.basis) = (0.0, 1.0, Len::Auto),
                _ => {
                    let parts = split_spaces(v);
                    let nums: Vec<f32> = parts.iter().map_while(|p| p.parse::<f32>().ok()).collect();
                    s.grow = nums.first().copied().unwrap_or(1.0);
                    s.shrink = nums.get(1).copied().unwrap_or(1.0);
                    s.basis = parts.get(nums.len()).and_then(|p| len(p)).unwrap_or(if nums.is_empty() { Len::Auto } else { Len::Px(0.0) });
                    if nums.is_empty() && parts.len() == 1 {
                        s.grow = 1.0;
                    }
                }
            }
        }
        "order" => s.order = v.parse().unwrap_or(0),
        "grid-template-columns" => s.columns = tracks(v, em, rem),
        "grid-template-rows" => s.rows = tracks(v, em, rem),
        "grid-template-areas" => s.areas = area_rows(v),
        "grid-auto-rows" => s.auto_rows = tracks(v, em, rem),
        "grid-auto-columns" => s.auto_columns = tracks(v, em, rem),
        "grid-auto-flow" => {
            s.flow_column = lower.contains("column");
            s.dense = lower.contains("dense");
        }
        "grid-template" | "grid" => {
            // rows / columns (with area strings among the rows), or for `grid`,
            // `auto-flow` on the side that grows.
            s.columns.clear();
            s.rows.clear();
            s.areas.clear();
            if d.name == "grid" {
                s.auto_rows.clear();
                s.auto_columns.clear();
                s.flow_column = false;
                s.dense = false;
            }
            let (rows, cols) = match v.rsplit_once('/') {
                Some((r, c)) => (r.trim(), c.trim()),
                None => (v, ""),
            };
            let flow = |side: &str| side.to_ascii_lowercase().contains("auto-flow");
            let sizes = |side: &str| side.split_whitespace().filter(|w| !w.eq_ignore_ascii_case("auto-flow") && !w.eq_ignore_ascii_case("dense")).collect::<Vec<_>>().join(" ");
            if d.name == "grid" && flow(rows) {
                s.dense = rows.to_ascii_lowercase().contains("dense");
                s.auto_rows = tracks(&sizes(rows), em, rem);
                s.columns = tracks(cols, em, rem);
            } else if d.name == "grid" && flow(cols) {
                s.flow_column = true;
                s.dense = cols.to_ascii_lowercase().contains("dense");
                s.auto_columns = tracks(&sizes(cols), em, rem);
                s.rows = tracks(rows, em, rem);
            } else if !lower.trim().eq_ignore_ascii_case("none") {
                template_rows(s, rows, em, rem);
                s.columns = tracks(cols, em, rem);
            }
        }
        "grid-area" => {
            let parts: Vec<GridLine> = v.split('/').map(|p| grid_line(p.trim())).collect();
            // row-start / column-start / row-end / column-end; a missing one is the
            // name across from it, or auto.
            let get = |k: usize, from: usize| parts.get(k).cloned().unwrap_or_else(|| match parts.get(from) {
                Some(GridLine::Area(n)) => GridLine::Area(n.clone()),
                _ => GridLine::Auto,
            });
            let rs = parts.first().cloned().unwrap_or_default();
            let cs = get(1, 0);
            let ce = parts.get(3).cloned().unwrap_or_else(|| if matches!(cs, GridLine::Area(_)) { cs.clone() } else { GridLine::Auto });
            s.grid_row = [rs, get(2, 0)];
            s.grid_column = [cs, ce];
        }
        "grid-row" => s.grid_row = grid_lines(v),
        "grid-column" => s.grid_column = grid_lines(v),
        "grid-row-start" => s.grid_row[0] = grid_line(v),
        "grid-row-end" => s.grid_row[1] = grid_line(v),
        "grid-column-start" => s.grid_column[0] = grid_line(v),
        "grid-column-end" => s.grid_column[1] = grid_line(v),
        "justify-items" => {
            if let Some(a) = parse_align(&lower) {
                s.justify_items = a;
            }
        }
        "justify-self" => s.justify_self = parse_align(&lower),
        "place-content" => {
            let mut w = v.split_whitespace();
            let a = w.next().unwrap_or("").to_string();
            let j = w.next().map(str::to_string).unwrap_or_else(|| a.clone());
            apply(s, &Decl { name: "align-content".into(), value: a, important: d.important }, parent, rem);
            apply(s, &Decl { name: "justify-content".into(), value: j, important: d.important }, parent, rem);
        }
        "place-items" | "place-self" => {
            let mut w = lower.split_whitespace();
            let a = w.next().and_then(parse_align);
            let j = w.next().map(parse_align).unwrap_or(a);
            if d.name == "place-items" {
                if let Some(a) = a {
                    s.align_items = a;
                }
                if let Some(j) = j {
                    s.justify_items = j;
                }
            } else {
                s.align_self = a;
                s.justify_self = j;
            }
        }
        "position" => {
            s.position = match lower.as_str() {
                "relative" => Position::Relative,
                "sticky" | "-webkit-sticky" => Position::Sticky,
                "absolute" => Position::Absolute,
                "fixed" => Position::Fixed,
                _ => Position::Static,
            }
        }
        "top" | "right" | "bottom" | "left" => {
            let i = ["top", "right", "bottom", "left"].iter().position(|x| *x == d.name).unwrap_or(0);
            if let Some(l) = len(v) {
                s.inset[i] = l;
            }
        }
        "inset" => {
            let vals: Option<Vec<Len>> = split_spaces(v).iter().map(|p| len(p)).collect();
            if let Some(f) = vals.as_deref().and_then(four) {
                s.inset = f;
            }
        }
        "clip" => s.clipped = lower.starts_with("rect"),
        "clip-path" => s.clipped = lower.starts_with("inset(50%") || lower.starts_with("inset(100%") || lower.starts_with("circle(0"),
        "content" => s.content = Some(v.to_string()),
        "float" => {
            s.float = match lower.as_str() {
                "left" | "inline-start" => Float::Left,
                "right" | "inline-end" => Float::Right,
                _ => Float::None,
            }
        }
        "clear" => {
            s.clear = match lower.as_str() {
                "left" | "inline-start" => Clear::Left,
                "right" | "inline-end" => Clear::Right,
                "both" => Clear::Both,
                _ => Clear::None,
            }
        }
        "vertical-align" => {
            s.raise = 0.0;
            s.valign = match lower.as_str() {
                "super" => VAlign::Super,
                "sub" => VAlign::Sub,
                "top" => VAlign::Top,
                "bottom" => VAlign::Bottom,
                "text-top" => VAlign::TextTop,
                "text-bottom" => VAlign::TextBottom,
                "middle" => VAlign::Middle,
                other => {
                    // A length, or a percentage of the line height.
                    if let Some(l) = len(other) {
                        s.raise = l.resolve(s.line_height);
                    }
                    VAlign::Baseline
                }
            }
        }
        "border-radius" => {
            if let Some(l) = split_spaces(v).first().and_then(|p| len(p)) {
                s.radius = l;
            }
        }
        "height" => {
            let kw = sizing_kw(&lower);
            if kw.is_some() {
                s.height = Len::Auto;
                s.height_kw = kw;
            } else if let Some(l) = len(v) {
                s.height = l;
                s.height_kw = None;
            }
        }
        "width" => {
            let kw = sizing_kw(&lower);
            if kw.is_some() {
                s.width = Len::Auto;
                s.width_kw = kw;
            } else if let Some(l) = len(v) {
                s.width = l;
                s.width_kw = None;
            }
        }
        "contain" => {
            let words: Vec<&str> = lower.split_whitespace().collect();
            s.contain_size = words.iter().any(|w| matches!(*w, "size" | "strict"));
        }
        "contain-intrinsic-size" => {
            let px = |p: &str| match len(p) {
                Some(Len::Px(v)) if v >= 0.0 => Some(Some(v)),
                _ if p == "none" => Some(None),
                _ => None,
            };
            let parts: Vec<&str> = lower.split_whitespace().filter(|p| *p != "auto").collect();
            let vals: Option<Vec<Option<f32>>> = parts.iter().map(|p| px(p)).collect();
            match vals.as_deref() {
                Some([a]) => s.intrinsic_size = (*a, *a),
                Some([a, b]) => s.intrinsic_size = (*a, *b),
                _ => {}
            }
        }
        // (Negative sizes are invalid: the declaration is ignored.)
        "max-width" => {
            if let Some(kw) = sizing_kw(&lower) {
                (s.max_width, s.max_kw) = (Len::Auto, Some(kw));
            } else if lower == "none" {
                (s.max_width, s.max_kw) = (Len::Auto, None);
            } else if let Some(l) = len(v).filter(|l| !negative(*l)) {
                (s.max_width, s.max_kw) = (l, None);
            }
        }
        "max-height" => {
            let kw = matches!(sizing_kw(&lower), Some(Sizing::Min | Sizing::Max | Sizing::Fit));
            s.max_height = if lower == "none" || kw { Len::Auto } else { len(v).filter(|l| !negative(*l)).unwrap_or(s.max_height) };
            s.max_height_content = kw;
        }
        "margin" | "padding" => {
            let vals: Option<Vec<Len>> = split_spaces(v).iter().map(|p| len(p)).collect();
            if let Some(four) = vals.as_deref().and_then(four) {
                if d.name == "margin" {
                    s.margin = four;
                } else {
                    s.padding = four;
                }
            }
        }
        "border" => {
            if let Some((w, c, st)) = border(v, em, rem) {
                s.border_spec = [w; 4];
                s.border_color = [c.unwrap_or(s.color); 4];
                s.border_current = [c.is_none(); 4];
                s.border_style = [st; 4];
            }
        }
        "border-width" => {
            let vals: Option<Vec<f32>> = split_spaces(v).iter().map(|p| border_len(&p.to_ascii_lowercase(), em, rem)).collect();
            if let Some(four) = vals.as_deref().and_then(four) {
                s.border_spec = four;
            }
        }
        "border-style" => {
            let vals: Option<Vec<BorderStyle>> = split_spaces(&lower).iter().map(|p| BorderStyle::parse(p)).collect();
            if let Some(four) = vals.as_deref().and_then(four) {
                s.border_style = four;
            }
        }
        "border-color" => {
            let vals: Option<Vec<Option<Color>>> = split_spaces(v).iter().map(|p| if p.eq_ignore_ascii_case("currentcolor") { Some(None) } else { parse_color(p).map(Some) }).collect();
            if let Some(four) = vals.as_deref().and_then(four) {
                s.border_color = four.map(|c| c.unwrap_or(s.color));
                s.border_current = four.map(|c| c.is_none());
            }
        }
        name => {
            // margin-*, padding-*, border-* and border-*-width / -style / -color, by side.
            let (kind, rest) = if let Some(r) = name.strip_prefix("margin-") {
                (0, r)
            } else if let Some(r) = name.strip_prefix("padding-") {
                (1, r)
            } else if let Some(r) = name.strip_prefix("border-") {
                (2, r)
            } else {
                return;
            };
            let (side, part) = rest.split_once('-').unwrap_or((rest, ""));
            let Some(i) = SIDES.iter().position(|x| *x == side) else { return };
            match (kind, part) {
                (0, "") => {
                    if let Some(l) = len(v) {
                        s.margin[i] = l;
                    }
                }
                (1, "") => {
                    if let Some(l) = len(v) {
                        s.padding[i] = l;
                    }
                }
                (2, "") => {
                    if let Some((w, c, st)) = border(v, em, rem) {
                        s.border_spec[i] = w;
                        s.border_color[i] = c.unwrap_or(s.color);
                        s.border_current[i] = c.is_none();
                        s.border_style[i] = st;
                    }
                }
                (2, "width") => {
                    if let Some(w) = border_len(&lower, em, rem) {
                        s.border_spec[i] = w;
                    }
                }
                (2, "style") => {
                    if let Some(st) = BorderStyle::parse(&lower) {
                        s.border_style[i] = st;
                    }
                }
                (2, "color") => {
                    if lower == "currentcolor" {
                        s.border_current[i] = true;
                    } else if let Some(c) = parse_color(v) {
                        s.border_color[i] = c;
                        s.border_current[i] = false;
                    }
                }
                _ => {}
            }
        }
    }
}

fn inherit_one(s: &mut Style, name: &str, p: &Style) {
    match name {
        "color" => s.color = p.color,
        "font-size" => {
            s.font_size = p.font_size;
            s.size_kw = p.size_kw;
        }
        "font-weight" => s.weight = p.weight,
        "font-family" => {
            s.family = p.family;
            s.mono_generic = p.mono_generic;
        }
        "line-height" => s.line_height = p.line_height,
        "background-color" | "background" => s.background = p.background,
        "vertical-align" => {
            s.valign = p.valign;
            s.raise = p.raise;
        }
        // (Lengths inherit as computed: a percentage stays one.)
        "width" => {
            s.width = p.width;
            s.width_kw = p.width_kw;
        }
        "height" => {
            s.height = p.height;
            s.height_kw = p.height_kw;
        }
        "min-width" => s.min_width = p.min_width,
        "max-width" => s.max_width = p.max_width,
        "min-height" => s.min_height = p.min_height,
        "max-height" => {
            s.max_height = p.max_height;
            s.max_height_content = p.max_height_content;
        }
        "margin" => s.margin = p.margin,
        "margin-top" => s.margin[0] = p.margin[0],
        "margin-right" => s.margin[1] = p.margin[1],
        "margin-bottom" => s.margin[2] = p.margin[2],
        "margin-left" => s.margin[3] = p.margin[3],
        "padding" => s.padding = p.padding,
        "padding-top" => s.padding[0] = p.padding[0],
        "padding-right" => s.padding[1] = p.padding[1],
        "padding-bottom" => s.padding[2] = p.padding[2],
        "padding-left" => s.padding[3] = p.padding[3],
        "top" => s.inset[0] = p.inset[0],
        "right" => s.inset[1] = p.inset[1],
        "bottom" => s.inset[2] = p.inset[2],
        "left" => s.inset[3] = p.inset[3],
        "position" => s.position = p.position,
        "float" => s.float = p.float,
        "clear" => s.clear = p.clear,
        "text-align" => {
            s.align = p.align;
            s.align_logical = p.align_logical;
        }
        "direction" => s.rtl = p.rtl,
        "white-space" => s.space = p.space,
        "font-style" => s.italic = p.italic,
        "opacity" => s.opacity = p.opacity,
        "z-index" => s.z_index = p.z_index,
        "box-sizing" => s.border_box = p.border_box,
        "border-color" => s.border_color = p.border_color,
        "border-style" => s.border_style = p.border_style,
        "border-width" => s.border_width = p.border_width,
        _ => {}
    }
}

impl Style {
    /// `text-align` with `start` and `end` resolved by the direction.
    /// text-align-last, left or right for a paragraph that's right to left (`rtl`) or not.
    pub fn align_last_for(&self, rtl: bool) -> Option<Align> {
        match self.align_last_logical {
            Some(start) if start != rtl => Some(Align::Left),
            Some(_) => Some(Align::Right),
            None => self.align_last,
        }
    }

    pub fn text_align(&self) -> Align {
        match self.align_logical {
            Some(start) if start != self.rtl => Align::Left,
            Some(_) => Align::Right,
            None => self.align,
        }
    }
}

/// Whether the first letter with a direction in `n`'s text is right to left (dir=auto).
fn first_strong_rtl(dom: &Dom, n: NodeId) -> Option<bool> {
    for &c in dom.children(n) {
        match &dom.nodes[c as usize].data {
            Data::Text(t) => {
                for ch in t.chars() {
                    let u = ch as u32;
                    if matches!(u, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF) {
                        return Some(true);
                    }
                    if ch.is_alphabetic() {
                        return Some(false);
                    }
                }
            }
            Data::Element { .. } => {
                let tag = dom.tag(c).unwrap_or("");
                if matches!(tag, "script" | "style" | "textarea" | "bdi") || dom.attr(c, "dir").is_some() {
                    continue;
                }
                if let Some(d) = first_strong_rtl(dom, c) {
                    return Some(d);
                }
            }
            _ => {}
        }
    }
    None
}

/// What an element starts with before its own rules: inherited properties
/// from the parent, everything else at its initial value.
pub(crate) fn inherited(p: &Style) -> Style {
    Style {
        color: p.color,
        font_size: p.font_size,
        size_kw: p.size_kw,
        mono_generic: p.mono_generic,
        break_words: p.break_words,
        break_all: p.break_all,
        wrap_anywhere: p.wrap_anywhere,
        keep_all: p.keep_all,
        break_spaces: p.break_spaces,
        line_break: p.line_break,
        weight: p.weight,
        italic: p.italic,
        family: p.family,
        line_height: p.line_height,
        align: p.align,
        word_spacing: p.word_spacing,
        indent: p.indent,
        hang_first: p.hang_first,
        justify_none: p.justify_none,
        align_last: p.align_last,
        align_last_logical: p.align_last_logical,
        align_logical: p.align_logical,
        rtl: p.rtl,
        space: p.space,
        list: p.list,
        transform: p.transform,
        hidden: p.hidden,
        vars: p.vars.clone(),
        // `stop-color` doesn't inherit; the rest do, no longer as this element's own.
        svg: p.svg.as_ref().map(|v| if v.iter().any(|x| x.own || x.name == "stop-color") { Rc::new(v.iter().filter(|x| x.name != "stop-color").map(|x| SvgProp { own: false, ..x.clone() }).collect()) } else { v.clone() }),
        caption_bottom: p.caption_bottom,
        border_spacing: p.border_spacing,
        border_collapse: p.border_collapse,
        empty_cells_hide: p.empty_cells_hide,
        ..Style::default()
    }
}

// ----------------------------------------------------------- matching

fn element(dom: &Dom, id: NodeId) -> Option<(&str, &[(Box<str>, String)])> {
    match &dom.nodes[id as usize].data {
        Data::Element { name, attrs } => Some((name, attrs)),
        _ => None,
    }
}

fn attr<'a>(attrs: &'a [(Box<str>, String)], key: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| &**k == key).map(|(_, v)| v.as_str())
}

/// Whether an element is its parent's first (or last) element child.
fn edge_child(dom: &Dom, id: NodeId, last: bool) -> bool {
    let p = dom.parent(id);
    if p == id {
        return true;
    }
    let kids = dom.children(p);
    let is_el = |x: &&NodeId| element(dom, **x).is_some();
    let edge = if last { kids.iter().rev().find(is_el) } else { kids.iter().find(is_el) }.copied();
    edge == Some(id)
}

fn element_siblings(dom: &Dom, id: NodeId) -> Vec<NodeId> {
    let p = dom.parent(id);
    if p == id {
        return vec![id];
    }
    dom.children(p).iter().copied().filter(|&c| element(dom, c).is_some()).collect()
}

/// Whether an element is an HTML one, for type selectors' case: the HTML
/// parser's elements are (it lower-cases their names); `createElementNS` and
/// XML documents record a namespace.
fn is_html(dom: &Dom, id: NodeId) -> bool {
    dom.ns.get(&id).is_none_or(|(ns, _)| ns.as_deref() == Some("http://www.w3.org/1999/xhtml"))
}

/// A node's parent in its own tree, in a composed copy (a slotted node's is its host).
fn sel_up(dom: &Dom, id: NodeId) -> NodeId {
    match dom.shadow.sel_parent.get(&id) {
        Some(&h) => h,
        None => dom.parent(id),
    }
}

fn matches_compound(dom: &Dom, id: NodeId, c: &Compound) -> bool {
    let Some((tag, attrs)) = element(dom, id) else { return false };
    if let Some(t) = &c.tag {
        if t != tag && !(t.eq_ignore_ascii_case(tag) && is_html(dom, id)) {
            return false;
        }
    }
    if let Some(want) = &c.id {
        if attr(attrs, "id") != Some(want.as_str()) {
            return false;
        }
    }
    if !c.classes.is_empty() {
        let classes = attr(attrs, "class").unwrap_or("");
        if !c.classes.iter().all(|w| classes.split_ascii_whitespace().any(|x| x == w)) {
            return false;
        }
    }
    for (name, op) in &c.attrs {
        let Some(v) = attr(attrs, name) else { return false };
        let ok = match op {
            AttrOp::Exists => true,
            AttrOp::Equals(x) => v == x,
            AttrOp::Word(x) => v.split_ascii_whitespace().any(|w| w == x),
            AttrOp::Prefix(x) => !x.is_empty() && v.starts_with(x.as_str()),
            AttrOp::Suffix(x) => !x.is_empty() && v.ends_with(x.as_str()),
            AttrOp::Contains(x) => !x.is_empty() && v.contains(x.as_str()),
            AttrOp::Dash(x) => v == x || v.starts_with(&format!("{x}-")),
        };
        if !ok {
            return false;
        }
    }
    for p in &c.pseudos {
        let ok = match p {
            Pseudo::Nth(a, b, from_end, of_type) => {
                // Its position among its element siblings (of its type), counted from either end.
                let p = dom.parent(id);
                let pos = if p == id {
                    1
                } else {
                    let kids = dom.children(p);
                    let counts = |&x: &NodeId| element(dom, x).is_some_and(|(t, _)| !*of_type || t == tag);
                    let before = |it: &mut dyn Iterator<Item = &NodeId>| {
                        let mut n = 1;
                        for x in it {
                            if *x == id {
                                break;
                            }
                            if counts(x) {
                                n += 1;
                            }
                        }
                        n
                    };
                    if *from_end { before(&mut kids.iter().rev()) } else { before(&mut kids.iter()) }
                };
                css::nth_matches(*a, *b, pos)
            }
            Pseudo::Not(list) => !list.iter().any(|s| matches(dom, id, s)),
            Pseudo::Is(list, _) => list.iter().any(|s| matches(dom, id, s)),
            Pseudo::Lang(ranges) => {
                // The nearest lang attribute (xml:lang counts too) says.
                let mut at = id;
                let lang = loop {
                    if let Some((_, a)) = element(dom, at) {
                        if let Some(l) = attr(a, "lang").or_else(|| attr(a, "xml:lang")) {
                            break Some(l.to_ascii_lowercase());
                        }
                    }
                    // (Through a shadow root to its host; a slotted element by its own tree.)
                    let p = sel_up(dom, at);
                    if p == at {
                        match dom.shadow.hosts.get(&at) {
                            Some(&h) => at = h,
                            None => break None,
                        }
                        continue;
                    }
                    at = p;
                };
                lang.is_some_and(|l| ranges.iter().any(|r| l == *r || l.starts_with(r.as_str()) && l.as_bytes().get(r.len()) == Some(&b'-') || r == "*"))
            }
            Pseudo::Never => false,
            Pseudo::Hover => attr(attrs, css::STATE_HOVER).is_some(),
            Pseudo::Focus => attr(attrs, css::STATE_FOCUS).is_some(),
            Pseudo::FocusWithin => attr(attrs, css::STATE_FOCUS_WITHIN).is_some(),
            Pseudo::Target => attr(attrs, css::STATE_TARGET).is_some(),
            Pseudo::Checked => match tag {
                "input" => dom.checked(id),
                "option" => {
                    // In a single-choice select with nothing chosen, the option it shows.
                    dom.selected(id) || {
                        let p = dom.parent(id);
                        let sel = if dom.tag(p) == Some("optgroup") { dom.parent(p) } else { p };
                        dom.tag(sel) == Some("select") && dom.attr(sel, "multiple").is_none() && crate::forms::selected_option(dom, sel) == Some(id)
                    }
                }
                _ => false,
            },
            Pseudo::Disabled => attr(attrs, "disabled").is_some(),
            Pseudo::Enabled => attr(attrs, "disabled").is_none(),
            Pseudo::Root => tag == "html",
            Pseudo::Scope => QUERY_SCOPE.with(|s| s.get()).map_or(tag == "html", |s| s == id),
            Pseudo::Link => (tag == "a" || tag == "area") && attr(attrs, "href").is_some(),
            Pseudo::FirstChild => edge_child(dom, id, false),
            Pseudo::LastChild => edge_child(dom, id, true),
            Pseudo::OnlyChild => edge_child(dom, id, false) && edge_child(dom, id, true),
            Pseudo::Empty => dom.children(id).iter().all(|&k| match &dom.nodes[k as usize].data {
                Data::Text(t) => t.is_empty(),
                Data::Comment(_) | Data::Pi { .. } => true,
                _ => false,
            }),
            Pseudo::Host(arg) => dom.shadow.host_scope.contains_key(&id) && arg.as_ref().is_none_or(|l| l.iter().any(|s| matches(dom, id, s))),
            Pseudo::HostContext(l) => {
                dom.shadow.host_scope.contains_key(&id) && {
                    let mut n = id;
                    loop {
                        if element(dom, n).is_some() && l.iter().any(|s| matches(dom, n, s)) {
                            break true;
                        }
                        let p = sel_up(dom, n);
                        if p == n {
                            break false;
                        }
                        n = p;
                    }
                }
            }
            Pseudo::Slotted => dom.shadow.sel_parent.contains_key(&id),
        };
        if !ok {
            return false;
        }
    }
    true
}

pub fn matches(dom: &Dom, id: NodeId, sel: &css::Selector) -> bool {
    matches_from(dom, id, &sel.parts, 0, None)
}

/// Each element's own id, classes and tag name as a 64-bit filter, and each
/// of a selector's compounds the same way: an element whose filter lacks a
/// compound's bits can't match it.
type Masks<'a> = (&'a [u64], &'a [u64]);

fn matches_from(dom: &Dom, id: NodeId, parts: &[(Compound, Combinator)], k: usize, masks: Option<Masks>) -> bool {
    if let Some((own, want)) = masks {
        if let (Some(&o), Some(&w)) = (own.get(id as usize), want.get(k)) {
            if o & w != w {
                return false;
            }
        }
    }
    if !matches_compound(dom, id, &parts[k].0) {
        return false;
    }
    if k + 1 == parts.len() {
        return true;
    }
    let comb = parts[k].1;
    match comb {
        Combinator::Child | Combinator::Descendant => {
            // In a composed tree, selectors go by each tree's own parents and
            // leave a shadow tree only for its host (`:host`), or from a
            // slotted element to its slot (`::slotted`).
            let shadowy = !dom.shadow.host_scope.is_empty();
            let slotted = shadowy && parts[k].0.pseudos.iter().any(|x| matches!(x, Pseudo::Slotted));
            let mut p = if shadowy && !slotted { sel_up(dom, id) } else { dom.parent(id) };
            let mut from = id;
            loop {
                if p == from || element(dom, p).is_none() {
                    return false;
                }
                if shadowy && !(slotted && from == id) && dom.shadow.scope_of(p) != dom.shadow.scope_of(from) {
                    let host = parts[k + 1].0.pseudos.iter().any(|x| matches!(x, Pseudo::Host(_) | Pseudo::HostContext(_)));
                    return host && matches_from(dom, p, parts, k + 1, masks);
                }
                if matches_from(dom, p, parts, k + 1, masks) {
                    return true;
                }
                if comb == Combinator::Child {
                    return false;
                }
                let next = if shadowy { sel_up(dom, p) } else { dom.parent(p) };
                if next == p {
                    return false;
                }
                from = p;
                p = next;
            }
        }
        Combinator::Next | Combinator::Later => {
            let sibs = element_siblings(dom, id);
            let at = sibs.iter().position(|&s| s == id).unwrap_or(0);
            if comb == Combinator::Next {
                at > 0 && matches_from(dom, sibs[at - 1], parts, k + 1, masks)
            } else {
                sibs[..at].iter().any(|&s| matches_from(dom, s, parts, k + 1, masks))
            }
        }
    }
}

/// Every node's style (text nodes get their parent's), plus the styles of
/// `::before` / `::after` boxes, stored after the nodes' and found through
/// `before` / `after`.
pub struct Styled {
    pub styles: Vec<Style>,
    pub before: HashMap<NodeId, NodeId>,
    pub after: HashMap<NodeId, NodeId>,
    /// Block containers' `::first-letter` styles.
    pub first_letter: HashMap<NodeId, NodeId>,
}

/// Where to look a rule's selector up: by the subject's id, a class, its
/// tag, an attribute it needs, or anywhere.
fn bucket(sel: &css::Selector) -> (usize, String) {
    let c = &sel.parts[0].0;
    if let Some(id) = &c.id {
        (0, id.clone())
    } else if let Some(cl) = c.classes.first() {
        (1, cl.clone())
    } else if let Some(t) = &c.tag {
        (2, t.to_ascii_lowercase())
    } else if let Some((name, _)) = c.attrs.first() {
        (4, name.to_ascii_lowercase())
    } else {
        (3, String::new())
    }
}

/// A 256-bit Bloom filter of the ids, classes and tag names on an element's
/// ancestors, so a selector that needs an ancestor none of them could be is
/// turned down without walking up the tree.
type Bloom = [u64; 4];

/// The filter that lets everything through (for elements not in the tree).
const BLOOM_ALL: Bloom = [u64::MAX; 4];

/// The two filter bits for an id (kind 0), class (1) or tag name (2). Case
/// is folded, which only lets more through.
fn feature_bits(kind: u8, s: &str) -> (u8, u8) {
    let mut h: u32 = 0x811c_9dc5 ^ kind as u32;
    for b in s.bytes() {
        h = (h ^ b.to_ascii_lowercase() as u32).wrapping_mul(0x0100_0193);
    }
    (h as u8, (h >> 11) as u8)
}

fn bloom_add(b: &mut Bloom, (x, y): (u8, u8)) {
    b[(x >> 6) as usize] |= 1 << (x & 63);
    b[(y >> 6) as usize] |= 1 << (y & 63);
}

fn bloom_has(b: &Bloom, (x, y): (u8, u8)) -> bool {
    b[(x >> 6) as usize] & (1 << (x & 63)) != 0 && b[(y >> 6) as usize] & (1 << (y & 63)) != 0
}

/// Adds an element's own id, classes and tag name to a filter.
fn bloom_element(b: &mut Bloom, tag: &str, attrs: &[(Box<str>, String)]) {
    bloom_add(b, feature_bits(2, tag));
    if let Some(i) = attr(attrs, "id") {
        bloom_add(b, feature_bits(0, i));
    }
    for cl in attr(attrs, "class").unwrap_or("").split_ascii_whitespace() {
        bloom_add(b, feature_bits(1, cl));
    }
}

fn mask_add(m: &mut u64, (x, y): (u8, u8)) {
    *m |= 1 << (x & 63) | 1 << (y & 63);
}

/// An element's own filter (see [`Masks`]).
fn own_mask(tag: &str, attrs: &[(Box<str>, String)]) -> u64 {
    let mut m = 0;
    mask_add(&mut m, feature_bits(2, tag));
    if let Some(i) = attr(attrs, "id") {
        mask_add(&mut m, feature_bits(0, i));
    }
    for cl in attr(attrs, "class").unwrap_or("").split_ascii_whitespace() {
        mask_add(&mut m, feature_bits(1, cl));
    }
    m
}

/// A compound's filter: the bits an element matching it must have.
fn compound_mask(c: &Compound) -> u64 {
    let mut m = 0;
    if let Some(t) = &c.tag {
        mask_add(&mut m, feature_bits(2, t));
    }
    if let Some(i) = &c.id {
        mask_add(&mut m, feature_bits(0, i));
    }
    for cl in &c.classes {
        mask_add(&mut m, feature_bits(1, cl));
    }
    m
}

/// Every node's ancestor filter, from the document down (nodes outside the
/// tree let everything through), and each element's own filter.
fn ancestor_blooms(dom: &Dom) -> (Vec<Bloom>, Vec<u64>) {
    let mut out = vec![BLOOM_ALL; dom.nodes.len()];
    let mut own = vec![u64::MAX; dom.nodes.len()];
    if dom.nodes.is_empty() {
        return (out, own);
    }
    out[0] = [0; 4];
    let mut stack: Vec<NodeId> = vec![0];
    while let Some(n) = stack.pop() {
        let mut b = out[n as usize];
        if let Some((tag, attrs)) = element(dom, n) {
            bloom_element(&mut b, tag, attrs);
            own[n as usize] = own_mask(tag, attrs);
        }
        for &c in dom.children(n) {
            if (c as usize) < out.len() && c != n {
                out[c as usize] = b;
                stack.push(c);
            }
        }
    }
    (out, own)
}

/// The filter bits a selector's ancestors must have: those of each compound
/// reached through a child or descendant combinator (its ids, classes and
/// tag name; a sibling combinator's compound needn't be an ancestor).
fn ancestor_needs(sel: &css::Selector) -> Box<[(u8, u8)]> {
    let mut out = Vec::new();
    for k in 0..sel.parts.len().saturating_sub(1) {
        if matches!(sel.parts[k].1, Combinator::Child | Combinator::Descendant) {
            let c = &sel.parts[k + 1].0;
            if let Some(t) = &c.tag {
                out.push(feature_bits(2, t));
            }
            if let Some(i) = &c.id {
                out.push(feature_bits(0, i));
            }
            out.extend(c.classes.iter().map(|cl| feature_bits(1, cl)));
        }
    }
    out.into_boxed_slice()
}

thread_local! {
    /// The element a script's query runs on, which `:scope` matches.
    pub static QUERY_SCOPE: std::cell::Cell<Option<NodeId>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with `:scope` meaning `scope`.
pub fn with_scope<T>(scope: Option<NodeId>, f: impl FnOnce() -> T) -> T {
    let prev = QUERY_SCOPE.with(|s| s.replace(scope));
    let r = f();
    QUERY_SCOPE.with(|s| s.set(prev));
    r
}

/// (origin, order, rule, selector, the selector's index in `needs`)
type Entry = (u8, usize, usize, usize, u32);

/// The selectors in these sheets (and the UA's) that depend on `:hover`,
/// so a page knows when the pointer moving needs a new layout.
pub fn hover_selectors(author_css: &[String], env: &Env) -> Vec<css::Selector> {
    fn has(c: &Compound) -> bool {
        c.pseudos.iter().any(|p| match p {
            Pseudo::Hover => true,
            Pseudo::Not(list) | Pseudo::Is(list, _) => list.iter().any(|s| s.parts.iter().any(|(c, _)| has(c))),
            _ => false,
        })
    }
    let mut out = Vec::new();
    for text in std::iter::once(UA).chain(author_css.iter().map(String::as_str)) {
        if !text.contains(":hover") {
            continue;
        }
        for r in css::parse_stylesheet(text) {
            if r.media.iter().all(|m| css::media_applies(m, env)) {
                out.extend(r.selectors.into_iter().filter(|s| s.parts.iter().any(|(c, _)| has(c))));
            }
        }
    }
    out
}

pub fn compute(dom: &Dom, author_css: &[String], env: &Env) -> Styled {
    Cascade::new(author_css, env).compute(dom)
}

/// [`compute`] for a composed tree: the document's sheets, then each shadow
/// tree's (with that tree's scope).
pub fn compute_scoped(dom: &Dom, author_css: &[String], scoped: &[(String, u32)], env: &Env) -> Styled {
    Cascade::with_scoped(author_css, scoped, env).compute(dom)
}

/// What [`Cascade::style_of`] has worked out so far, for as long as the document stays as it is.
pub struct Memo {
    styles: HashMap<NodeId, Rc<Style>, volant_js::interp::FxBuild>,
    /// Each element's filter for what's inside it: its own ancestors' and itself.
    blooms: HashMap<NodeId, Bloom, volant_js::interp::FxBuild>,
    /// The root element's font size.
    rem: f32,
}

impl Default for Memo {
    fn default() -> Memo {
        Memo { styles: HashMap::default(), blooms: HashMap::default(), rem: 16.0 }
    }
}

impl Memo {
    /// The filter for an element's ancestors.
    fn bloom(&mut self, dom: &Dom, id: NodeId) -> Bloom {
        let mut up = Vec::new();
        let (mut at, mut b) = (id, [0; 4]);
        loop {
            let p = dom.parent(at);
            if p == at {
                break;
            }
            if let Some(known) = self.blooms.get(&p) {
                b = *known;
                break;
            }
            up.push(p);
            at = p;
        }
        for n in up.into_iter().rev() {
            if let Some((tag, attrs)) = element(dom, n) {
                bloom_element(&mut b, tag, attrs);
            }
            self.blooms.insert(n, b);
        }
        b
    }
}

/// A document's style rules, parsed and indexed once so they can style the
/// whole tree or (for `getComputedStyle`) just one element and its ancestors.
pub struct Cascade {
    rules: Vec<Rule>,
    origins: Vec<u8>,
    /// Each rule's tree scope: 0, the document's; others a shadow tree's.
    scopes: Vec<u32>,
    /// Selectors by id, class, tag name, anywhere, and attribute name.
    index: [HashMap<String, Vec<Entry>>; 5],
    /// What each selector's ancestors need (see [`ancestor_needs`]).
    needs: Vec<Box<[(u8, u8)]>>,
    /// Each selector's compounds' filters (see [`Masks`]).
    masks: Vec<Box<[u64]>>,
    /// Each rule's place in the order of cascade layers (rules in no layer last).
    layers: Vec<u16>,
    viewport: (f32, f32),
    /// The selectors, indexed likewise, of the rules that set transitions or animations.
    moving: [HashMap<String, Vec<Entry>>; 5],
    /// `@keyframes` by name (the last of a name wins).
    pub keyframes: HashMap<String, Rc<css::Keyframes>>,
}

/// The place of each rule's cascade layer in the order of layers: layers rank in
/// the order they're first declared, a layer's sublayers before its own rules,
/// and rules in no layer after every layer.
fn layer_ranks(rules: &[Rule]) -> Vec<u16> {
    if rules.iter().all(|r| r.layer.is_empty()) {
        return vec![0; rules.len()];
    }
    let mut seen: Vec<&str> = Vec::new();
    for r in rules {
        // A layer's parents are declared with it.
        let mut at = 0;
        loop {
            let end = r.layer[at..].find('.').map(|k| at + k).unwrap_or(r.layer.len());
            let path = &r.layer[..end];
            if !path.is_empty() && !seen.contains(&path) {
                seen.push(path);
            }
            if end == r.layer.len() {
                break;
            }
            at = end + 1;
        }
    }
    fn visit<'a>(path: &'a str, seen: &[&'a str], ranks: &mut HashMap<&'a str, u16>) {
        for &child in seen {
            let parent = child.rfind('.').map(|k| &child[..k]).unwrap_or("");
            if parent == path && child != path {
                visit(child, seen, ranks);
            }
        }
        let n = ranks.len() as u16;
        ranks.insert(path, n);
    }
    let mut ranks = HashMap::new();
    visit("", &seen, &mut ranks);
    rules.iter().map(|r| ranks.get(&*r.layer).copied().unwrap_or(0)).collect()
}

impl Cascade {
pub fn new(author_css: &[String], env: &Env) -> Cascade {
    Cascade::with_scoped(author_css, &[], env)
}

/// The document's sheets and shadow trees' (each with its tree's scope).
pub fn with_scoped(author_css: &[String], scoped: &[(String, u32)], env: &Env) -> Cascade {
    // Origin 0: user agent; 1: author sheets (in order), then inline styles.
    // Rules whose @media doesn't apply are dropped up front. (The user
    // agent's rules apply in every tree.)
    let mut rules: Vec<Rule> = Vec::new();
    let mut origins: Vec<u8> = Vec::new();
    let mut scopes: Vec<u32> = Vec::new();
    for (origin, text, scope) in std::iter::once((0u8, UA, 0u32)).chain(author_css.iter().map(|c| (1u8, c.as_str(), 0))).chain(scoped.iter().map(|(c, t)| (1u8, c.as_str(), *t))) {
        for r in css::parse_stylesheet(text) {
            if r.media.iter().all(|m| css::media_applies(m, env)) {
                rules.push(r);
                origins.push(origin);
                scopes.push(scope);
            }
        }
    }
    let mut index: [HashMap<String, Vec<Entry>>; 5] = Default::default();
    let mut moving: [HashMap<String, Vec<Entry>>; 5] = Default::default();
    let mut needs = Vec::new();
    let mut masks = Vec::new();
    for (ri, r) in rules.iter().enumerate() {
        let moves = r.decls.iter().any(|d| {
            let name = d.name.strip_prefix("-webkit-").unwrap_or(&d.name);
            name.starts_with("animation") || (name.starts_with("transition") && (d.value.contains("var(") || d.value.bytes().any(|b| b.is_ascii_digit() && b != b'0')))
        });
        for (si, sel) in r.selectors.iter().enumerate() {
            let (kind, key) = bucket(sel);
            let entry = (origins[ri], ri, ri, si, needs.len() as u32);
            if moves && sel.element.is_none() {
                moving[kind].entry(key.clone()).or_default().push(entry);
            }
            index[kind].entry(key).or_default().push(entry);
            needs.push(ancestor_needs(sel));
            masks.push(sel.parts.iter().map(|(c, _)| compound_mask(c)).collect());
        }
    }
    let layers = layer_ranks(&rules);
    let keyframes = rules.iter().filter_map(|r| r.keyframes.clone()).map(|k| (k.name.clone(), k)).collect();
    Cascade { rules, origins, scopes, index, needs, masks, layers, viewport: (env.width, env.height), moving, keyframes }
}

/// Applies the keyframes the element's animations have settled on (see
/// [`Anim::settled_frame`]): over its other declarations, but not `!important` ones.
fn animate(&self, s: &mut Style, found: &[((bool, u8, u16, (u16, u16, u16), usize), &Decl)], parent: &Style, rem: f32) {
    let Some(list) = s.animations.clone() else { return };
    for a in list.each() {
        let (Some(k), Some(at)) = (self.keyframes.get(a.name), a.settled_frame()) else { continue };
        let vars = s.vars.clone();
        // (A property missing from the first or last keyframe runs from or to the element's own value.)
        let own = |name: &str| {
            let v = found.iter().rev().find(|(_, d)| d.name == name).map(|(_, d)| d.value.clone());
            // (Or the property's starting value, where it's one that moves.)
            let neutral = match name {
                "translate" => Some("0px"),
                "rotate" => Some("0deg"),
                "scale" | "opacity" => Some("1"),
                "transform" => Some("none"),
                _ => None,
            };
            match v {
                Some(v) if !(v.trim() == "none" && neutral.is_some()) => Some(v),
                _ => neutral.map(str::to_string),
            }
        };
        let decls: Vec<Decl> = k
            .between(at, |timing, t| ease(timing.unwrap_or(a.timing), t), own)
            .into_iter()
            .map(|(name, lo, hi, t)| {
                let value = if t == 0.0 {
                    lo
                } else if t == 1.0 {
                    hi
                } else {
                    let (lo, hi) = comparable(&name, &lo, &hi);
                    mix_values(&lo, &hi, t)
                };
                Decl { name, value, important: false }
            })
            .collect();
        for d in &decls {
            // (Animations can't change animations, transitions or custom properties here.)
            if d.name.starts_with("animation") || d.name.starts_with("transition") || d.name.starts_with("--") || found.iter().any(|((imp, ..), f)| *imp && f.name == d.name) {
                continue;
            }
            if d.value.contains("var(") {
                if let Some(value) = substitute(&d.value, &vars, 0) {
                    apply(s, &Decl { name: d.name.clone(), value, important: false }, parent, rem);
                }
            } else {
                apply(s, d, parent, rem);
            }
        }
    }
}

pub fn compute(&self, dom: &Dom) -> Styled {
    set_viewport(self.viewport.0, self.viewport.1);
    let mut styles: Vec<Style> = Vec::with_capacity(dom.nodes.len());
    let mut extra: Vec<(NodeId, PseudoElement, Style)> = Vec::new();
    let root_style = Style { display: Display::Block, ..Style::default() };
    let mut rem = 16.0;
    let (blooms, own) = ancestor_blooms(dom);
    for id in 0..dom.nodes.len() as NodeId {
        let parent_id = dom.parent(id);
        let parent = if parent_id == id || (parent_id as usize) >= styles.len() { &root_style } else { &styles[parent_id as usize] };
        let s = match element(dom, id) {
            Some((tag, attrs)) => self.element_style(dom, id, tag, attrs, &blooms[id as usize], Some(&own), parent, &mut rem, &mut extra),
            None if id == 0 => root_style.clone(),
            None => parent.clone(),
        };
        styles.push(s);
    }
    // Pseudo-element styles go after the nodes'.
    let mut out = Styled { styles, before: HashMap::new(), after: HashMap::new(), first_letter: HashMap::new() };
    for (id, el, st) in extra {
        let k = out.styles.len() as NodeId;
        out.styles.push(st);
        match el {
            PseudoElement::Before => out.before.insert(id, k),
            PseudoElement::After => out.after.insert(id, k),
            PseudoElement::FirstLetter => out.first_letter.insert(id, k),
        };
    }
    out
}

/// One node's style, styling only it and its ancestors (those not already
/// in `memo`, which keeps every style worked out here for the next call).
pub fn style_of(&self, dom: &Dom, id: NodeId, memo: &mut Memo) -> Rc<Style> {
    if let Some(s) = memo.styles.get(&id) {
        return s.clone();
    }
    set_viewport(self.viewport.0, self.viewport.1);
    let mut chain = vec![id];
    let mut at = id;
    let mut parent: Option<Rc<Style>> = None;
    loop {
        let p = dom.parent(at);
        if p == at {
            break;
        }
        if let Some(s) = memo.styles.get(&p) {
            parent = Some(s.clone());
            break;
        }
        chain.push(p);
        at = p;
    }
    let root_style = || Rc::new(Style { display: Display::Block, ..Style::default() });
    let mut rem = memo.rem;
    let mut extra = Vec::new();
    for &n in chain.iter().rev() {
        let s = match element(dom, n) {
            Some((tag, attrs)) => {
                let bloom = memo.bloom(dom, n);
                let up = parent.unwrap_or_else(root_style);
                Rc::new(self.element_style(dom, n, tag, attrs, &bloom, None, &up, &mut rem, &mut extra))
            }
            None if n == 0 => root_style(),
            None => parent.unwrap_or_else(root_style),
        };
        memo.styles.insert(n, s.clone());
        if dom.tag(n) == Some("html") {
            rem = s.font_size;
            memo.rem = rem;
        }
        parent = Some(s);
    }
    parent.unwrap_or_else(root_style)
}

/// Whether an element's style may have a transition or an animation: whether a rule that
/// sets one (or its own style attribute) applies to it.
pub fn may_move(&self, dom: &Dom, id: NodeId, memo: &mut Memo) -> bool {
    let Some((tag, attrs)) = element(dom, id) else { return false };
    if attr(attrs, "style").is_some_and(|s| s.contains("transition") || s.contains("animation")) {
        return true;
    }
    if self.moving.iter().all(|m| m.is_empty()) {
        return false;
    }
    let bloom = memo.bloom(dom, id);
    let hit = |kind: usize, key: &str| {
        self.moving[kind].get(key).is_some_and(|v| v.iter().any(|e| self.needs[e.4 as usize].iter().all(|&f| bloom_has(&bloom, f)) && matches_from(dom, id, &self.rules[e.2].selectors[e.3].parts, 0, None)))
    };
    attr(attrs, "id").is_some_and(|i| hit(0, i))
        || attr(attrs, "class").unwrap_or("").split_ascii_whitespace().any(|cl| hit(1, cl))
        || hit(2, &tag.to_ascii_lowercase())
        || hit(3, "")
        || (!self.moving[4].is_empty() && attrs.iter().any(|(k, _)| hit(4, &k.to_ascii_lowercase())))
}

#[allow(clippy::too_many_arguments)]
fn element_style(&self, dom: &Dom, id: NodeId, tag: &str, attrs: &[(Box<str>, String)], bloom: &Bloom, own: Option<&[u64]>, parent: &Style, rem_out: &mut f32, extra: &mut Vec<(NodeId, PseudoElement, Style)>) -> Style {
        let (rules, origins, index) = (&self.rules, &self.origins, &self.index);
        let mut rem = *rem_out;
        // Candidate rules: by id, each class, the tag, each attribute, and
        // the universal ones; less those whose ancestors can't be there.
        let mut cands: Vec<&Entry> = Vec::new();
        let mut add = |kind: usize, key: &str| {
            if let Some(v) = index[kind].get(key) {
                cands.extend(v.iter().filter(|e| self.needs[e.4 as usize].iter().all(|&f| bloom_has(bloom, f))));
            }
        };
        if let Some(i) = attr(attrs, "id") {
            add(0, i);
        }
        for cl in attr(attrs, "class").unwrap_or("").split_ascii_whitespace() {
            add(1, cl);
        }
        if tag.bytes().any(|b| b.is_ascii_uppercase()) {
            add(2, &tag.to_ascii_lowercase());
        } else {
            add(2, tag);
        }
        add(3, "");
        if !index[4].is_empty() {
            for (k, _) in attrs {
                if k.bytes().any(|b| b.is_ascii_uppercase()) {
                    add(4, &k.to_ascii_lowercase());
                } else {
                    add(4, k);
                }
            }
        }
        cands.sort_by_key(|e| (e.1, e.3));
        cands.dedup();
        // (important, origin, layer, specificity, order) → declaration, for the element and its pseudo-elements
        type Found<'a> = Vec<((bool, u8, u16, (u16, u16, u16), usize), &'a Decl)>;
        let (mut found, mut before, mut after, mut first_letter): (Found, Found, Found, Found) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        // Group candidates by rule: a rule applies once, at its most specific matching selector.
        let mut per_rule: Vec<(usize, Option<PseudoElement>, (u16, u16, u16))> = Vec::new();
        // A composed tree: a rule applies in its own tree (`:host` rules to
        // the tree's host, `::slotted` ones to what's in its slots).
        let shadowy = !dom.shadow.host_scope.is_empty();
        for e in &cands {
            let sel = &rules[e.2].selectors[e.3];
            if shadowy && origins[e.2] != 0 {
                let scope = self.scopes[e.2];
                let subject = &sel.parts[0].0.pseudos;
                let ok = if subject.iter().any(|x| matches!(x, Pseudo::Host(_) | Pseudo::HostContext(_))) {
                    dom.shadow.host_scope.get(&id) == Some(&scope)
                } else if subject.iter().any(|x| matches!(x, Pseudo::Slotted)) {
                    dom.shadow.scope_of(dom.parent(id)) == scope
                } else {
                    dom.shadow.scope_of(id) == scope
                };
                if !ok {
                    continue;
                }
            }
            if matches_from(dom, id, &sel.parts, 0, own.map(|o| (o, &*self.masks[e.4 as usize]))) {
                match per_rule.iter_mut().find(|(r, el, _)| *r == e.2 && *el == sel.element) {
                    Some(x) => x.2 = x.2.max(sel.specificity),
                    None => per_rule.push((e.2, sel.element, sel.specificity)),
                }
            }
        }
        for (ri, el, spec) in per_rule {
            let target = match el {
                None => &mut found,
                Some(PseudoElement::Before) => &mut before,
                Some(PseudoElement::After) => &mut after,
                Some(PseudoElement::FirstLetter) => &mut first_letter,
            };
            let layer = self.layers[ri];
            for d in &rules[ri].decls {
                // Later layers win, but for !important declarations earlier ones do.
                target.push(((d.important, origins[ri], if d.important { u16::MAX - layer } else { layer }, spec, ri), d));
            }
        }
        let inline = attr(attrs, "style").map(css::parse_declarations).unwrap_or_default();
        for (k, d) in inline.iter().enumerate() {
            found.push(((d.important, 2, 0, (u16::MAX, 0, 0), usize::MAX - inline.len() + k), d));
        }
        let mut s = inherited(&parent);
        cascade(&mut s, &mut found, &parent, rem);
        if s.animations.is_some() && !self.keyframes.is_empty() {
            self.animate(&mut s, &found, &parent, rem);
        }
        if s.clipped && matches!(s.position, Position::Absolute | Position::Fixed) {
            s.display = Display::None; // visually hidden: for screen readers only
        }
        // Flex and grid items are blocks (so vertical-align and the like don't apply).
        if matches!(parent.display, Display::Flex | Display::Grid) && matches!(s.display, Display::Inline | Display::InlineBlock) {
            s.display = Display::Block;
        }
        // Floated, positioned, flex and grid boxes are block-level (CSS 2 9.7).
        let blockify = tag == "fieldset" || s.float != Float::None || matches!(s.position, Position::Absolute | Position::Fixed) || matches!(parent.display, Display::Flex | Display::Grid);
        if blockify {
            s.inline_level = false;
            if matches!(s.display, Display::TableRowGroup | Display::TableRow | Display::TableCell | Display::TableCaption | Display::TableColumn | Display::TableColumnGroup) {
                s.display = Display::Block;
            }
        }
        // HTML's presentational hints that still matter.
        if tag == "font" {
            if let Some(c) = attr(attrs, "color").and_then(parse_color) {
                s.color = c;
            }
        }
        if attr(attrs, "align").map(|a| a.eq_ignore_ascii_case("center")).unwrap_or(false) {
            s.align = Align::Center;
        }
        // dir=auto: the direction of the first letter in it that has one (not counting
        // elements with a dir of their own).
        if attr(attrs, "dir").is_some_and(|d| d.eq_ignore_ascii_case("auto")) {
            s.rtl = first_strong_rtl(dom, id).unwrap_or(false);
        }
        // A select's arrow goes with its appearance.
        if parent.plain && attr(attrs, "class") == Some("-volant-arrow") {
            s.display = Display::None;
        }
        if tag == "html" {
            rem = s.font_size;
            // (match-parent on the root is start.)
            if found.iter().filter(|(_, d)| d.name == "text-align").max_by_key(|(k, _)| *k).is_some_and(|(_, d)| d.value.trim().eq_ignore_ascii_case("match-parent")) {
                s.align_logical = Some(true);
            }
        }
        // (A canvas's width and height are its bitmap's size, not CSS sizes.)
        if matches!(tag, "td" | "th" | "table" | "col" | "img" | "hr" | "iframe" | "video") && s.width == Len::Auto {
            if let Some(w) = attr(attrs, "width").map(str::trim) {
                if let Some(p) = w.strip_suffix('%').and_then(|p| p.trim().parse::<f32>().ok()) {
                    s.width = Len::Pct(p);
                } else if let Ok(px) = w.trim_end_matches("px").parse::<f32>() {
                    s.width = Len::Px(px);
                }
            }
        }
        if matches!(tag, "td" | "th" | "tr" | "table" | "img" | "iframe" | "video") && s.height == Len::Auto {
            if let Some(h) = attr(attrs, "height").map(str::trim) {
                if let Some(p) = h.strip_suffix('%').and_then(|p| p.trim().parse::<f32>().ok()) {
                    s.height = Len::Pct(p);
                } else if let Ok(px) = h.trim_end_matches("px").parse::<f32>() {
                    s.height = Len::Px(px);
                }
            }
        }
        // An <svg>'s percentage width and height are CSS sizes (its lengths size the picture).
        if tag == "svg" {
            let pct = |n: &str| attr(attrs, n).and_then(|v| v.trim().strip_suffix('%')?.trim().parse::<f32>().ok());
            if let (Some(p), Len::Auto, None) = (pct("width"), s.width, s.width_kw) {
                s.width = Len::Pct(p);
            }
            if let (Some(p), Len::Auto, None) = (pct("height"), s.height, s.height_kw) {
                s.height = Len::Pct(p);
            }
        }
        // bgcolor and friends, from before CSS.
        if let Some(c) = attr(attrs, "bgcolor").and_then(parse_color) {
            if s.background.a == 0 {
                s.background = c;
            }
        }
        if tag == "body" {
            if let Some(c) = attr(attrs, "text").and_then(parse_color) {
                s.color = c;
            }
        }
        if tag == "table" {
            if let Some(px) = attr(attrs, "cellpadding").and_then(|v| v.trim().parse::<f32>().ok()) {
                s.cell_padding = Some(px);
            }
            // border="N": an N px outset border, and 1px inset ones round the cells, unless CSS styled them.
            if let Some(v) = attr(attrs, "border") {
                let px = if v.trim().is_empty() { 1.0 } else { v.trim().trim_end_matches("px").parse::<f32>().unwrap_or(1.0).max(0.0) };
                if px > 0.0 {
                    s.table_border = true;
                    for i in 0..4 {
                        if s.border_style[i] == BorderStyle::None {
                            s.border_style[i] = BorderStyle::Outset;
                            s.border_width[i] = px;
                            s.border_spec[i] = px;
                        }
                    }
                }
            }
            if s.border_spacing == (2.0, 2.0) {
                if let Some(px) = attr(attrs, "cellspacing").and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok()) {
                    s.border_spacing = (px.max(0.0), px.max(0.0));
                }
            }
        }
        if matches!(tag, "td" | "th") && !s.padding_set {
            // cellpadding comes down through the row (and row group) to the cells; 1px otherwise.
            s.padding = [Len::Px(parent.cell_padding.unwrap_or(1.0)); 4];
        }
        if matches!(tag, "td" | "th") && parent.table_border {
            for i in 0..4 {
                if s.border_style[i] == BorderStyle::None {
                    s.border_style[i] = BorderStyle::Inset;
                    s.border_width[i] = 1.0;
                    s.border_spec[i] = 1.0;
                    if s.border_current[i] {
                        s.border_color[i] = Color::rgb(128, 128, 128);
                    }
                }
            }
        }
        if matches!(tag, "tr" | "tbody" | "thead" | "tfoot") {
            s.cell_padding = parent.cell_padding;
            s.table_border = parent.table_border;
        }
        if matches!(tag, "td" | "th" | "tr" | "div" | "p" | "table") {
            if let Some(a) = attr(attrs, "valign").map(|v| v.to_ascii_lowercase()) {
                if a == "middle" || a == "center" {
                    s.valign = VAlign::Middle;
                }
            }
        }
        // Raised or lowered text: its own vertical-align plus its inline ancestors'.
        let inherited_shift = if parent.display == Display::Inline { parent.shift } else { 0.0 };
        let own = match s.valign {
            VAlign::Super => -0.4 * parent.font_size,
            VAlign::Sub => 0.2 * parent.font_size,
            VAlign::Baseline => -s.raise,
            _ => 0.0,
        };
        s.shift = if s.display == Display::Inline { inherited_shift + own } else { 0.0 };
        if s.valign != VAlign::Baseline && matches!(tag, "sup" | "sub") && s.display == Display::Inline {
            // Superscripts don't make their line taller.
            s.line_height = s.line_height.min(parent.line_height);
        }
        // ::first-letter: for block containers; it can't be a block itself.
        if !first_letter.is_empty() && matches!(s.display, Display::Block | Display::ListItem | Display::InlineBlock | Display::TableCell | Display::TableCaption) {
            let mut p = inherited(&s);
            p.display = Display::Inline;
            cascade(&mut p, &mut first_letter, &s, rem);
            p.display = Display::Inline;
            p.shift = 0.0;
            extra.push((id, PseudoElement::FirstLetter, p));
        }
        for (el, list) in [(PseudoElement::Before, &mut before), (PseudoElement::After, &mut after)] {
            if list.is_empty() {
                continue;
            }
            let mut p = inherited(&s);
            p.display = Display::Inline;
            cascade(&mut p, list, &s, rem);
            if let Some(text) = p.content.as_deref().and_then(|c| content_text(c, attrs)) {
                p.content = Some(text);
                if !matches!(p.display, Display::None | Display::TableColumn | Display::TableColumnGroup) {
                    // (Block-level content makes a block; other displays are laid out inline.)
                    if (p.float != Float::None || matches!(p.position, Position::Absolute | Position::Fixed)) && !p.contents {
                        // (A float, or an absolutely positioned box, is blockified.)
                        p.display = Display::Block;
                        p.inline_level = false;
                    } else if p.display == Display::Table && !p.inline_level && !p.contents {
                        // (A table holding only text lays out as a block: the clearfix.)
                        p.display = Display::Block;
                    } else if matches!(p.display, Display::InlineBlock) || (p.inline_level && matches!(p.display, Display::Flex | Display::Grid)) {
                        // (Inline-level boxes of their own: as inline-blocks.)
                        p.display = Display::InlineBlock;
                    } else if !matches!(p.display, Display::Inline | Display::Block | Display::ListItem | Display::Flex | Display::Grid) || p.inline_level || p.contents {
                        p.display = Display::Inline;
                    }
                    p.shift = if s.display == Display::Inline { s.shift } else { 0.0 };
                    extra.push((id, el, p));
                }
            }
        }
        *rem_out = rem;
        s
}
}

/// Applies matched declarations in cascade order: custom properties first,
/// then the font size (so `em` in the same rule uses it), then the rest, each
/// with `var()` substituted.
fn cascade(s: &mut Style, found: &mut [((bool, u8, u16, (u16, u16, u16), usize), &Decl)], parent: &Style, rem: f32) {
    found.sort_by_key(|(k, _)| *k);
    let mut own: Vec<(&str, &str)> = Vec::new();
    for (_, d) in found.iter().filter(|(_, d)| d.name.starts_with("--")) {
        own.push((&d.name, &d.value));
    }
    if !own.is_empty() {
        s.vars = s.vars.with(&own);
    }
    let vars = s.vars.clone();
    fn resolved<'d>(d: &'d Decl, vars: &Vars) -> Option<std::borrow::Cow<'d, Decl>> {
        if d.value.contains("var(") {
            Some(std::borrow::Cow::Owned(Decl { name: d.name.clone(), value: substitute(&d.value, vars, 0)?, important: d.important }))
        } else {
            Some(std::borrow::Cow::Borrowed(d))
        }
    }
    let font = |n: &str| n == "font-size" || n == "font" || n == "font-family";
    for (_, d) in found.iter().filter(|(_, d)| font(&d.name)) {
        if let Some(d) = resolved(d, &vars) {
            apply(s, &d, parent, rem);
        }
    }
    // A keyword size follows the family: `medium` is 13px in plain `monospace`, 16px otherwise.
    if s.size_kw > 0.0 {
        let px = s.size_kw * if s.mono_generic { 13.0 } else { 16.0 };
        if (px - s.font_size).abs() > 0.001 {
            s.line_height *= px / s.font_size;
            s.font_size = px;
        }
    }
    for (_, d) in found.iter().filter(|(_, d)| !font(&d.name) && !d.name.starts_with("--")) {
        if let Some(d) = resolved(d, &vars) {
            apply(s, &d, parent, rem);
        }
    }
    // A border with no style (or `hidden`) has no width; one that has is whole pixels (at least one).
    for i in 0..4 {
        let w = s.border_spec[i];
        let snapped = if w <= 0.0 { 0.0 } else if w < 1.0 { 1.0 } else { w.floor() };
        s.border_width[i] = if s.border_style[i].visible() { snapped } else { 0.0 };
        if s.border_current[i] {
            s.border_color[i] = s.color;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use volant_core::html;

    fn style_of(html: &str, css: &str, tag: &str) -> Style {
        let dom = html::parse(html);
        let styled = compute(&dom, &[css.to_string()], &Env::default());
        let id = dom.find(tag).unwrap();
        styled.styles[id as usize].clone()
    }

    #[test]
    fn values_mix_and_timing_functions_ease() {
        assert_eq!(mix_values("rgb(0, 200, 0)", "rgb(200, 0, 0)", 0.5), "rgb(100, 100, 0)");
        assert_eq!(mix_values("green", "#000", 0.5), "rgb(0, 64, 0)");
        assert_eq!(mix_values("10px", "20px", 0.25), "12.5px");
        assert_eq!(mix_values("translateX(0px) rotate(10deg)", "translateX(100px) rotate(20deg)", 0.5), "translateX(50px) rotate(15deg)");
        assert_eq!(mix_values("1px solid red", "3px solid blue", 0.5), "2px solid rgb(128, 0, 128)");
        assert_eq!(mix_values("10px", "50%", 0.4), "10px");
        assert_eq!(mix_values("block", "none", 0.6), "none");
        assert!((ease("cubic-bezier(0,1,1,0)", 0.5) - 0.5).abs() < 1e-3);
        assert!((ease("linear", 0.3) - 0.3).abs() < 1e-6);
        assert!(ease("ease", 0.5) > 0.75 && ease("ease", 0.5) < 0.85);
        assert_eq!(ease("steps(4)", 0.3), 0.25);
        assert_eq!(ease("steps(4, start)", 0.3), 0.5);
        let a = Anim { name: "x", duration: 1_000_000.0, delay: -500_000.0, count: 1.0, direction: "normal", fill: "none", paused: false, timing: "linear" };
        assert_eq!(a.pinned_frame(), Some(0.5));
        let a = Anim { name: "x", duration: 4.0, delay: -1.0, count: 1.0, direction: "reverse", fill: "none", paused: true, timing: "linear" };
        assert_eq!(a.pinned_frame(), Some(0.75));
        let a = Anim { name: "x", duration: 4.0, delay: -1.0, count: 1.0, direction: "normal", fill: "none", paused: false, timing: "linear" };
        assert_eq!(a.pinned_frame(), None);
    }

    #[test]
    fn custom_properties_layer_over_inherited_ones() {
        let html = "<html><body><div id=a><p id=b><span id=c>x</span></p><em id=d>y</em></div></body></html>";
        let css = ":root { --w: 10px; --o: .5 } #a { --w: 20px } #b { --o: .25; --k: 3px } #c { width: var(--w); opacity: var(--o); padding-left: var(--k, 1px) } \
                   #d { --w: 20px; width: var(--w); opacity: var(--o); padding-left: var(--k, 1px) }";
        let dom = html::parse(html);
        let styled = compute(&dom, &[css.to_string()], &Env::default());
        let st = |id: &str| styled.styles[(0..dom.nodes.len() as NodeId).find(|&n| dom.attr(n, "id") == Some(id)).unwrap() as usize].clone();
        let (c, d) = (st("c"), st("d"));
        assert_eq!((c.width, c.opacity, c.padding[3]), (Len::Px(20.0), 0.25, Len::Px(3.0)));
        assert_eq!((d.width, d.opacity, d.padding[3]), (Len::Px(20.0), 0.5, Len::Px(1.0)));
        // Repeating an inherited value shares the parent's variables.
        assert!(st("d").vars == st("a").vars);
        assert_eq!(c.vars.get("--k"), Some("3px"));
        assert_eq!(c.vars.get("--nope"), None);
    }

    #[test]
    fn indexed_and_filtered_selectors_still_match() {
        let html = "<html><body><div class='Outer x'><ul><li>a</li><li data-k=v>b</li><li>c</li></ul><p>q</p></div><section><li>z</li></section></body></html>";
        let css = ".Outer li:nth-child(2) { opacity: .5 } [DATA-K] { font-weight: bold } .Outer ul li:last-child { opacity: .25 } .nope li { opacity: .1 } section > li:only-child { opacity: .75 } div p:first-of-type { opacity: .3 }";
        let dom = html::parse(html);
        let styled = compute(&dom, &[css.to_string()], &Env::default());
        let lis: Vec<NodeId> = (0..dom.nodes.len() as NodeId).filter(|&n| dom.tag(n) == Some("li")).collect();
        let op = |n: NodeId| styled.styles[n as usize].opacity;
        assert_eq!((op(lis[0]), op(lis[1]), op(lis[2]), op(lis[3])), (1.0, 0.5, 0.25, 0.75));
        assert_eq!(styled.styles[lis[1] as usize].weight, 700);
        assert_eq!(op(dom.find("p").unwrap()), 0.3);
        // One element styled alone agrees with the whole tree.
        let c = Cascade::new(&[css.to_string()], &Env::default());
        for &n in &lis {
            assert!(!c.may_move(&dom, n, &mut Memo::default()));
            assert_eq!(c.style_of(&dom, n, &mut Memo::default()).opacity, op(n));
        }
    }

    #[test]
    fn one_element_matches_whole_tree() {
        let dom = html::parse("<html style='font-size:20px'><body class=a><div id=x><p class='b c'>t<span>s</span></p><em>e</em></div></body></html>");
        let css = ".a p { color: red } #x > em { font-size: 2rem } .b.c span { font-weight: bold } div em + * { opacity: .5 }".to_string();
        let env = Env::default();
        let whole = compute(&dom, &[css.clone()], &env);
        let cascade = Cascade::new(&[css], &env);
        let mut memo = Memo::default();
        for id in (0..dom.nodes.len() as NodeId).rev() {
            let one = cascade.style_of(&dom, id, &mut memo);
            let w = &whole.styles[id as usize];
            assert_eq!((one.color, one.font_size, one.weight, one.opacity, one.display), (w.color, w.font_size, w.weight, w.opacity, w.display), "node {id}");
        }
        let em = dom.find("em").unwrap();
        assert_eq!(cascade.style_of(&dom, em, &mut Memo::default()).font_size, 40.0);
    }

    #[test]
    fn web_fonts() {
        let css = "@font-face { font-family: 'Brand Sans'; src: url(a.eot); src: url(/f/brand.woff2) format('woff2'), url(/f/brand.eot) format('embedded-opentype'), url(\"/f/brand.ttf\"); font-weight: 300 700 }\
                   @media screen { @font-face { font-family: Brand Sans; font-style: italic; src: url(i.woff) } }\
                   p { font-family: 'Brand Sans', Georgia, serif } h1 { font-family: \"Not Loaded\", monospace }";
        let faces = crate::css::font_faces(css);
        assert_eq!(faces.len(), 2);
        assert_eq!((faces[0].family.as_str(), faces[0].weight, faces[0].italic), ("brand sans", (300, 700), false));
        assert_eq!(faces[0].sources, vec!["/f/brand.woff2", "/f/brand.ttf"]);
        assert!(faces[1].italic);
        // Until its files load, the family falls back; then it's used, with its fallback kept.
        assert_eq!(style_of("<p>x</p>", css, "p").family, Family::Serif);
        crate::fonts::declare_face("Brand Sans");
        let f = style_of("<p>x</p>", css, "p").family;
        assert!(matches!(f, Family::Face(_)) && f.generic() == Family::Serif, "{f:?}");
        assert_eq!(crate::fonts::face_info(match f { Family::Face(i) => i, _ => 0 }).map(|(n, _)| n).as_deref(), Some("brand sans"));
        assert_eq!(style_of("<h1>x</h1>", css, "h1").family, Family::Mono);
    }

    #[test]
    fn values() {
        assert_eq!(parse_color("#0af"), Some(Color::rgb(0, 170, 255)));
        assert_eq!(parse_color("rgb(10, 20, 30)"), Some(Color::rgb(10, 20, 30)));
        assert_eq!(parse_color("rgba(0 0 0 / 50%)").unwrap().a, 128);
        assert_eq!(parse_color("#11223344").unwrap().a, 0x44);
        assert_eq!(parse_len("1.5em", 20.0, 16.0), Some(Len::Px(30.0)));
        assert_eq!(parse_len("2rem", 20.0, 16.0), Some(Len::Px(32.0)));
        assert_eq!(parse_len("50%", 20.0, 16.0), Some(Len::Pct(50.0)));
        assert_eq!(parse_len("12", 20.0, 16.0), None);
        assert_eq!(family_of("\"Helvetica Neue\", Arial, sans-serif"), Some(Family::Sans));
        assert_eq!(family_of("Charter, Georgia, serif"), Some(Family::Serif));
        assert_eq!(family_of("ui-monospace, Menlo"), Some(Family::Mono));
    }

    #[test]
    fn cascade_and_inheritance() {
        let html = r#"<html><body><div id="a" class="x"><p class="y" style="color: green">t <em>e</em></p></div></body></html>"#;
        let css = "div p { color: red; font-size: 20px } .x .y { color: blue !important } p { margin: 1em 2em } body { font-family: Georgia, serif }";
        let p = style_of(html, css, "p");
        assert_eq!(p.color, Color::rgb(0, 0, 255), "!important beats the inline style");
        assert_eq!(p.font_size, 20.0);
        assert_eq!(p.margin, [Len::Px(20.0), Len::Px(40.0), Len::Px(20.0), Len::Px(40.0)], "em uses the element's own new size");
        assert_eq!(p.family, Family::Serif, "inherited from body");
        assert_eq!(p.display, Display::Block);
        let em = style_of(html, css, "em");
        assert!(em.italic && em.color == Color::rgb(0, 0, 255) && em.display == Display::Inline);
        let h = style_of("<h1>x</h1>", "", "h1");
        assert_eq!((h.font_size, h.weight), (32.0, 700));
        assert_eq!(style_of("<p>x</p><p>y</p>", "p:first-child { color: red }", "p").color, Color::rgb(255, 0, 0));
        assert_eq!(style_of("<h2>x</h2><p>y</p>", "h2 + p { color: red }", "p").color, Color::rgb(255, 0, 0));
        assert_eq!(style_of("<ul><li>x</li></ul>", "", "li").display, Display::ListItem);
        assert_eq!(style_of("<pre>x</pre>", "", "pre").family, Family::Mono);
        let f = style_of("<p>x</p>", "p { font: italic bold 12px/30px Georgia, serif }", "p");
        assert_eq!((f.italic, f.weight, f.font_size, f.line_height, f.family), (true, 700, 12.0, 30.0, Family::Serif));
        let b = style_of("<p>x</p>", "p { border-left: 4px solid #ccc; border-top: none }", "p");
        assert_eq!((b.border_width, b.border_color[3]), ([0.0, 0.0, 0.0, 4.0], Color::rgb(204, 204, 204)));
        assert_eq!(style_of("<p>x</p>", "<style>", "p").display, Display::Block);
    }

    #[test]
    fn colours_logical_properties_and_sizing_keywords() {
        assert_eq!(parse_color("Coral"), Some(Color::rgb(255, 127, 80)));
        assert_eq!(parse_color("rebeccapurple"), Some(Color::rgb(102, 51, 153)));
        assert_eq!(parse_color("hsl(120, 100%, 25%)"), Some(Color::rgb(0, 128, 0)));
        assert_eq!(parse_color("hsl(0.5turn 100% 50% / 50%)").map(|c| (c.r, c.g, c.b, c.a)), Some((0, 255, 255, 128)));
        let p = style_of("<p>x</p>", "p { margin-inline: 1px 2px; padding-block-start: 3px; inline-size: 50px; border-inline-start: 4px solid red }", "p");
        assert_eq!((p.margin[3], p.margin[1], p.padding[0], p.width), (Len::Px(1.0), Len::Px(2.0), Len::Px(3.0), Len::Px(50.0)));
        assert_eq!((p.border_width[3], p.border_color[3]), (4.0, Color::rgb(255, 0, 0)));
        let c = style_of("<p>x</p>", "p { color: hsl(120/**/100%/**/25%); width: fit-content; contain: size; contain-intrinsic-size: 10px 20px }", "p");
        assert_eq!((c.color, c.width, c.width_kw), (Color::rgb(0, 128, 0), Len::Auto, Some(Sizing::Fit)), "a comment separates tokens");
        assert_eq!((c.contain_size, c.intrinsic_size), (true, (Some(10.0), Some(20.0))));
    }
}
