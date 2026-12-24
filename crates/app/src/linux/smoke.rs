//! `--smoke-test`: drives the real app through its main screens, saves
//! screenshots (with ImageMagick's `import`) and a short report to
//! $VOLANT_SMOKE_DIR, then quits. CI runs this under Xvfb.

use super::command::{self, Mode};
use super::{actions, find, theme, web, with, Browser};
use volant_core::store::Appearance;

pub fn run() {
    let dir = std::env::var("VOLANT_SMOKE_DIR").unwrap_or_else(|_| "/tmp/volant-smoke".into());
    let _ = std::fs::create_dir_all(&dir);
    let shown = crate::STARTED.get().map(|s| s.elapsed().as_millis()).unwrap_or_default();
    let site = std::env::var("VOLANT_SMOKE_URL").unwrap_or_else(|_| "https://www.gnu.org/philosophy/free-sw.en.html".into());
    let site2 = site.clone();
    let shot = {
        let dir = dir.clone();
        move |name: &str| {
            let path = format!("{dir}/{name}.png");
            std::thread::spawn(move || std::process::Command::new("import").args(["-window", "root", &path]).status());
        }
    };
    type Step = (f64, Option<&'static str>, Box<dyn FnOnce(&mut Browser)>);
    let steps: Vec<Step> = vec![
        (4.0, Some("1-welcome"), Box::new(|_| {})),
        (1.5, None, Box::new(move |b| {
            b.settings.onboarded = true;
            for u in ["https://example.com/", "volant://settings", "volant://history"] {
                actions::open_tab(b, u, false);
            }
            actions::navigate(b, &site);
        })),
        (9.0, Some("2-browsing"), Box::new(|_| {})),
        (1.0, None, Box::new(|b| command::open(b, Mode::Current, ""))),
        (0.5, None, Box::new(|b| command::type_text(b, "gnu"))),
        (1.5, Some("3-command-bar"), Box::new(|_| {})),
        (1.0, None, Box::new(|b| {
            command::close(b);
            find::open(b);
        })),
        (1.0, Some("4-find"), Box::new(|_| {})),
        (1.0, None, Box::new(|b| {
            find::close(b);
            actions::toggle_reader(b);
        })),
        (3.0, Some("5-reader"), Box::new(|_| {})),
        (1.0, None, Box::new(|b| actions::open_or_switch(b, "volant://settings"))),
        (3.0, Some("6-settings"), Box::new(|_| {})),
        (1.0, None, Box::new(|b| {
            b.settings.appearance = Appearance::Dark;
            theme::refresh(b);
            for (u, t) in [("github.com", "GitHub"), ("en.wikipedia.org", "Wikipedia"), ("rust-lang.org", "Rust")] {
                b.favorites.add(u, t);
            }
            actions::open_tab(b, actions::NEWTAB, true);
        })),
        (5.0, Some("7-home-dark"), Box::new(|_| {})),
        (1.0, None, Box::new(actions::toggle_sidebar)),
        (2.0, Some("8-no-sidebar"), Box::new(|_| {})),
        (1.0, None, Box::new(move |b| {
            actions::toggle_sidebar(b);
            let title = b.tabs.list.iter().find(|t| t.url == site2).map(|t| t.title.clone()).unwrap_or_default();
            let live = b.webs.values().filter(|w| !web::uri(w).is_empty()).count();
            let rss = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
            let kb = rss.lines().find_map(|l| l.strip_prefix("Pss:")).unwrap_or("?").trim().to_string();
            let verdict = if title.is_empty() || live < 4 { "FAIL" } else { "PASS" };
            let report = format!("first page asked for {shown} ms after the process started\npage title: {title}\n{live} live pages, {} tabs\nVolant app process: {kb}\n{verdict}\n", b.tabs.len());
            eprint!("{report}");
            let _ = std::fs::write(format!("{dir}/report.txt"), report);
            super::quit();
        })),
    ];
    next(steps.into_iter(), shot);
}

fn next(mut steps: std::vec::IntoIter<(f64, Option<&'static str>, Box<dyn FnOnce(&mut Browser)>)>, shot: impl Fn(&str) + 'static) {
    let Some((secs, name, f)) = steps.next() else { return };
    super::after(secs, move || {
        with(f);
        if let Some(name) = name {
            shot(name);
        }
        next(steps, shot);
    });
}
