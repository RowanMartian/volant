//! The part of `--smoke-test` about the Mac's own look: nothing is elsewhere or
//! another size in it, it comes and goes with everything where it is, and what
//! it looks like and costs.

use super::smoke::Step;
use super::{actions, anim, find, glass, lights, rect, sheet, theme, ui, Browser};
use crate::shared::pages::handle;
use objc2_app_kit::NSView;
use objc2_foundation::NSRect;
use std::sync::{Arc, Mutex};
use volant_core::store::Appearance;

/// Where everything in the window is, apart from the glass itself.
fn places(b: &Browser) -> Vec<NSRect> {
    fn go(v: &NSView, root: &NSView, all: &mut Vec<NSRect>) {
        all.push(v.convertRect_toView(v.bounds(), Some(root)));
        v.subviews().iter().filter(|v| !glass::is_glass(v)).for_each(|v| go(&v, root, all));
    }
    let mut all = Vec::new();
    go(&b.ui.root, &b.ui.root, &mut all);
    all.extend(lights::middles(&b.window).iter().map(|m| rect(m.0, m.1, 0.0, 0.0)));
    all
}

fn turn(b: &mut Browser, on: bool) {
    handle(b, None, "set", if on { "glass=1" } else { "glass=0" });
}

/// The same places with it and without it.
fn same(secs: f64, when: &'static str, name: &'static str) -> Vec<Step> {
    let was: Arc<Mutex<Vec<NSRect>>> = Arc::default();
    let (a, c) = (was.clone(), was);
    vec![
        (secs, Box::new(move |b, t| {
            *a.lock().unwrap() = places(b);
            t.check(&format!("{when}: there's no glass before it's asked for {:?}", glass::count(b)), glass::count(b) == (0, 0));
            turn(b, true);
        })),
        (0.8, Box::new(move |b, t| {
            let (was, now, n) = (c.lock().unwrap(), places(b), glass::count(b));
            let off = was.iter().zip(&now).filter(|(a, b)| a != b).count() + was.len().abs_diff(now.len());
            t.check(&format!("{when}: all {} parts are where they were, and as large ({off} aren't)", was.len()), off == 0 && was.len() > 60);
            t.check(&format!("{when}: it's of glass {n:?}"), n.1 > 0 && (n.0 > 4 || !glass::is_liquid()));
            (t.shot)(name);
        })),
    ]
}

fn shot(secs: f64, name: &'static str) -> Step {
    (secs, Box::new(move |_, t| (t.shot)(name)))
}

fn shade(secs: f64, a: Appearance) -> Step {
    (secs, Box::new(move |b, _| {
        theme::apply_appearance(a, b.mtm);
        theme::refresh(b);
    }))
}

fn go(secs: f64, url: &'static str) -> Step {
    (secs, Box::new(move |b, _| actions::open_or_switch(b, url)))
}

pub fn steps() -> Vec<Step> {
    let mut all: Vec<Step> = vec![
        (0.3, Box::new(|b, t| {
            t.check("it's off by itself", !b.settings.glass && !glass::on());
            t.say(&format!("this Mac has Liquid Glass: {}", glass::is_liquid()));
            theme::apply_appearance(Appearance::Light, b.mtm);
            theme::refresh(b);
            b.settings.onboarded = true;
            for u in ["https://example.com/", "volant://history", "volant://bookmarks", "https://www.iana.org/help/example-domains"] {
                actions::open_tab(b, u, false);
            }
            actions::open_or_switch(b, "https://example.com/");
        })),
    ];
    all.extend(same(3.0, "at the side", "g01-side"));
    all.push((0.1, Box::new(|b, _| super::smoke_tabs::rest_on(b, 1))));
    all.push(shot(0.6, "g02-side-over"));
    all.push((0.1, Box::new(|b, _| {
        let at = b.ui.address.clone();
        actions::asked(super::views::Kind::Address, 0, &at);
    })));
    all.push(shot(0.10, "g03-menu-early"));
    all.push(shot(0.8, "g04-menu"));
    all.push((0.1, Box::new(|b, _| {
        sheet::close();
        actions::open_or_switch(b, "https://www.iana.org/help/example-domains");
        find::open(b);
    })));
    all.push(shot(1.5, "g05-find"));
    all.push((0.1, Box::new(|b, _| {
        find::close(b);
        super::help::about(b);
    })));
    all.push(shot(0.9, "g06-about"));
    all.push((0.1, Box::new(|b, _| {
        sheet::close();
        super::command::open(b, super::command::Mode::NewTab, "exa");
    })));
    all.push(shot(0.9, "g07-command"));
    all.push((0.1, Box::new(|b, _| super::command::close(b))));
    all.push(go(0.2, "volant://settings"));
    all.push(shot(1.8, "g08-settings"));
    all.push(go(0.2, "volant://newtab"));
    all.push(shot(1.8, "g09-newtab"));
    all.push(go(0.2, "volant://welcome"));
    all.push((1.2, Box::new(|b, _| super::smoke::js(b, "show(steps.findIndex((x) => x.dataset.step === 'style'))"))));
    all.push(shot(1.0, "g10-welcome"));
    all.push(shade(0.1, Appearance::Dark));
    all.push(go(0.2, "volant://settings"));
    all.push(shot(1.5, "g11-dark"));
    all.push((0.1, Box::new(|b, _| crate::shared::spaces::private(b))));
    all.push(shot(1.6, "g12-private"));
    all.push((0.1, Box::new(|b, _| crate::shared::spaces::close_private(b))));
    all.push((0.8, Box::new(|b, _| {
        turn(b, false);
        ui::turn(b, true);
    })));
    all.extend(same(1.6, "along the top, in dark", "g13-top-dark"));
    all.push(shade(0.1, Appearance::Light));
    all.push(shot(0.8, "g14-top"));
    // From one to the other and back, with everything there.
    all.push((0.1, Box::new(|b, _| ui::turn(b, false))));
    all.push(shot(0.18, "g15-way"));
    all.push((1.4, Box::new(|b, t| {
        // What it costs to come and go, and that nothing's left of it.
        let from = std::time::Instant::now();
        for i in 0..20 {
            turn(b, i % 2 == 0);
        }
        let ms = from.elapsed().as_secs_f64() * 50.0;
        t.check(&format!("nothing's left of it after ten times ({:?}, {ms:.1} ms each)", glass::count(b)), glass::count(b) == (0, 0));
        t.check("the window's buttons stayed", lights::middles(&b.window).iter().all(|m| (m.1 - lights::CENTER_Y).abs() < 1.0));
    })));
    all.push(shot(0.8, "g16-off"));
    // With things kept still, it's just there.
    all.push((0.1, Box::new(|b, _| {
        turn(b, true);
        b.settings.motion = false;
        anim::refresh(b);
        let at = b.ui.address.clone();
        actions::asked(super::views::Kind::Address, 0, &at);
    })));
    all.push((0.1, Box::new(|b, t| {
        t.check("kept still, a menu's there at once", sheet::says().1);
        (t.shot)("g17-still");
        sheet::close();
        b.settings.motion = true;
        anim::refresh(b);
        turn(b, false);
    })));
    all
}
