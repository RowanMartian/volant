//! Draws the jet's flights as an SVG sheet, to look at: `cargo run -p volant-core --example jet > jet.svg`
//! `dark` for the night, `dash` for the one when you search, and a number for other ways past.
use volant_core::jet::{Dice, Look, Picture, Show};

fn main() {
    let (w, h) = (1060.0, 844.0);
    let has = |w: &str| std::env::args().any(|a| a == w);
    let (dark, dash) = (has("dark"), has("dash"));
    let seed = std::env::args().find_map(|a| a.parse::<u64>().ok()).unwrap_or(1);
    let (rows, cols) = (if dash { 6 } else { 8 }, 6);
    let mut out = String::new();
    let mut p = Picture::default();
    let mut show = Show::default();
    show.set_look(if dark { Look::Night } else { Look::Day });
    if dash { show.dash((w, h)) }
    for row in 0..rows {
        if !dash {
            show.end();
            show.pass((w, h), &mut Dice::new(seed + row));
        }
        for col in 0..cols {
            // A frame at a time, or six pictures over the whole of the way.
            for _ in 0..if dash { 1 } else { 14 } { show.step(1.0 / 60.0); }
            let from = std::time::Instant::now();
            show.draw(&mut p);
            let took = from.elapsed().as_micros();
            let (x, y) = (col as f64 * (w + 20.0), row as f64 * (h + 20.0));
            out += &format!("<svg x='{x}' y='{y}' width='{w}' height='{h}'><rect width='100%' height='100%' fill='{}'/><text x='20' y='40' font-size='26' fill='gray'>{} · {} shapes · {took} µs</text>", if dark { "#1c1c1e" } else { "#fff" }, seed + row, p.shapes.len());
            for s in &p.shapes {
                let pts: Vec<String> = p.corners(s).iter().map(|q| format!("{:.2},{:.2}", q[0], q[1])).collect();
                let c = s.color.map(|v| (v * 255.0).round());
                out += &format!("<polygon points='{}' fill='rgb({},{},{})' fill-opacity='{}'/>", pts.join(" "), c[0], c[1], c[2], s.color[3]);
            }
            out += "</svg>";
        }
    }
    println!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {} {}'>{out}</svg>", cols as f64 * (w + 20.0), rows as f64 * (h + 20.0));
}
