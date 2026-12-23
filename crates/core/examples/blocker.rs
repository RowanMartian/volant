//! Builds Volant's own blocker from filter lists and checks requests against it.
//! cargo run --release -p volant-core --example blocker -- lists/*.txt < requests.txt
//! Each request line: `url page-host type` (type: script, image, xhr, …; default other).
use std::io::BufRead;
use volant_core::blocker::{ty, type_bits, Req};

fn main() {
    let names: Vec<String> = std::env::args().skip(1).collect();
    let texts: Vec<String> = names.iter().map(|p| std::fs::read_to_string(p).expect("read list")).collect();
    let lists: Vec<(&str, &str)> = names.iter().zip(&texts).map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let t = std::time::Instant::now();
    let c = volant_core::ublock::compile_native(&lists, volant_core::ublock::Options::default());
    eprintln!("built {} network filters, {} hiding selectors in {:?}", c.native.network.len(), c.native.hiding.len(), t.elapsed());
    eprintln!("(checked on every request, largest bucket): {:?}", c.native.network.shape());
    // HIDE=page.html HOST=site: the hiding filters for that page's classes and ids.
    if let (Some(path), Some(host)) = (std::env::var_os("HIDE"), std::env::var("HOST").ok()) {
        let html = std::fs::read_to_string(path).expect("read page");
        let dom = volant_core::html::parse(&html);
        let keys = volant_core::blocker::page_keys(&dom);
        let t = std::time::Instant::now();
        let sels = c.native.hiding.selectors(&host, keys.iter().map(String::as_str), true, true);
        eprintln!("{} keys on the page: {} hiding selectors in {:?}", keys.len(), sels.len(), t.elapsed());
        for s in sels.iter().take(15) {
            eprintln!("  {s}");
        }
        if let Some(out) = std::env::var_os("SHEET") {
            let css: String = sels.iter().map(|s| format!("{s} {{ display: none !important }}\n")).collect();
            std::fs::write(out, css).expect("write sheet");
        }
        return;
    }
    let reqs: Vec<(String, String, u16)> = std::io::stdin()
        .lock()
        .lines()
        .map_while(Result::ok)
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let mut f = l.split_whitespace();
            let url = f.next().unwrap_or("").to_string();
            let page = f.next().unwrap_or("").to_string();
            let t = f.next().and_then(type_bits).unwrap_or(ty::OTHER);
            (url, page, t)
        })
        .collect();
    for (url, page, t) in &reqs {
        let b = c.native.network.blocks(&Req::new(url, page, *t));
        let n = c.native.network.candidates(&Req::new(url, page, *t));
        println!("{} {n:4} {url}", if b { "BLOCK" } else { "allow" });
    }
    if !reqs.is_empty() {
        let n = 200_000;
        let t = std::time::Instant::now();
        for i in 0..n {
            let (url, page, ty) = &reqs[i % reqs.len()];
            std::hint::black_box(c.native.network.blocks(&Req::new(url, page, *ty)));
        }
        eprintln!("{:.1} µs a request", t.elapsed().as_secs_f64() * 1e6 / n as f64);
        let t = std::time::Instant::now();
        for i in 0..n {
            let (url, page, ty) = &reqs[i % reqs.len()];
            std::hint::black_box(Req::new(url, page, *ty));
        }
        eprintln!("({:.1} µs of it reading the request)", t.elapsed().as_secs_f64() * 1e6 / n as f64);
    }
}
