//! Draws the jet's movements as an SVG sheet, to look at: `cargo run -p volant-core --example jet > jet.svg`
use volant_core::jet::{Look, Perch, Picture, Show};

fn main() {
    let (w, h) = (1060.0, 844.0);
    let dark = std::env::args().any(|a| a == "dark");
    let by = std::env::args().any(|a| a == "by");
    let cols = 4;
    let mut out = String::new();
    let mut show = Show::default();
    show.set_look(if dark { Look::Night } else { Look::Day });
    let mut n = 0;
    let mut put = |s: &Show, label: String| {
        let mut p = Picture::default();
        let from = std::time::Instant::now();
        s.draw(&mut p);
        let took = from.elapsed().as_micros();
        let (x, y) = ((n % cols) as f64 * (w + 20.0), (n / cols) as f64 * (h + 20.0));
        n += 1;
        out += &format!("<svg x='{x}' y='{y}' width='{w}' height='{h}'><rect width='100%' height='100%' fill='{}'/><text x='20' y='40' font-size='26' fill='gray'>{label} · {} shapes · {took} µs</text><g opacity='{}'>", if dark { "#1c1c1e" } else { "#fff" }, p.shapes.len(), s.opacity());
        out += &format!("<rect x='390' y='250' width='280' height='62' rx='10' fill='gray' opacity='.3'/><rect x='250' y='340' width='560' height='52' rx='14' fill='gray' opacity='.2'/>");
        for s in &p.shapes {
            let pts: Vec<String> = p.corners(s).iter().map(|q| format!("{:.2},{:.2}", q[0], q[1])).collect();
            let c = s.color.map(|v| (v * 255.0).round());
            let fill = format!("rgb({},{},{})", c[0], c[1], c[2]);
            out += &format!("<polygon points='{}' fill='{fill}' fill-opacity='{}'{}/>", pts.join(" "), s.color[3], if s.edge { format!(" stroke='{fill}' stroke-width='.6' stroke-linejoin='round'") } else { String::new() });
        }
        out += "</g></svg>";
    };
    if !by {
        show.hang(Perch { x: w / 2.0, y: 165.0, long: 190.0 });
        for i in 0..12 {
            if i > 5 { show.point(900.0, 700.0) }
            if i == 9 { show.twitch() }
            for _ in 0..if i < 3 { 12 } else { 60 } { show.step(1.0 / 60.0); }
            put(&show, format!("hanging {i}"));
        }
    }
    show.fly((w, h));
    for i in 0..24 {
        for _ in 0..4 { show.step(1.0 / 60.0); }
        put(&show, format!("{:.2} s", (i + 1) as f64 * 4.0 / 60.0));
    }
    let rows = (n + cols - 1) / cols;
    println!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {} {}'>{out}</svg>", cols as f64 * (w + 20.0), rows as f64 * (h + 20.0));
}
