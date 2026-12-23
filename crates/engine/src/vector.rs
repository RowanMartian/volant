//! Inline `<svg>` drawn with the canvas rasteriser: shapes (`path`, `rect`,
//! `circle`, `ellipse`, `line`, `polyline`, `polygon`), groups, nested
//! `svg`s and `<use>` of symbols, transforms and the viewBox, with fill and
//! stroke from presentation attributes, the `style` attribute and the CSS
//! `fill`/`stroke` the svg element inherits (`currentColor` is its colour).
//! Gradients paint their first stop's colour; text, filters, masks and clip
//! paths aren't drawn yet.

use crate::canvas::path::{self, Cap, Join, Matrix, Path, IDENTITY};
use crate::canvas::{premul, Canvas, Context, Paint};
use crate::fonts::Font;
use crate::style::{parse_color, Color, Family, Style};
use std::f32::consts::TAU;
use volant_core::html::{Data, Dom, NodeId};

static SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000);

/// Device pixels per CSS pixel that pictures are drawn at (the app sets its screen's).
pub fn set_scale(k: f32) {
    SCALE.store(k.clamp(1.0, 4.0).to_bits(), std::sync::atomic::Ordering::Relaxed);
}

pub fn scale() -> f32 {
    f32::from_bits(SCALE.load(std::sync::atomic::Ordering::Relaxed))
}

/// The size an `<svg>` asks for (width and height, the missing one from the
/// viewBox's ratio), None for a side it doesn't say.
pub fn natural_size(dom: &Dom, svg: NodeId) -> (Option<f32>, Option<f32>) {
    let len = |k: &str| dom.attr(svg, k).and_then(|v| length(v, 0.0)).filter(|v| *v > 0.0);
    let (w, h) = (len("width"), len("height"));
    let ratio = view_box(dom, svg).filter(|b| b[2] > 0.0 && b[3] > 0.0).map(|b| b[3] / b[2]);
    match (w, h, ratio) {
        (Some(w), None, Some(r)) => (Some(w), Some(w * r)),
        (None, Some(h), Some(r)) => (Some(h / r), Some(h)),
        (w, h, _) => (w, h),
    }
}

fn view_box(dom: &Dom, id: NodeId) -> Option<[f32; 4]> {
    let v = numbers(dom.attr(id, "viewBox")?);
    (v.len() == 4).then(|| [v[0], v[1], v[2], v[3]])
}

/// The numbers in a list (`10,20 30 -4.5e1`).
fn numbers(s: &str) -> Vec<f32> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() || matches!(b[i], b'-' | b'+' | b'.') {
            let start = i;
            i += 1;
            let mut dot = b[start] == b'.';
            while i < b.len() {
                let c = b[i];
                if c.is_ascii_digit() || (c == b'.' && !dot) {
                    dot |= c == b'.';
                    i += 1;
                } else if (c == b'e' || c == b'E') && i + 1 < b.len() {
                    i += 1;
                    if matches!(b[i], b'-' | b'+') {
                        i += 1;
                    }
                } else {
                    break;
                }
            }
            if let Ok(v) = s[start..i].parse() {
                out.push(v);
            }
        } else {
            i += 1;
        }
    }
    out
}

/// A length in user units (`12`, `12px`, `50%` of `whole`); em and other units as px.
fn length(v: &str, whole: f32) -> Option<f32> {
    let v = v.trim();
    if let Some(p) = v.strip_suffix('%') {
        return p.trim().parse::<f32>().ok().map(|p| p * whole / 100.0);
    }
    // The number (with any exponent: `3e2px`), then the unit.
    let b = v.as_bytes();
    let mut end = 0;
    while end < b.len() && (b[end].is_ascii_digit() || matches!(b[end], b'.' | b'-' | b'+') && (end == 0 || b[end] == b'.')) {
        end += 1;
    }
    if end < b.len() && matches!(b[end], b'e' | b'E') {
        let mut k = end + 1;
        if k < b.len() && matches!(b[k], b'+' | b'-') {
            k += 1;
        }
        if k < b.len() && b[k].is_ascii_digit() {
            while k < b.len() && b[k].is_ascii_digit() {
                k += 1;
            }
            end = k;
        }
    }
    let n: f32 = v[..end].trim().parse().ok()?;
    Some(match &v[end..] {
        "em" | "rem" => n * 16.0,
        "pt" => n * 4.0 / 3.0,
        "in" => n * 96.0,
        "cm" => n * 96.0 / 2.54,
        "mm" => n * 96.0 / 25.4,
        _ => n,
    })
}

/// A `transform` attribute's matrix.
fn transform(s: &str) -> Matrix {
    let mut m = IDENTITY;
    for part in s.split(')') {
        let Some((name, args)) = part.split_once('(') else { continue };
        let a = numbers(args);
        let get = |i: usize| a.get(i).copied().unwrap_or(0.0);
        let n: Matrix = match name.trim().trim_start_matches(',').trim() {
            "matrix" if a.len() == 6 => [a[0], a[1], a[2], a[3], a[4], a[5]],
            "translate" => [1.0, 0.0, 0.0, 1.0, get(0), get(1)],
            "scale" => {
                let sx = a.first().copied().unwrap_or(1.0);
                [sx, 0.0, 0.0, a.get(1).copied().unwrap_or(sx), 0.0, 0.0]
            }
            "rotate" => {
                let (s, c) = get(0).to_radians().sin_cos();
                let (cx, cy) = (get(1), get(2));
                [c, s, -s, c, cx - c * cx + s * cy, cy - s * cx - c * cy]
            }
            "skewX" => [1.0, 0.0, get(0).to_radians().tan(), 1.0, 0.0, 0.0],
            "skewY" => [1.0, get(0).to_radians().tan(), 0.0, 1.0, 0.0, 0.0],
            _ => continue,
        };
        m = path::multiply(&m, &n);
    }
    m
}

/// How a shape is painted, as inherited down the tree.
#[derive(Clone)]
struct Pen {
    fill: Option<Ink>,
    stroke: Option<Ink>,
    width: f32,
    fill_opacity: f32,
    stroke_opacity: f32,
    opacity: f32,
    evenodd: bool,
    cap: Cap,
    join: Join,
    miter: f32,
    dash: Vec<f32>,
    dash_offset: f32,
    color: Color,
}

struct Painter<'a> {
    dom: &'a Dom,
    /// The cascade's styles, by node (empty to go by attributes alone).
    styles: &'a [Style],
    ctx: Context,
    /// The viewport `<use>` and percentages resolve against.
    viewport: (f32, f32),
    depth: u32,
}

/// Draws `svg` into a `w` x `h` pixel canvas (its box at the device scale),
/// painted as the cascade's `styles` say.
pub fn draw(dom: &Dom, svg: NodeId, w: u32, h: u32, styles: &[Style]) -> Option<Canvas> {
    draw_in(dom, svg, w, h, styles, (None, None), scale())
}

/// [`draw`], with a viewBox to use when the svg has none, at `k` device pixels a CSS px.
fn draw_in(dom: &Dom, svg: NodeId, w: u32, h: u32, styles: &[Style], (view, implied): (Option<[f32; 4]>, Option<[f32; 4]>), k: f32) -> Option<Canvas> {
    if w == 0 || h == 0 || w as u64 * h as u64 > 16 << 20 {
        return None;
    }
    // A viewBox with no width or height turns drawing off.
    if view_box(dom, svg).is_some_and(|b| !(b[2] > 0.0 && b[3] > 0.0)) {
        return Some(Context::new(w, h).snapshot());
    }
    let vb = view.or(view_box(dom, svg)).or(implied).filter(|b| b[2] > 0.0 && b[3] > 0.0);
    // Without a viewBox, a user unit is a CSS px and the viewport is the box.
    let (vw, vh) = vb.map(|b| (b[2], b[3])).unwrap_or((w as f32 / k, h as f32 / k));
    let m = if vb.is_some() { fit(dom, svg, vb, (w as f32, h as f32)) } else { [k, 0.0, 0.0, k, 0.0, 0.0] };
    let color = styles.get(svg as usize).map_or(Color::BLACK, |s| s.color);
    let pen = Pen { fill: Some(Ink::Solid(Color::BLACK)), stroke: None, width: 1.0, fill_opacity: 1.0, stroke_opacity: 1.0, opacity: 1.0, evenodd: false, cap: Cap::Butt, join: Join::Miter, miter: 4.0, dash: Vec::new(), dash_offset: 0.0, color };
    let mut p = Painter { dom, styles, ctx: Context::new(w, h), viewport: (vw, vh), depth: 0 };
    // What the svg inherits from the page (`fill` set on the body, say).
    let pen = p.pen_with(svg, &pen, true);
    p.element(svg, &m, &pen, true);
    Some(p.ctx.snapshot())
}

/// Whether `bytes` look like an SVG document (an `<svg` root, after any prolog).
pub fn sniff(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
    let mut rest = head.trim_start_matches('\u{feff}').trim_start();
    loop {
        if let Some(r) = rest.strip_prefix("<?").or_else(|| rest.strip_prefix("<!")) {
            // A prolog, doctype or comment (a doctype's internal subset aside).
            let end = if r.starts_with("--") { r.find("-->").map(|e| e + 3) } else { r.find('>').map(|e| e + 1) };
            let Some(e) = end else { return false };
            rest = r[e..].trim_start();
        } else {
            return rest.starts_with("<svg");
        }
    }
}

/// An SVG document as a picture: its natural size (CSS px) and its pixels at
/// `scale` device pixels per CSS px.
pub fn picture(bytes: &[u8], scale: f32) -> Option<(f32, f32, Canvas)> {
    let v = VectorImage::load(bytes)?;
    let (w, h) = v.concrete(300.0, 150.0);
    let k = scale.clamp(1.0, 4.0);
    let c = v.draw_at((w * k).round() as u32, (h * k).round() as u32, k)?;
    Some((w, h, c))
}

/// An inline `<svg>`'s natural width, height and ratio (as an image's would be).
pub fn inline_natural(dom: &Dom, svg: NodeId) -> (Option<f32>, Option<f32>, Option<f32>) {
    let len = |k: &str| dom.attr(svg, k).filter(|v| !v.trim().ends_with('%')).and_then(|v| length(v, 0.0)).filter(|v| *v >= 0.0);
    let (w, h) = (len("width"), len("height"));
    let ratio = match (w, h) {
        (Some(w), Some(h)) if w > 0.0 && h > 0.0 => Some(h / w),
        _ => view_box(dom, svg).filter(|b| b[2] > 0.0 && b[3] > 0.0).map(|b| b[3] / b[2]),
    };
    (w, h, ratio)
}

/// An SVG document shown as an image (`<img>`, a background): drawn at whatever size it's shown.
pub struct VectorImage {
    dom: Dom,
    styles: Vec<Style>,
    svg: NodeId,
    /// Its natural size, as far as it has one (absolute `width` and `height`).
    pub width: Option<f32>,
    pub height: Option<f32>,
    /// Height over width, from its size or its viewBox.
    pub ratio: Option<f32>,
    /// The viewBox of the `<view>` its URL's fragment names.
    view: Option<[f32; 4]>,
}

impl VectorImage {
    pub fn load(bytes: &[u8]) -> Option<VectorImage> {
        let dom = volant_core::xml::parse(&String::from_utf8_lossy(bytes)).ok()?;
        let svg = dom.children(volant_core::html::ROOT).iter().copied().find(|&n| dom.tag(n) == Some("svg"))?;
        let len = |k: &str| dom.attr(svg, k).filter(|v| !v.trim().ends_with('%')).and_then(|v| length(v, 0.0)).filter(|v| *v >= 0.0);
        let (width, height) = (len("width"), len("height"));
        let ratio = match (width, height) {
            (Some(w), Some(h)) if w > 0.0 && h > 0.0 => Some(h / w),
            _ => view_box(&dom, svg).filter(|b| b[2] > 0.0 && b[3] > 0.0).map(|b| b[3] / b[2]),
        };
        let (w, h) = (width.unwrap_or(300.0), height.unwrap_or(150.0));
        let styled = crate::style::compute(&dom, &crate::style_sheets(&dom), &crate::css::Env { width: w, height: h, dark: false });
        Some(VectorImage { styles: styled.styles, dom, svg, width, height, ratio, view: None })
    }

    /// Shown through the `<view>` a URL's `#fragment` names (`sprites.svg#icon`).
    pub fn with_view(mut self, fragment: &str) -> VectorImage {
        let v = by_id(&self.dom, fragment).filter(|&v| self.dom.tag(v) == Some("view")).and_then(|v| view_box(&self.dom, v)).filter(|b| b[2] > 0.0 && b[3] > 0.0);
        if let Some(b) = v {
            self.view = Some(b);
            if self.width.is_none() || self.height.is_none() {
                self.ratio = Some(b[3] / b[2]);
            }
        }
        self
    }

    /// Its size with nothing else to go on: the natural size, the missing parts
    /// from the ratio or else the default (CSS's default sizing, contained).
    pub fn concrete(&self, dw: f32, dh: f32) -> (f32, f32) {
        match (self.width, self.height, self.ratio) {
            (Some(w), Some(h), _) => (w, h),
            (Some(w), None, Some(r)) => (w, w * r),
            (None, Some(h), Some(r)) if r > 0.0 => (h / r, h),
            (Some(w), None, _) => (w, dh),
            (None, Some(h), _) => (dw, h),
            (None, None, Some(r)) if r > 0.0 => {
                if dh / dw > r {
                    (dw, dw * r)
                } else {
                    (dh / r, dh)
                }
            }
            _ => (dw, dh),
        }
    }

    /// Drawn into a `w` x `h` pixel picture (at the device scale).
    pub fn draw(&self, w: u32, h: u32) -> Option<Canvas> {
        self.draw_at(w, h, scale())
    }

    /// Drawn into a `w` x `h` pixel picture, `k` pixels a CSS px.
    pub fn draw_at(&self, w: u32, h: u32, k: f32) -> Option<Canvas> {
        // Without a viewBox, its natural size is the picture: scaled to fit what it's drawn in.
        let implied = match (self.width, self.height) {
            (Some(w), Some(h)) => Some([0.0, 0.0, w, h]),
            _ => None,
        };
        draw_in(&self.dom, self.svg, w, h, &self.styles, (self.view, implied), k)
    }
}

/// A painter for measuring `id` (no pixels): its viewport is the nearest `<svg>`'s.
fn measurer(dom: &Dom, id: NodeId) -> Painter<'_> {
    let mut at = id;
    let mut viewport = (300.0, 150.0);
    loop {
        if dom.tag(at) == Some("svg") {
            let (w, h) = natural_size(dom, at);
            viewport = view_box(dom, at).map(|b| (b[2], b[3])).unwrap_or((w.unwrap_or(300.0), h.unwrap_or(150.0)));
            break;
        }
        let p = dom.parent(at);
        if p == at {
            break;
        }
        at = p;
    }
    Painter { dom, styles: &[], ctx: Context::new(0, 0), viewport, depth: 0 }
}

/// `getBBox()`: the box of an element's geometry (and its children's), in its own user space.
pub fn bbox(dom: &Dom, id: NodeId) -> Option<[f32; 4]> {
    let p = measurer(dom, id);
    let mut out: Option<[f32; 4]> = None;
    p.boxes(id, &IDENTITY, &mut out, 0);
    out
}

/// `getTotalLength()`: how long a shape's outline is.
pub fn total_length(dom: &Dom, id: NodeId) -> f32 {
    let p = measurer(dom, id);
    let Some(path) = dom.tag(id).and_then(|t| p.geometry(id, t, &IDENTITY)) else { return 0.0 };
    path.polys().iter().map(|s| s.pts.windows(2).map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt()).sum::<f32>() + if s.closed && s.pts.len() > 1 { let (a, b) = (s.pts[0], s.pts[s.pts.len() - 1]); ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt() } else { 0.0 }).sum()
}

/// `isPointInFill()`: whether a point (in the shape's user space) is inside its fill, by its
/// fill-rule.
pub fn point_in_fill(dom: &Dom, id: NodeId, x: f32, y: f32) -> bool {
    let p = measurer(dom, id);
    let Some(path) = dom.tag(id).and_then(|t| p.geometry(id, t, &IDENTITY)) else { return false };
    let mut at = id;
    let evenodd = loop {
        if let Some(r) = prop(dom, at, "fill-rule") {
            break r.trim() == "evenodd";
        }
        let up = dom.parent(at);
        if up == at || dom.tag(at) == Some("svg") {
            break false;
        }
        at = up;
    };
    crate::canvas::path::contains(&path.polys(), (x, y), evenodd)
}

/// `getPointAtLength()`: the point `len` along a shape's outline.
pub fn point_at_length(dom: &Dom, id: NodeId, len: f32) -> (f32, f32) {
    let p = measurer(dom, id);
    let Some(path) = dom.tag(id).and_then(|t| p.geometry(id, t, &IDENTITY)) else { return (0.0, 0.0) };
    let mut left = len.max(0.0);
    let mut last = (0.0, 0.0);
    for s in path.polys() {
        let mut pts = s.pts.clone();
        if s.closed && pts.len() > 1 {
            pts.push(pts[0]);
        }
        for w in pts.windows(2) {
            let d = ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt();
            if d > 0.0 && left <= d {
                let t = left / d;
                return (w[0].0 + (w[1].0 - w[0].0) * t, w[0].1 + (w[1].1 - w[0].1) * t);
            }
            left -= d;
            last = w[1];
        }
        if let Some(&first) = pts.first() {
            if pts.len() == 1 {
                last = first;
            }
        }
    }
    last
}

fn union(out: &mut Option<[f32; 4]>, b: [f32; 4]) {
    *out = Some(match *out {
        None => b,
        Some(a) => {
            let (x0, y0) = (a[0].min(b[0]), a[1].min(b[1]));
            let (x1, y1) = ((a[0] + a[2]).max(b[0] + b[2]), (a[1] + a[3]).max(b[1] + b[3]));
            [x0, y0, x1 - x0, y1 - y0]
        }
    });
}

/// The viewBox mapped into a `size` viewport, as `preserveAspectRatio` says.
fn fit(dom: &Dom, id: NodeId, vb: Option<[f32; 4]>, size: (f32, f32)) -> Matrix {
    let Some([x, y, vw, vh]) = vb else { return IDENTITY };
    let (sx, sy) = (size.0 / vw, size.1 / vh);
    let par = dom.attr(id, "preserveAspectRatio").unwrap_or("xMidYMid meet");
    if par.trim_start().starts_with("none") {
        return [sx, 0.0, 0.0, sy, -x * sx, -y * sy];
    }
    let s = if par.contains("slice") { sx.max(sy) } else { sx.min(sy) };
    let align = |axis: &str, free: f32| if par.contains(&format!("{axis}Min")) { 0.0 } else if par.contains(&format!("{axis}Max")) { free } else { free / 2.0 };
    let (tx, ty) = (align("x", size.0 - vw * s), align("Y", size.1 - vh * s));
    [s, 0.0, 0.0, s, tx - x * s, ty - y * s]
}

/// What a shape is filled or stroked with.
#[derive(Clone, Copy, PartialEq)]
enum Ink {
    Solid(Color),
    /// A `linearGradient` or `radialGradient` (with stops).
    Gradient(NodeId),
}

impl Ink {
    /// As one colour (for text): a gradient's first stop.
    fn color(self, dom: &Dom, styles: &[Style]) -> Color {
        match self {
            Ink::Solid(c) => c,
            Ink::Gradient(g) => stops(dom, styles, g).first().map_or(Color::BLACK, |s| s.1),
        }
    }
}

/// A fill or stroke value: None for `none`.
fn paint(dom: &Dom, v: &str, current: Color) -> Option<Ink> {
    let v = v.trim();
    match v {
        "none" | "transparent" => None,
        "currentColor" | "currentcolor" => Some(Ink::Solid(current)),
        _ if v.starts_with("url(") => {
            // A gradient (with stops), else the fallback after the url (none without one).
            let close = v.find(')')?;
            let fallback = v[close + 1..].trim();
            let id = v[4..close].trim().trim_matches(|c| c == '"' || c == '\'').trim_start_matches('#');
            let g = by_id(dom, id).filter(|&g| matches!(dom.tag(g), Some("linearGradient" | "radialGradient")) && !stops(dom, &[], g).is_empty());
            g.map(Ink::Gradient).or_else(|| (!fallback.is_empty()).then(|| paint(dom, fallback, current)).flatten())
        }
        _ => parse_color(v).map(Ink::Solid),
    }
}

/// The gradient `g` takes its stops (or an attribute) from: itself, else the ones it links to.
fn linked(dom: &Dom, g: NodeId, mut has: impl FnMut(NodeId) -> bool) -> Option<NodeId> {
    let mut at = g;
    for _ in 0..8 {
        if has(at) {
            return Some(at);
        }
        let href = dom.attr(at, "href").or_else(|| dom.attr(at, "xlink:href"))?;
        at = by_id(dom, href.trim().trim_start_matches('#'))?;
    }
    None
}

/// A gradient's stops: (offset, colour), offsets rising.
fn stops(dom: &Dom, styles: &[Style], g: NodeId) -> Vec<(f32, Color)> {
    let Some(src) = linked(dom, g, |n| dom.children(n).iter().any(|&c| dom.tag(c) == Some("stop"))) else { return Vec::new() };
    let mut out: Vec<(f32, Color)> = Vec::new();
    for &c in dom.children(src) {
        if dom.tag(c) != Some("stop") {
            continue;
        }
        let own = |name: &str| styles.get(c as usize).and_then(|s| s.svg_prop(name)).filter(|p| p.1).map(|p| p.0.to_string()).or_else(|| prop(dom, c, name));
        let mut color = own("stop-color").and_then(|v| parse_color(&v)).unwrap_or(Color::BLACK);
        let o = own("stop-opacity").and_then(|v| fraction(&v)).unwrap_or(1.0);
        color.a = (color.a as f32 * o.clamp(0.0, 1.0)).round() as u8;
        let at = dom.attr(c, "offset").and_then(fraction).unwrap_or(0.0).clamp(0.0, 1.0);
        let at = out.last().map_or(at, |l| at.max(l.0));
        out.push((at, color));
    }
    out
}

/// A number or a percentage, as a fraction (`50%` and `0.5` alike).
fn fraction(v: &str) -> Option<f32> {
    let v = v.trim();
    match v.strip_suffix('%') {
        Some(p) => p.trim().parse::<f32>().ok().map(|p| p / 100.0),
        None => v.parse().ok(),
    }
}

fn by_id(dom: &Dom, id: &str) -> Option<NodeId> {
    (0..dom.nodes.len() as NodeId).find(|&n| dom.attr(n, "id") == Some(id))
}

/// A presentation property: from the `style` attribute, else the attribute.
fn prop(dom: &Dom, id: NodeId, name: &str) -> Option<String> {
    if let Some(style) = dom.attr(id, "style") {
        for decl in style.split(';') {
            if let Some((k, v)) = decl.split_once(':') {
                if k.trim().eq_ignore_ascii_case(name) {
                    return Some(v.trim().trim_end_matches("!important").trim().to_string());
                }
            }
        }
    }
    dom.attr(id, name).map(str::to_string)
}

impl Painter<'_> {
    fn element(&mut self, id: NodeId, m: &Matrix, parent: &Pen, root: bool) {
        let dom = self.dom;
        let Data::Element { name, .. } = &dom.nodes[id as usize].data else { return };
        let tag: &str = name;
        if matches!(tag, "defs" | "symbol" | "clipPath" | "mask" | "linearGradient" | "radialGradient" | "pattern" | "filter" | "marker" | "title" | "desc" | "metadata" | "style" | "script" | "foreignObject" | "image")
            && !(root && tag == "symbol")
        {
            return;
        }
        if prop(dom, id, "display").as_deref() == Some("none") || self.styles.get(id as usize).is_some_and(|s| s.display == crate::style::Display::None) {
            return;
        }
        let pen = self.pen(id, parent);
        let mut m = *m;
        if let Some(t) = dom.attr(id, "transform") {
            m = path::multiply(&m, &transform(t));
        }
        // `clip-path: url(#c)`: drawn only inside the clip path's shapes.
        let clip = self.get(id, "clip-path", false).and_then(|v| {
            let v = v.trim();
            let inner = v.strip_prefix("url(")?.split(')').next()?;
            by_id(dom, inner.trim().trim_matches(|c| c == '"' || c == '\'').trim_start_matches('#')).filter(|&c| dom.tag(c) == Some("clipPath"))
        });
        if let Some(c) = clip {
            let mut cm = m;
            if let Some(t) = dom.attr(c, "transform") {
                cm = path::multiply(&cm, &transform(t));
            }
            let mut area = Path::default();
            let mut evenodd = false;
            for &k in dom.children(c) {
                let Some(tag) = dom.tag(k) else { continue };
                let mut km = cm;
                if let Some(t) = dom.attr(k, "transform") {
                    km = path::multiply(&km, &transform(t));
                }
                if let Some(p) = self.geometry(k, tag, &km) {
                    evenodd |= self.get(k, "clip-rule", true).is_some_and(|r| r.trim() == "evenodd");
                    area.extend(&p);
                }
            }
            self.ctx.save();
            self.ctx.clip_path(&area, evenodd);
            self.body(id, tag, m, pen, root);
            self.ctx.restore();
        } else {
            self.body(id, tag, m, pen, root);
        }
    }

    /// Draws an element (and its children), once it's styled and placed.
    fn body(&mut self, id: NodeId, tag: &str, mut m: Matrix, pen: Pen, root: bool) {
        let dom = self.dom;
        let num = |k: &str, whole: f32| dom.attr(id, k).and_then(|v| length(v, whole)).unwrap_or(0.0);
        let (vw, vh) = self.viewport;
        match tag {
            "svg" | "g" | "a" | "switch" | "symbol" => {
                if matches!(tag, "svg" | "symbol") && view_box(dom, id).is_some_and(|b| !(b[2] > 0.0 && b[3] > 0.0)) {
                    return;
                }
                if tag == "svg" && !root {
                    // A nested viewport: at (x, y), its viewBox fitted to its size.
                    let (w, h) = (dom.attr(id, "width").and_then(|v| length(v, vw)).unwrap_or(vw), dom.attr(id, "height").and_then(|v| length(v, vh)).unwrap_or(vh));
                    m = path::multiply(&m, &[1.0, 0.0, 0.0, 1.0, num("x", vw), num("y", vh)]);
                    m = path::multiply(&m, &fit(dom, id, view_box(dom, id), (w, h)));
                }
                self.children(id, &m, &pen);
            }
            "use" => {
                let Some(href) = dom.attr(id, "href").or_else(|| dom.attr(id, "xlink:href")) else { return };
                let Some(target) = href.strip_prefix('#').and_then(|t| by_id(dom, t)) else { return };
                if self.depth > 16 || target == id {
                    return;
                }
                m = path::multiply(&m, &[1.0, 0.0, 0.0, 1.0, num("x", vw), num("y", vh)]);
                if dom.tag(target) == Some("symbol") || dom.tag(target) == Some("svg") {
                    let w = dom.attr(id, "width").or(dom.attr(target, "width")).and_then(|v| length(v, vw)).unwrap_or(vw);
                    let h = dom.attr(id, "height").or(dom.attr(target, "height")).and_then(|v| length(v, vh)).unwrap_or(vh);
                    m = path::multiply(&m, &fit(dom, target, view_box(dom, target), (w, h)));
                    self.depth += 1;
                    let inner = self.pen(target, &pen);
                    self.children(target, &m, &inner);
                    self.depth -= 1;
                } else {
                    self.depth += 1;
                    self.element(target, &m, &pen, true);
                    self.depth -= 1;
                }
            }
            "text" => {
                let mut pos = (0.0, 0.0);
                self.text(id, &m, &pen, &mut pos);
            }
            _ => {
                if let Some(p) = self.geometry(id, tag, &m) {
                    let pen = if tag == "line" { Pen { fill: None, ..pen } } else { pen };
                    self.shape(&p, &pen, &m);
                }
            }
        }
    }

    /// Adds the boxes of `id`'s geometry under `m` to `out`.
    fn boxes(&self, id: NodeId, m: &Matrix, out: &mut Option<[f32; 4]>, depth: u32) {
        let dom = self.dom;
        let Some(tag) = dom.tag(id) else { return };
        if depth > 32 {
            return;
        }
        if tag == "text" || tag == "tspan" {
            let font = Font { family: Family::Sans, size: dom.attr(id, "font-size").and_then(|v| length(v, 16.0)).unwrap_or(16.0), weight: 400, italic: false };
            let all = collapse(&text_of(dom, id));
            let (w, asc, desc) = crate::canvas::text_metrics(&all, &font);
            let first = |k: &str| dom.attr(id, k).map(numbers).and_then(|v| v.first().copied()).unwrap_or(0.0);
            let x = first("x") - match dom.attr(id, "text-anchor").map(str::trim) {
                Some("middle") => w / 2.0,
                Some("end") => w,
                _ => 0.0,
            };
            let y = first("y") - asc;
            let corners = [(x, y), (x + w, y), (x, y + asc + desc), (x + w, y + asc + desc)].map(|q| path::apply(m, q));
            let (x0, x1) = corners.iter().fold((f32::MAX, f32::MIN), |a, q| (a.0.min(q.0), a.1.max(q.0)));
            let (y0, y1) = corners.iter().fold((f32::MAX, f32::MIN), |a, q| (a.0.min(q.1), a.1.max(q.1)));
            union(out, [x0, y0, x1 - x0, y1 - y0]);
            return;
        }
        if let Some(p) = self.geometry(id, tag, m) {
            if let Some(b) = user_box(&p, &IDENTITY) {
                union(out, b);
            }
            return;
        }
        if tag == "use" {
            let Some(href) = dom.attr(id, "href").or_else(|| dom.attr(id, "xlink:href")) else { return };
            if let Some(t) = href.strip_prefix('#').and_then(|t| by_id(dom, t)).filter(|&t| t != id) {
                let num = |k: &str| dom.attr(id, k).and_then(|v| length(v, 0.0)).unwrap_or(0.0);
                let m = path::multiply(m, &[1.0, 0.0, 0.0, 1.0, num("x"), num("y")]);
                self.boxes(t, &m, out, depth + 1);
            }
            return;
        }
        for &c in dom.children(id) {
            let mut cm = *m;
            if let Some(t) = dom.attr(c, "transform") {
                cm = path::multiply(&cm, &transform(t));
            }
            self.boxes(c, &cm, out, depth + 1);
        }
    }

    /// A basic shape's outline, in device pixels under `m`.
    fn geometry(&self, id: NodeId, tag: &str, m: &Matrix) -> Option<Path> {
        let dom = self.dom;
        let num = |k: &str, whole: f32| dom.attr(id, k).and_then(|v| length(v, whole)).unwrap_or(0.0);
        let (vw, vh) = self.viewport;
        match tag {
            "path" => {
                let mut p = Path::default();
                p.svg(m, dom.attr(id, "d")?);
                Some(p)
            }
            "rect" => {
                let (x, y, w, h) = (num("x", vw), num("y", vh), num("width", vw), num("height", vh));
                if w <= 0.0 || h <= 0.0 {
                    return None;
                }
                let rx = dom.attr(id, "rx").and_then(|v| length(v, vw));
                let ry = dom.attr(id, "ry").and_then(|v| length(v, vh));
                let (rx, ry) = match (rx, ry) {
                    (Some(a), Some(b)) => (a, b),
                    (Some(a), None) | (None, Some(a)) => (a, a),
                    _ => (0.0, 0.0),
                };
                let mut p = Path::default();
                if rx > 0.0 && ry > 0.0 {
                    let r = (rx.min(w / 2.0), ry.min(h / 2.0));
                    p.round_rect(m, x, y, w, h, &[r, r, r, r]);
                } else {
                    p.rect(m, x, y, w, h);
                }
                Some(p)
            }
            "circle" | "ellipse" => {
                let (cx, cy) = (num("cx", vw), num("cy", vh));
                let (rx, ry) = if tag == "circle" {
                    let r = dom.attr(id, "r").and_then(|v| length(v, (vw * vw + vh * vh).sqrt() / std::f32::consts::SQRT_2)).unwrap_or(0.0);
                    (r, r)
                } else {
                    (num("rx", vw), num("ry", vh))
                };
                if rx <= 0.0 || ry <= 0.0 {
                    return None;
                }
                let mut p = Path::default();
                p.ellipse(m, cx, cy, rx, ry, 0.0, 0.0, TAU, false);
                p.close();
                Some(p)
            }
            "line" => {
                let mut p = Path::default();
                p.move_to(m, num("x1", vw), num("y1", vh));
                p.line_to(m, num("x2", vw), num("y2", vh));
                Some(p)
            }
            "polyline" | "polygon" => {
                let pts = numbers(dom.attr(id, "points").unwrap_or(""));
                if pts.len() < 4 {
                    return None;
                }
                let mut p = Path::default();
                p.move_to(m, pts[0], pts[1]);
                for xy in pts[2..].chunks_exact(2) {
                    p.line_to(m, xy[0], xy[1]);
                }
                if tag == "polygon" {
                    p.close();
                }
                Some(p)
            }
            _ => None,
        }
    }

    /// A `<text>` or `<tspan>`: its runs drawn from the pen position `pos`, which they move along.
    fn text(&mut self, id: NodeId, m: &Matrix, pen: &Pen, pos: &mut (f32, f32)) {
        let dom = self.dom;
        let first = |k: &str| dom.attr(id, k).map(numbers).and_then(|v| v.first().copied());
        if let Some(x) = first("x") {
            pos.0 = x;
        }
        if let Some(y) = first("y") {
            pos.1 = y;
        }
        pos.0 += first("dx").unwrap_or(0.0);
        pos.1 += first("dy").unwrap_or(0.0);
        let font = self.font(id);
        // Where the anchor puts the text: from its start, middle or end (of this element's text, whole).
        let anchor = self.get(id, "text-anchor", true).unwrap_or_default();
        let all = collapse(&text_of(dom, id));
        let shift = match anchor.trim() {
            "middle" => crate::canvas::text_metrics(&all, &font).0 / 2.0,
            "end" => crate::canvas::text_metrics(&all, &font).0,
            _ => 0.0,
        };
        pos.0 -= shift;
        let baseline = match self.get(id, "dominant-baseline", true).or_else(|| self.get(id, "alignment-baseline", false)).as_deref().map(str::trim) {
            Some("middle" | "central") => crate::canvas::Baseline::Middle,
            Some("hanging" | "text-before-edge") => crate::canvas::Baseline::Hanging,
            Some("text-top") => crate::canvas::Baseline::Top,
            Some("text-bottom" | "text-after-edge" | "ideographic") => crate::canvas::Baseline::Bottom,
            _ => crate::canvas::Baseline::Alphabetic,
        };
        let kids: Vec<NodeId> = dom.children(id).to_vec();
        let n = kids.len();
        for (i, c) in kids.into_iter().enumerate() {
            match &dom.nodes[c as usize].data {
                Data::Text(t) | Data::CData(t) => {
                    // Spaces collapse; the text's ends are trimmed.
                    let mut run = collapse(t);
                    if i == 0 {
                        run = run.trim_start().to_string();
                    }
                    if i + 1 == n {
                        run = run.trim_end().to_string();
                    }
                    if run.is_empty() {
                        continue;
                    }
                    let w = crate::canvas::text_metrics(&run, &font).0;
                    let s = &mut self.ctx.state;
                    s.m = *m;
                    s.font = font;
                    s.align = crate::canvas::TextAlign::Left;
                    s.baseline = baseline;
                    if let Some(c) = pen.fill {
                        s.fill = solid(c.color(dom, self.styles), pen.fill_opacity * pen.opacity);
                        self.ctx.text(&run, pos.0, pos.1, None, false);
                    }
                    if let (Some(c), true) = (pen.stroke, pen.width > 0.0) {
                        let s = &mut self.ctx.state;
                        s.stroke = solid(c.color(dom, self.styles), pen.stroke_opacity * pen.opacity);
                        s.line_width = pen.width;
                        self.ctx.text(&run, pos.0, pos.1, None, true);
                    }
                    self.ctx.state.m = IDENTITY;
                    pos.0 += w;
                }
                Data::Element { name, .. } if &**name == "tspan" || &**name == "a" => {
                    if self.styles.get(c as usize).is_some_and(|s| s.display == crate::style::Display::None) {
                        continue;
                    }
                    let inner = self.pen(c, pen);
                    self.text(c, m, &inner, pos);
                }
                _ => {}
            }
        }
    }

    /// The font of text in `id`: the cascade's, with the presentation attributes over it.
    fn font(&self, id: NodeId) -> Font {
        let mut f = match self.styles.get(id as usize) {
            Some(s) => Font { family: s.family, size: s.font_size, weight: s.weight, italic: s.italic },
            None => Font { family: Family::Sans, size: 16.0, weight: 400, italic: false },
        };
        // An attribute counts only where CSS didn't set it (its own or inherited from the HTML).
        let dom = self.dom;
        let mut at = id;
        loop {
            if let Some(v) = dom.attr(at, "font-size").and_then(|v| length(v, f.size)) {
                f.size = v;
                break;
            }
            if dom.tag(at) == Some("svg") {
                break;
            }
            let p = dom.parent(at);
            if p == at {
                break;
            }
            at = p;
        }
        if let Some(w) = dom.attr(id, "font-weight") {
            f.weight = match w.trim() {
                "bold" | "bolder" => 700,
                "normal" => 400,
                n => n.parse().unwrap_or(f.weight),
            };
        }
        if dom.attr(id, "font-style").is_some_and(|s| s.trim() == "italic") {
            f.italic = true;
        }
        f
    }

    fn children(&mut self, id: NodeId, m: &Matrix, pen: &Pen) {
        if self.depth > 64 {
            return;
        }
        self.depth += 1;
        for &c in self.dom.children(id) {
            if self.dom.tag(c).is_some() {
                self.element(c, m, pen, false);
            }
        }
        self.depth -= 1;
    }

    /// The pen for `id`: its parent's, changed by its own properties.
    fn pen(&self, id: NodeId, parent: &Pen) -> Pen {
        self.pen_with(id, parent, false)
    }

    /// A property of `id`: set by CSS on it, else its presentation attribute
    /// (else, with `inherited`, what CSS gave it from its ancestors).
    fn get(&self, id: NodeId, name: &str, inherited: bool) -> Option<String> {
        let css = self.styles.get(id as usize).and_then(|s| s.svg_prop(name));
        if let Some((v, true)) = css {
            return Some(v.to_string());
        }
        // (A presentation attribute is a CSS value: var() takes the element's custom properties.)
        let own = prop(self.dom, id, name).map(|v| match self.styles.get(id as usize) {
            Some(st) if v.contains("var(") => crate::style::substitute(&v, &st.vars, 0).unwrap_or_default(),
            _ => v,
        });
        own.or_else(|| css.filter(|_| inherited).map(|(v, _)| v.to_string()))
    }

    fn pen_with(&self, id: NodeId, parent: &Pen, inherited: bool) -> Pen {
        let dom = self.dom;
        let mut pen = parent.clone();
        pen.opacity = 1.0;
        if let Some(s) = self.styles.get(id as usize) {
            pen.color = s.color;
        } else if let Some(c) = prop(dom, id, "color").and_then(|v| parse_color(&v)) {
            pen.color = c;
        }
        let prop = |_: &Dom, id: NodeId, name: &str| self.get(id, name, inherited);
        if let Some(v) = prop(dom, id, "fill") {
            if v.trim() != "inherit" {
                pen.fill = paint(dom, &v, pen.color);
            }
        }
        if let Some(v) = prop(dom, id, "stroke") {
            if v.trim() != "inherit" {
                pen.stroke = paint(dom, &v, pen.color);
            }
        }
        let unit = |v: Option<String>| v.and_then(|v| v.trim().trim_end_matches('%').parse::<f32>().ok().map(|n| if v.trim().ends_with('%') { n / 100.0 } else { n }));
        if let Some(w) = prop(dom, id, "stroke-width").and_then(|v| length(&v, (self.viewport.0 * self.viewport.0 + self.viewport.1 * self.viewport.1).sqrt() / std::f32::consts::SQRT_2)) {
            pen.width = w.max(0.0);
        }
        if let Some(o) = unit(prop(dom, id, "fill-opacity")) {
            pen.fill_opacity = o.clamp(0.0, 1.0);
        }
        if let Some(o) = unit(prop(dom, id, "stroke-opacity")) {
            pen.stroke_opacity = o.clamp(0.0, 1.0);
        }
        if let Some(o) = unit(prop(dom, id, "opacity")) {
            pen.opacity = o.clamp(0.0, 1.0);
        }
        if let Some(s) = self.styles.get(id as usize) {
            pen.opacity *= s.opacity.clamp(0.0, 1.0);
        }
        pen.opacity *= parent.opacity;
        if let Some(r) = prop(dom, id, "fill-rule") {
            pen.evenodd = r.trim() == "evenodd";
        }
        if let Some(c) = prop(dom, id, "stroke-linecap") {
            pen.cap = match c.trim() {
                "round" => Cap::Round,
                "square" => Cap::Square,
                _ => Cap::Butt,
            };
        }
        let diag = (self.viewport.0 * self.viewport.0 + self.viewport.1 * self.viewport.1).sqrt() / std::f32::consts::SQRT_2;
        if let Some(d) = prop(dom, id, "stroke-dasharray") {
            let list: Option<Vec<f32>> = if d.trim() == "none" { Some(Vec::new()) } else { d.split(|c: char| c == ',' || c.is_whitespace()).filter(|v| !v.is_empty()).map(|v| length(v, diag)).collect() };
            // A negative length or a total of zero: no dashes.
            if let Some(mut l) = list.filter(|l| l.iter().all(|v| *v >= 0.0)) {
                if l.iter().sum::<f32>() <= 0.0 {
                    l.clear();
                }
                if l.len() % 2 == 1 {
                    l.extend(l.clone());
                }
                pen.dash = l;
            }
        }
        if let Some(o) = prop(dom, id, "stroke-dashoffset").and_then(|v| length(&v, diag)) {
            pen.dash_offset = o;
        }
        if let Some(m) = prop(dom, id, "stroke-miterlimit").and_then(|v| v.trim().parse::<f32>().ok()).filter(|m| *m >= 1.0) {
            pen.miter = m;
        }
        if let Some(j) = prop(dom, id, "stroke-linejoin") {
            pen.join = match j.trim() {
                "round" => Join::Round,
                "bevel" => Join::Bevel,
                _ => Join::Miter,
            };
        }
        if prop(dom, id, "visibility").is_some_and(|v| matches!(v.trim(), "hidden" | "collapse")) || self.styles.get(id as usize).is_some_and(|s| s.hidden) {
            pen.fill = None;
            pen.stroke = None;
        }
        pen
    }

    /// Fills then strokes `p` (built in device pixels under `m`).
    fn shape(&mut self, p: &Path, pen: &Pen, m: &Matrix) {
        if let Some(ink) = pen.fill {
            let bbox = user_box(p, m);
            if let Some((paint, pm)) = self.ink(ink, pen.fill_opacity * pen.opacity, m, bbox) {
                self.ctx.state.fill = paint;
                self.ctx.state.m = pm;
                self.ctx.fill_path(p, pen.evenodd);
                self.ctx.state.m = IDENTITY;
            }
        }
        if let (Some(ink), true) = (pen.stroke, pen.width > 0.0) {
            self.ctx.state.m = *m;
            self.ctx.state.line_width = pen.width;
            self.ctx.state.cap = pen.cap;
            self.ctx.state.join = pen.join;
            self.ctx.state.miter = pen.miter;
            self.ctx.state.dash = pen.dash.clone();
            self.ctx.state.dash_offset = pen.dash_offset;
            // The stroke's outline, filled with the ink (whose space may differ from the shape's).
            let mut outline = Path::default();
            for sub in self.ctx.stroke_outline(p) {
                if let Some((&first, rest)) = sub.pts.split_first() {
                    outline.move_dev(first);
                    for &q in rest {
                        outline.line_dev(q);
                    }
                    outline.close();
                }
            }
            let bbox = user_box(p, m);
            if let Some((paint, pm)) = self.ink(ink, pen.stroke_opacity * pen.opacity, m, bbox) {
                self.ctx.state.fill = paint;
                self.ctx.state.m = pm;
                self.ctx.fill_path(&outline, false);
            }
            self.ctx.state.m = IDENTITY;
        }
    }

    /// The paint for `ink`, and the transform its coordinates are in (from `m`, the shape's).
    fn ink(&self, ink: Ink, opacity: f32, m: &Matrix, bbox: Option<[f32; 4]>) -> Option<(Paint, Matrix)> {
        let g = match ink {
            Ink::Solid(c) => return Some((solid(c, opacity), *m)),
            Ink::Gradient(g) => g,
        };
        let dom = self.dom;
        let list = stops(dom, self.styles, g);
        let premuls: Vec<(f32, [f32; 4])> = list
            .iter()
            .map(|(at, c)| {
                let mut v = premul(*c);
                for x in &mut v {
                    *x *= opacity;
                }
                (*at, v)
            })
            .collect();
        if list.len() == 1 {
            return Some((Paint::Solid(premuls[0].1), *m));
        }
        let attr = |name: &str| linked(dom, g, |n| dom.attr(n, name).is_some()).and_then(|n| dom.attr(n, name));
        let user = attr("gradientUnits").is_some_and(|u| u.trim() == "userSpaceOnUse");
        let mut pm = *m;
        let (vw, vh) = self.viewport;
        let (wx, wy, wr) = if user {
            (vw, vh, (vw * vw + vh * vh).sqrt() / std::f32::consts::SQRT_2)
        } else {
            // Fractions of the shape's box (an empty box paints nothing).
            let [x, y, w, h] = bbox?;
            if w <= 0.0 || h <= 0.0 {
                return None;
            }
            pm = path::multiply(&pm, &[w, 0.0, 0.0, h, x, y]);
            (1.0, 1.0, 1.0)
        };
        if let Some(t) = attr("gradientTransform") {
            pm = path::multiply(&pm, &transform(t));
        }
        let num = |name: &str, whole: f32, default: f32| {
            attr(name)
                .and_then(|v| if user { length(v, whole) } else { fraction(v) })
                .unwrap_or(default * whole)
        };
        let shape = if dom.tag(g) == Some("radialGradient") {
            let (cx, cy, r) = (num("cx", wx, 0.5), num("cy", wy, 0.5), num("r", wr, 0.5));
            let (fx, fy, fr) = (attr("fx").map_or(cx, |_| num("fx", wx, 0.5)), attr("fy").map_or(cy, |_| num("fy", wy, 0.5)), num("fr", wr, 0.0));
            if r <= 0.0 {
                // Zero radius: the last stop's colour.
                return Some((Paint::Solid(premuls.last()?.1), *m));
            }
            crate::canvas::Gradient::Radial { c0: (fx, fy), r0: fr, c1: (cx, cy), r1: r }
        } else {
            let (x1, y1, x2, y2) = (num("x1", wx, 0.0), num("y1", wy, 0.0), num("x2", wx, 1.0), num("y2", wy, 0.0));
            if (x1, y1) == (x2, y2) {
                return Some((Paint::Solid(premuls.last()?.1), *m));
            }
            crate::canvas::Gradient::Linear { p0: (x1, y1), p1: (x2, y2) }
        };
        Some((Paint::Gradient { g: shape, stops: std::sync::Arc::new(premuls) }, pm))
    }
}

/// The box of `p` (in device pixels) in the user space `m` maps from.
fn user_box(p: &Path, m: &Matrix) -> Option<[f32; 4]> {
    let inv = path::invert(m)?;
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for sub in p.polys() {
        for &q in &sub.pts {
            let (x, y) = path::apply(&inv, q);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    (x0 <= x1).then(|| [x0, y0, x1 - x0, y1 - y0])
}

fn solid(c: Color, o: f32) -> Paint {
    let mut v = premul(c);
    for x in &mut v {
        *x *= o;
    }
    Paint::Solid(v)
}

/// The text in an element and its descendants.
fn text_of(dom: &Dom, id: NodeId) -> String {
    let mut out = String::new();
    for &c in dom.children(id) {
        match &dom.nodes[c as usize].data {
            Data::Text(t) | Data::CData(t) => out.push_str(t),
            Data::Element { .. } => out.push_str(&text_of(dom, c)),
            _ => {}
        }
    }
    out.trim().to_string()
}

/// Runs of whitespace as one space.
fn collapse(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svg_dom(markup: &str) -> (Dom, NodeId) {
        let dom = volant_core::html::parse(markup);
        let svg = (0..dom.nodes.len() as NodeId).find(|&n| dom.tag(n) == Some("svg")).unwrap();
        (dom, svg)
    }

    fn pixel(c: &Canvas, x: u32, y: u32) -> [u8; 4] {
        let k = ((y * c.width + x) * 4) as usize;
        [c.pixels[k], c.pixels[k + 1], c.pixels[k + 2], c.pixels[k + 3]]
    }

    #[test]
    fn draws_shapes_through_the_view_box() {
        let (dom, svg) = svg_dom(r#"<svg width="20" height="20" viewBox="0 0 10 10"><rect x="0" y="0" width="5" height="10" fill="red"/><circle cx="7.5" cy="5" r="2" fill="blue"/></svg>"#);
        let c = draw(&dom, svg, 20, 20, &[]).unwrap();
        assert_eq!(pixel(&c, 4, 10), [255, 0, 0, 255]);
        assert_eq!(pixel(&c, 15, 10), [0, 0, 255, 255]);
        assert_eq!(pixel(&c, 15, 1)[3], 0);
        assert_eq!(natural_size(&dom, svg), (Some(20.0), Some(20.0)));
    }

    #[test]
    fn uses_symbols_and_transforms() {
        let (dom, svg) = svg_dom(r##"<svg width="10" height="10"><defs><symbol id="s" viewBox="0 0 1 1"><path d="M0 0H1V1H0z"/></symbol></defs><g transform="translate(5 0)"><use href="#s" width="5" height="5" fill="lime"/></g></svg>"##);
        let c = draw(&dom, svg, 10, 10, &[]).unwrap();
        assert_eq!(pixel(&c, 7, 2), [0, 255, 0, 255]);
        assert_eq!(pixel(&c, 2, 2)[3], 0);
        assert_eq!(pixel(&c, 7, 7)[3], 0);
    }

    #[test]
    fn css_beats_presentation_attributes() {
        let html = r#"<style>svg { color: blue } .a { fill: currentColor }</style><svg width="10" height="10"><g fill="red"><rect class="a" width="5" height="10" fill="yellow"/><rect x="5" width="5" height="10"/></g></svg>"#;
        let dom = volant_core::html::parse(html);
        let svg = (0..dom.nodes.len() as NodeId).find(|&n| dom.tag(n) == Some("svg")).unwrap();
        let styled = crate::style::compute(&dom, &crate::style_sheets(&dom), &crate::css::Env { width: 100.0, height: 100.0, dark: false });
        let c = draw(&dom, svg, 10, 10, &styled.styles).unwrap();
        assert_eq!(pixel(&c, 2, 5), [0, 0, 255, 255]);
        assert_eq!(pixel(&c, 7, 5), [255, 0, 0, 255]);
    }

    #[test]
    fn paints_gradients() {
        let (dom, svg) = svg_dom(r##"<svg width="100" height="10"><linearGradient id="g"><stop offset="0" stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient><rect width="100" height="10" fill="url(#g)"/></svg>"##);
        let c = draw(&dom, svg, 100, 10, &[]).unwrap();
        let (l, r) = (pixel(&c, 1, 5), pixel(&c, 98, 5));
        assert!(l[0] > 240 && l[2] < 15, "{l:?}");
        assert!(r[2] > 240 && r[0] < 15, "{r:?}");
        let mid = pixel(&c, 50, 5);
        assert!((100..160).contains(&mid[0]) && (100..160).contains(&mid[2]), "{mid:?}");
    }

    #[test]
    fn clips_to_clip_paths() {
        let (dom, svg) = svg_dom(r##"<svg width="10" height="10"><clipPath id="c"><rect width="5" height="10"/></clipPath><rect width="10" height="10" fill="lime" clip-path="url(#c)"/></svg>"##);
        let c = draw(&dom, svg, 10, 10, &[]).unwrap();
        assert_eq!(pixel(&c, 2, 5), [0, 255, 0, 255]);
        assert_eq!(pixel(&c, 7, 5)[3], 0);
    }

    #[test]
    fn vector_images_have_partial_sizes() {
        let v = VectorImage::load(br#"<svg xmlns="http://www.w3.org/2000/svg" width="100%" viewBox="0 0 4 2"/>"#).unwrap();
        assert_eq!((v.width, v.height, v.ratio), (None, None, Some(0.5)));
        assert_eq!(v.concrete(300.0, 150.0), (300.0, 150.0));
        assert_eq!(v.concrete(100.0, 100.0), (100.0, 50.0));
        let v = VectorImage::load(br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="6"/>"#).unwrap();
        assert_eq!((v.width, v.height, v.ratio), (Some(8.0), Some(6.0), Some(0.75)));
    }

    #[test]
    fn svg_documents_are_pictures() {
        let doc = br#"<?xml version="1.0"?><!-- logo --><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 10"><style>.a{fill:#00f}</style><rect class="a" width="20" height="10"/></svg>"#;
        assert!(sniff(doc));
        assert!(!sniff(b"<html><svg></svg>"));
        let (w, h, c) = picture(doc, 1.0).unwrap();
        assert_eq!((w, h), (300.0, 150.0));
        assert_eq!(pixel(&c, 150, 75), [0, 0, 255, 255]);
    }

    #[test]
    fn dashes_strokes() {
        let (dom, svg) = svg_dom(r#"<svg width="20" height="4"><line x1="0" y1="2" x2="20" y2="2" stroke="black" stroke-width="4" stroke-dasharray="5"/></svg>"#);
        let c = draw(&dom, svg, 20, 4, &[]).unwrap();
        assert_eq!(pixel(&c, 2, 2)[3], 255);
        assert_eq!(pixel(&c, 7, 2)[3], 0);
        assert_eq!(pixel(&c, 12, 2)[3], 255);
    }

    #[test]
    fn parses_transform_lists() {
        assert_eq!(length("3e2px", 0.0), Some(300.0));
        assert_eq!(length("30000.000000000000000E-2px", 0.0), Some(300.0));
        assert_eq!(length("1.5em", 0.0), Some(24.0));
        let m = transform("translate(10,20) scale(2)");
        assert_eq!(path::apply(&m, (1.0, 1.0)), (12.0, 22.0));
    }
}
