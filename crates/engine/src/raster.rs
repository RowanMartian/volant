//! Draws a laid-out page into pixels with no system libraries, so a page
//! can be rendered and compared anywhere (the reftest runner does this on
//! Linux CI). It's deterministic, not pretty: edges get exact area coverage,
//! rounded corners are supersampled, and text is drawn as one mark per
//! character, filling the glyph's advance with a pattern that depends on the
//! character. Different text draws differently and the same text draws the
//! same, which is all a comparison needs. The Ahem test font, whose glyphs
//! are boxes, is drawn exactly.

use crate::fonts::{Font, Fonts};
use crate::layout::{Item, Page};
use crate::style::{Color, Family};
use std::collections::HashMap;

/// A decoded picture: `width` x `height` RGBA pixels, row by row.
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// An RGBA canvas.
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Copy)]
struct Shape {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
}

impl Shape {
    /// How much of the pixel at (px, py) the shape covers, 0 to 1.
    fn coverage(&self, px: u32, py: u32) -> f32 {
        let (x0, y0) = (px as f32, py as f32);
        let ox = (self.x + self.w).min(x0 + 1.0) - self.x.max(x0);
        let oy = (self.y + self.h).min(y0 + 1.0) - self.y.max(y0);
        if ox <= 0.0 || oy <= 0.0 {
            return 0.0;
        }
        let r = self.r.min(self.w / 2.0).min(self.h / 2.0);
        // Near a rounded corner: sample a 4 x 4 grid.
        if r > 0.0 {
            let near = |v: f32, lo: f32, hi: f32| v < lo + r || v + 1.0 > hi - r;
            if near(x0, self.x, self.x + self.w) && near(y0, self.y, self.y + self.h) {
                let mut n = 0;
                for sy in 0..4 {
                    for sx in 0..4 {
                        if self.contains(x0 + (sx as f32 + 0.5) / 4.0, y0 + (sy as f32 + 0.5) / 4.0, r) {
                            n += 1;
                        }
                    }
                }
                return n as f32 / 16.0;
            }
        }
        ox * oy
    }

    fn contains(&self, x: f32, y: f32, r: f32) -> bool {
        if x < self.x || y < self.y || x > self.x + self.w || y > self.y + self.h {
            return false;
        }
        let cx = x.max(self.x + r).min((self.x + self.w - r).max(self.x + r));
        let cy = y.max(self.y + r).min((self.y + self.h - r).max(self.y + r));
        (x - cx) * (x - cx) + (y - cy) * (y - cy) <= r * r
    }
}

impl Canvas {
    pub fn new(width: u32, height: u32, bg: Color) -> Canvas {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for _ in 0..width * height {
            rgba.extend_from_slice(&[bg.r, bg.g, bg.b, 255]);
        }
        Canvas { width, height, rgba }
    }

    /// A transparent canvas (what a transformed box draws into first).
    fn clear(width: u32, height: u32) -> Canvas {
        Canvas { width, height, rgba: vec![0; (width * height * 4) as usize] }
    }

    /// Blends `color` over the pixel with this much coverage.
    fn blend(&mut self, px: u32, py: u32, color: [u8; 4], cover: f32) {
        let a = color[3] as f32 / 255.0 * cover;
        if a <= 0.0 {
            return;
        }
        let k = ((py * self.width + px) * 4) as usize;
        let da = self.rgba[k + 3];
        if da == 255 {
            for c in 0..3 {
                let d = self.rgba[k + c] as f32;
                self.rgba[k + c] = (d + (color[c] as f32 - d) * a).round() as u8;
            }
            return;
        }
        // Over a see-through pixel (in a transformed box's own canvas).
        let da = da as f32 / 255.0;
        let out = a + da * (1.0 - a);
        for c in 0..3 {
            let d = self.rgba[k + c] as f32;
            self.rgba[k + c] = ((color[c] as f32 * a + d * da * (1.0 - a)) / out).round().min(255.0) as u8;
        }
        self.rgba[k + 3] = (out * 255.0).round() as u8;
    }

    /// Draws `layer` (a transformed box's canvas) through the matrix `m`, clipped.
    fn composite(&mut self, layer: &Canvas, m: [f32; 6], clips: &[Shape]) {
        let Some(inv) = crate::layout::mat_invert(m) else { return };
        // What the layer drew.
        let (mut l, mut t, mut r, mut b) = (u32::MAX, u32::MAX, 0, 0);
        for py in 0..layer.height {
            for px in 0..layer.width {
                if layer.rgba[((py * layer.width + px) * 4 + 3) as usize] > 0 {
                    l = l.min(px);
                    t = t.min(py);
                    r = r.max(px + 1);
                    b = b.max(py + 1);
                }
            }
        }
        if l >= r || t >= b {
            return;
        }
        let (bx, by, bw, bh) = crate::layout::mat_bounds(m, l as f32, t as f32, (r - l) as f32, (b - t) as f32);
        let Some((x0, y0, x1, y1)) = self.span(Shape { x: bx, y: by, w: bw, h: bh, r: 0.0 }, clips) else { return };
        let texel = |x: i64, y: i64| -> [f32; 4] {
            if x < 0 || y < 0 || x >= layer.width as i64 || y >= layer.height as i64 {
                return [0.0; 4];
            }
            let k = ((y as u32 * layer.width + x as u32) * 4) as usize;
            let a = layer.rgba[k + 3] as f32 / 255.0;
            [layer.rgba[k] as f32 * a, layer.rgba[k + 1] as f32 * a, layer.rgba[k + 2] as f32 * a, a]
        };
        for py in y0..y1 {
            for px in x0..x1 {
                let mut cover = 1.0;
                for k in clips {
                    cover *= k.coverage(px, py);
                }
                if cover <= 0.0 {
                    continue;
                }
                // The layer under this pixel's centre, blended from the four nearest texels.
                let (sx, sy) = crate::layout::mat_apply(inv, px as f32 + 0.5, py as f32 + 0.5);
                let (fx, fy) = (sx - 0.5, sy - 0.5);
                let (ix, iy) = (fx.floor() as i64, fy.floor() as i64);
                let (wx, wy) = (fx - ix as f32, fy - iy as f32);
                let mut p = [0.0f32; 4];
                for (dx, dy, w) in [(0, 0, (1.0 - wx) * (1.0 - wy)), (1, 0, wx * (1.0 - wy)), (0, 1, (1.0 - wx) * wy), (1, 1, wx * wy)] {
                    if w > 0.0 {
                        let t = texel(ix + dx, iy + dy);
                        for c in 0..4 {
                            p[c] += t[c] * w;
                        }
                    }
                }
                if p[3] <= 0.0 {
                    continue;
                }
                let color = [(p[0] / p[3]).round().min(255.0) as u8, (p[1] / p[3]).round().min(255.0) as u8, (p[2] / p[3]).round().min(255.0) as u8, (p[3] * 255.0).round().min(255.0) as u8];
                self.blend(px, py, color, cover);
            }
        }
    }

    /// Fills a shape, clipped by `clips`.
    fn fill(&mut self, s: Shape, color: [u8; 4], clips: &[Shape]) {
        let Some((x0, y0, x1, y1)) = self.span(s, clips) else { return };
        for py in y0..y1 {
            for px in x0..x1 {
                let mut c = s.coverage(px, py);
                for k in clips {
                    if c <= 0.0 {
                        break;
                    }
                    c *= k.coverage(px, py);
                }
                if c > 0.0 {
                    self.blend(px, py, color, c);
                }
            }
        }
    }

    /// The pixels a shape can touch, inside the canvas and the clips.
    fn span(&self, s: Shape, clips: &[Shape]) -> Option<(u32, u32, u32, u32)> {
        let (mut l, mut t, mut r, mut b) = (s.x, s.y, s.x + s.w, s.y + s.h);
        for k in clips {
            l = l.max(k.x);
            t = t.max(k.y);
            r = r.min(k.x + k.w);
            b = b.min(k.y + k.h);
        }
        let x0 = l.floor().max(0.0) as u32;
        let y0 = t.floor().max(0.0) as u32;
        let x1 = (r.ceil().max(0.0) as u32).min(self.width);
        let y1 = (b.ceil().max(0.0) as u32).min(self.height);
        (x0 < x1 && y0 < y1).then_some((x0, y0, x1, y1))
    }

    /// Draws a background image's tiles over `area` in one pass (no seams between tiles):
    /// each pixel takes the texel under its centre.
    fn tiled(&mut self, area: Shape, bmp: &Bitmap, (ox, oy): (f32, f32), (tw, th): (f32, f32), (sx, sy): (f32, f32), clips: &[Shape]) {
        if bmp.width == 0 || bmp.height == 0 || tw <= 0.0 || th <= 0.0 {
            return;
        }
        let Some((x0, y0, x1, y1)) = self.span(area, clips) else { return };
        // Where in a tile a point falls, if it's on one.
        let within = |c: f32, o: f32, size: f32, step: f32| -> Option<f32> {
            let d = c - o;
            let d = if step > 0.0 { d - (d / step).floor() * step } else { d };
            (d >= 0.0 && d < size).then_some(d)
        };
        for py in y0..y1 {
            let Some(v) = within(py as f32 + 0.5, oy, th, sy) else { continue };
            let v = ((v / th * bmp.height as f32) as u32).min(bmp.height - 1);
            for px in x0..x1 {
                let Some(u) = within(px as f32 + 0.5, ox, tw, sx) else { continue };
                let mut c = area.coverage(px, py);
                for k in clips {
                    c *= k.coverage(px, py);
                }
                if c <= 0.0 {
                    continue;
                }
                let u = ((u / tw * bmp.width as f32) as u32).min(bmp.width - 1);
                let k = ((v * bmp.width + u) * 4) as usize;
                let p = [bmp.rgba[k], bmp.rgba[k + 1], bmp.rgba[k + 2], bmp.rgba[k + 3]];
                self.blend(px, py, p, c);
            }
        }
    }

    /// Draws a picture scaled to fill the box (nearest pixel), clipped.
    fn image(&mut self, s: Shape, bmp: &Bitmap, clips: &[Shape]) {
        if bmp.width == 0 || bmp.height == 0 || s.w <= 0.0 || s.h <= 0.0 {
            return;
        }
        let Some((x0, y0, x1, y1)) = self.span(s, clips) else { return };
        for py in y0..y1 {
            for px in x0..x1 {
                let mut c = s.coverage(px, py);
                for k in clips {
                    c *= k.coverage(px, py);
                }
                if c <= 0.0 {
                    continue;
                }
                let u = (((px as f32 + 0.5 - s.x) / s.w * bmp.width as f32) as u32).min(bmp.width - 1);
                let v = (((py as f32 + 0.5 - s.y) / s.h * bmp.height as f32) as u32).min(bmp.height - 1);
                let k = ((v * bmp.width + u) * 4) as usize;
                let p = [bmp.rgba[k], bmp.rgba[k + 1], bmp.rgba[k + 2], bmp.rgba[k + 3]];
                self.blend(px, py, p, c);
            }
        }
    }
}

/// Whether text in this font is set in Ahem (the box font CSS tests use).
pub fn is_ahem(font: &Font) -> bool {
    matches!(font.family, Family::Face(i) if crate::fonts::face_info(i).is_some_and(|(n, _)| n == "ahem"))
}

fn rgba(c: Color) -> [u8; 4] {
    [c.r, c.g, c.b, c.a]
}

/// A small, stable hash of a character, for its mark's pattern.
fn mark_bits(c: char) -> u32 {
    let mut h = (c as u32).wrapping_mul(0x9E37_79B1);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85EB_CA77);
    h ^= h >> 13;
    // Never blank: a printing character always leaves a mark.
    h | 1
}

fn text(cv: &mut Canvas, x: f32, base: f32, s: &str, font: &Font, color: Color, fonts: &dyn Fonts, clips: &[Shape]) {
    let col = rgba(color);
    let size = font.size;
    let ahem = is_ahem(font);
    let mut pen = x;
    let mut buf = [0u8; 4];
    for c in s.chars() {
        let adv = fonts.width(c.encode_utf8(&mut buf), font);
        if !c.is_whitespace() && !matches!(c, '\u{200B}' | '\u{FEFF}' | '\u{AD}') {
            if ahem {
                // Ahem: 'p' is the descent's box, 'É' the ascent's, everything else the whole em.
                let (top, h) = match c {
                    'p' => (base, size * 0.2),
                    'É' => (base - size * 0.8, size * 0.8),
                    _ => (base - size * 0.8, size),
                };
                cv.fill(Shape { x: pen, y: top, w: adv, h, r: 0.0 }, col, clips);
            } else {
                // A 3 x 4 grid of cells over the glyph's advance and x-height-ish band.
                let bits = mark_bits(c);
                let (gw, gh) = (adv * 0.8, size * 0.6);
                let (gx, gy) = (pen + adv * 0.1, base - gh);
                for cell in 0..12 {
                    if bits >> cell & 1 == 1 {
                        let (cx, cy) = ((cell % 3) as f32, (cell / 3) as f32);
                        cv.fill(Shape { x: gx + cx * gw / 3.0, y: gy + cy * gh / 4.0, w: gw / 3.0, h: gh / 4.0, r: 0.0 }, col, clips);
                    }
                }
            }
        }
        pen += adv;
    }
}

/// Draws `page` scrolled to the top into a `width` x `height` canvas
/// (fixed and sticky boxes last, as they're on top).
pub fn draw(page: &Page, width: u32, height: u32, fonts: &dyn Fonts, images: &HashMap<String, Bitmap>) -> Canvas {
    let bg = if page.background.a == 0 { Color { r: 255, g: 255, b: 255, a: 255 } } else { page.background };
    let mut cv = Canvas::new(width, height, bg);
    let view_h = height as f32;
    let mut order: Vec<(usize, f32)> = Vec::with_capacity(page.items.len());
    for (range, layer) in page.paint_runs() {
        let dy = layer.map_or(0.0, |l| page.layer_offset(&page.layers[l], 0.0, view_h));
        order.extend(range.map(|i| (i, dy)));
    }
    let mut clips: Vec<Shape> = Vec::new();
    // What each open Clip or Transform was (true: a transform), and for each transform the
    // canvas and clips it set aside.
    let mut frames: Vec<bool> = Vec::new();
    let mut set_aside: Vec<(Canvas, Vec<Shape>, [f32; 6])> = Vec::new();
    for (i, dy) in order {
        match &page.items[i] {
            Item::Rect { x, y, w, h, color, radius } => cv.fill(snapped(*x, y + dy, *w, *h, *radius), rgba(*color), &clips),
            Item::Image { x, y, w, h, src, radius } => {
                if let Some(b) = images.get(src) {
                    cv.image(snapped(*x, y + dy, *w, *h, *radius), b, &clips);
                } else if let Some(p) = page.pictures.get(src) {
                    // Premultiplied: unpremultiplied for blending.
                    let img = crate::canvas::Image { width: p.width, height: p.height, rgba: p.pixels.clone() };
                    let b = Bitmap { width: p.width, height: p.height, rgba: img.straight() };
                    cv.image(snapped(*x, y + dy, *w, *h, *radius), &b, &clips);
                }
            }
            Item::Text { x, y, text: t, font, color, underline, strike, .. } => {
                text(&mut cv, *x, y + dy, t, font, *color, fonts, &clips);
                let w = fonts.width(t, font);
                let th = (font.size / 14.0).max(1.0);
                if *underline {
                    cv.fill(Shape { x: *x, y: y + dy + font.size * 0.1, w, h: th, r: 0.0 }, rgba(*color), &clips);
                }
                if *strike {
                    cv.fill(Shape { x: *x, y: y + dy - font.size * 0.3, w, h: th, r: 0.0 }, rgba(*color), &clips);
                }
            }
            Item::Tiled { x, y, w, h, radius, src, ox, oy, tw, th, sx, sy } => {
                // (On the pixel grid like a box, the tiles moved with it.)
                let shape = snapped(*x, y + dy, *w, *h, *radius);
                let (ox, oy) = if *radius > 0.0 { (*ox, oy + dy) } else { (ox + shape.x - x, oy + dy + shape.y - (y + dy)) };
                if let Some(b) = images.get(src) {
                    cv.tiled(shape, b, (ox, oy), (*tw, *th), (*sx, *sy), &clips);
                } else if let Some(p) = page.pictures.get(src) {
                    let img = crate::canvas::Image { width: p.width, height: p.height, rgba: p.pixels.clone() };
                    let b = Bitmap { width: p.width, height: p.height, rgba: img.straight() };
                    cv.tiled(shape, &b, (ox, oy), (*tw, *th), (*sx, *sy), &clips);
                }
            }
            Item::Clip { x, y, w, h, radius } => {
                clips.push(snapped(*x, y + dy, *w, *h, *radius));
                frames.push(false);
            }
            Item::Transform { m } => {
                // Drawn into a canvas of its own, then through the matrix.
                let m = crate::layout::mat_moved(*m, 0.0, dy);
                let under = std::mem::replace(&mut cv, Canvas::clear(width, height));
                set_aside.push((under, std::mem::take(&mut clips), m));
                frames.push(true);
            }
            Item::Unclip => match frames.pop() {
                Some(true) => {
                    if let Some((under, outer, m)) = set_aside.pop() {
                        let layer = std::mem::replace(&mut cv, under);
                        clips = outer;
                        cv.composite(&layer, m, &clips);
                    }
                }
                _ => {
                    clips.pop();
                }
            },
        }
    }
    cv
}

/// A box's area on the pixel grid: square boxes and pictures snap to whole pixels, as
/// browsers paint them, so neighbours meet with no seam. (Rounded ones keep their edges.)
fn snapped(x: f32, y: f32, w: f32, h: f32, r: f32) -> Shape {
    if r > 0.0 {
        return Shape { x, y, w, h, r };
    }
    let (x0, y0, x1, y1) = (x.round(), y.round(), (x + w).round(), (y + h).round());
    Shape { x: x0, y: y0, w: x1 - x0, h: y1 - y0, r: 0.0 }
}

/// Where the tiles of a background image go within the spans `xs` and `ys`: from `(ox, oy)`,
/// `size` each, every `step` (0: only the one on that axis).
pub fn tiles(xs: (f32, f32), ys: (f32, f32), (ox, oy): (f32, f32), (tw, th): (f32, f32), (sx, sy): (f32, f32)) -> Vec<(f32, f32)> {
    let span = |(a, b): (f32, f32), o: f32, size: f32, step: f32| -> Vec<f32> {
        if step <= 0.0 {
            return if o < b && o + size > a { vec![o] } else { Vec::new() };
        }
        let first = ((a - o) / step).floor() as i64;
        let last = ((b - o) / step).ceil() as i64;
        (first..last.min(first + 100_000)).map(|k| o + k as f32 * step).filter(|p| *p < b && p + size > a).collect()
    };
    let (cols, rows) = (span(xs, ox, tw, sx), span(ys, oy, th, sy));
    if cols.len() * rows.len() > 2_000_000 {
        return Vec::new();
    }
    rows.iter().flat_map(|y| cols.iter().map(move |x| (*x, *y))).collect()
}

/// How two canvases differ: (pixels that differ, the largest channel difference).
pub fn diff(a: &Canvas, b: &Canvas) -> (u64, u8) {
    let (mut n, mut most) = (0u64, 0u8);
    for (p, q) in a.rgba.chunks_exact(4).zip(b.rgba.chunks_exact(4)) {
        let d = (0..3).map(|c| p[c].abs_diff(q[c])).max().unwrap_or(0);
        if d > 0 {
            n += 1;
            most = most.max(d);
        }
    }
    (n, most)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ApproxFonts, NoImages};

    fn at(cv: &Canvas, x: u32, y: u32) -> [u8; 3] {
        let k = ((y * cv.width + x) * 4) as usize;
        [cv.rgba[k], cv.rgba[k + 1], cv.rgba[k + 2]]
    }

    #[test]
    fn draws_boxes_clips_and_text() {
        let html = "<body style='margin:0'><div style='width:50px;height:20px;background:#00ff00'></div>\
                    <div style='width:30px;height:30px;overflow:hidden'><div style='width:60px;height:60px;background:#0000ff'></div></div>\
                    <p style='margin:0;font:20px Ahem;color:#000'>X</p>";
        let page = crate::render(html, "", 100.0, &ApproxFonts, &NoImages);
        let cv = draw(&page, 100, 100, &ApproxFonts, &HashMap::new());
        assert_eq!(at(&cv, 10, 10), [0, 255, 0]);
        assert_eq!(at(&cv, 60, 10), [255, 255, 255]);
        assert_eq!(at(&cv, 20, 40), [0, 0, 255]);
        assert_eq!(at(&cv, 40, 40), [255, 255, 255], "the overflow clips");
        // Ahem's X is a solid 20px box.
        assert_eq!(at(&cv, 5, 55), [0, 0, 0]);
        assert_eq!(at(&cv, 25, 55), [255, 255, 255]);
        let same = draw(&page, 100, 100, &ApproxFonts, &HashMap::new());
        assert_eq!(diff(&cv, &same), (0, 0));
        let other = crate::render(&html.replace(">X<", ">Y<").replace("Ahem", "serif"), "", 100.0, &ApproxFonts, &NoImages);
        let ab = crate::render(&html.replace("Ahem", "serif"), "", 100.0, &ApproxFonts, &NoImages);
        assert!(diff(&draw(&other, 100, 100, &ApproxFonts, &HashMap::new()), &draw(&ab, 100, 100, &ApproxFonts, &HashMap::new())).0 > 0, "different text draws differently");
    }
}
