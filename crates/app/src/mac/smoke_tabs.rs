//! The part of `--smoke-test` about the tabs at the side and along the top: from
//! one to the other, pressed and dragged with the real pointer, closed, pinned,
//! scrolled, hidden, and with little room. It's filmed.

use super::smoke::{slowly, Step};
use super::tabs::tabs_in_window;
use super::{actions, anim, bar, lights, switcher, tabs, theme, ui, with, Browser};
use crate::shared::pages::handle;
use objc2_foundation::NSRect;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use volant_core::strip;

/// Where the pointer goes and what it does there.
#[derive(Clone, Copy)]
enum Hand {
    Over,
    Down,
    Pull,
    Up,
}

fn hand(at: (f64, f64), what: Hand) {
    use objc2_core_graphics::{CGEvent, CGEventTapLocation, CGEventType, CGMouseButton};
    let kind = match what {
        Hand::Over => CGEventType::MouseMoved,
        Hand::Down => CGEventType::LeftMouseDown,
        Hand::Pull => CGEventType::LeftMouseDragged,
        Hand::Up => CGEventType::LeftMouseUp,
    };
    let e = CGEvent::new_mouse_event(None, kind, objc2_foundation::NSPoint::new(at.0, at.1), CGMouseButton::Left);
    CGEvent::post(CGEventTapLocation::HIDEventTap, e.as_deref());
}

/// A place in the window, on the screen from its top left.
fn on_screen(b: &Browser, x: f64, y: f64) -> (f64, f64) {
    let (o, high) = (b.window.frame(), objc2_app_kit::NSScreen::screens(b.mtm).firstObject().map_or(0.0, |s| s.frame().size.height));
    (o.origin.x + x, high - o.origin.y - o.size.height + y)
}

/// The pointer rests on that tab.
pub fn rest_on(b: &Browser, i: usize) {
    if let Some(at) = tabs::tab_at(b, i) {
        hand(at, Hand::Over);
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1.0
}

/// What's wrong with where everything is, or nothing.
fn wrong(b: &Browser) -> Vec<String> {
    let (mut all, size) = (Vec::new(), b.ui.root.frame().size);
    let mut must = |what: &str, good: bool| if !good { all.push(what.to_string()) };
    let (rows, page) = (tabs_in_window(b), b.ui.content.frame());
    let at = |v: &objc2_app_kit::NSView| v.convertRect_toView(v.bounds(), Some(&b.ui.root));
    let end = |r: NSRect| r.origin.x + r.size.width;
    must("something still flies", !bar::flies(b));
    must("the plate isn't at the tab in front", tabs::is_marked(b));
    must("the switcher isn't right", switcher::is_right(b));
    must("something looks to be elsewhere", rows.iter().zip(&b.ui.rows).all(|(r, v)| near(anim::seen(&v.hit, &b.ui.root).origin.x, r.1.origin.x)));
    if b.settings.top {
        must("the tabs aren't in the first row", rows.iter().all(|r| near(r.1.origin.y, 10.0) && near(r.1.size.height, 34.0)));
        must("the tabs aren't beside each other", rows.windows(2).all(|w| { let gap = w[1].1.origin.x - end(w[0].1); near(gap, strip::GAP) || near(gap, strip::GAP + strip::APART) }));
        must("the tabs begin under something", b.ui.scroll.frame().origin.x > switcher::end(b) && switcher::end(b) > 100.0);
        must("the plus isn't after them", at(&b.ui.new_tab).origin.x >= end(b.ui.scroll.frame()) && near(at(&b.ui.new_tab).origin.y, 12.0));
        must("the plus is out of the window", end(at(&b.ui.new_tab)) < size.width - 40.0);
        must("the page isn't below it", near(page.origin.x, 8.0) && near(page.origin.y, 92.0) && near(end(page), size.width - 8.0) && near(page.origin.y + page.size.height, size.height - 8.0));
        let (a, h, s) = (at(&b.ui.address), at(&b.ui.holder), at(&b.ui.settings.hit));
        must("the second row overlaps", end(at(&b.ui.reload.hit)) < a.origin.x && end(a) < h.origin.x && end(h) < s.origin.x && end(s) <= size.width - 8.0);
        must("the button for the side is there", b.ui.toggle.hit.isHidden());
    } else {
        let first = rows.iter().take(3).map(|r| format!("{:.0} {:.0} {:.0}", r.1.origin.x, r.1.origin.y, r.1.size.width)).collect::<Vec<_>>().join(", ");
        must(&format!("the tabs aren't under each other: {first}"), rows.iter().all(|r| near(r.1.origin.x, 10.0) && near(r.1.size.width, 232.0)) && rows.windows(2).all(|w| w[1].1.origin.y - w[0].1.origin.y > 35.0));
        must("the page isn't beside them", near(page.origin.x, 252.0) && near(page.origin.y, 8.0) && near(end(page), size.width - 8.0));
        must("the address isn't at the side", near(b.ui.address.frame().origin.x, 10.0) && near(b.ui.address.frame().size.width, 232.0));
        must("the button to hide it isn't there", !b.ui.toggle.hit.isHidden());
    }
    all
}

/// It's all where it should be, after so long; and what it looks like.
fn right(secs: f64, what: &'static str, name: &'static str) -> Step {
    (secs, Box::new(move |b, t| {
        let all = wrong(b);
        t.check(&format!("{what}{}", if all.is_empty() { String::new() } else { format!(" ({})", all.join("; ")) }), all.is_empty());
        if !name.is_empty() {
            (t.shot)(name);
        }
    }))
}

/// Where a few things are seen at a moment of a flight.
struct Moment {
    at: f64,
    flies: bool,
    /// The first tabs and the page, from the left and the top, and the end of the address.
    all: Vec<f64>,
}

fn watch(o: Arc<Mutex<Vec<Moment>>>, from: Instant) {
    with(move |b| look(b, o, from));
}

fn look(b: &Browser, o: Arc<Mutex<Vec<Moment>>>, from: Instant) {
    let mut all: Vec<f64> = Vec::new();
    for v in b.ui.rows.iter().take(3).map(|r| &*r.hit as &objc2_app_kit::NSView).chain([&*b.ui.content as &objc2_app_kit::NSView]) {
        let r = anim::seen(v, &b.ui.root);
        all.extend([r.origin.x, r.origin.y]);
    }
    let a = anim::seen(&b.ui.address, &b.ui.root);
    all.push(a.origin.x + a.size.width);
    let at = from.elapsed().as_secs_f64();
    o.lock().unwrap().push(Moment { at, flies: bar::flies(b), all });
    if at < 1.3 {
        super::after(1.0 / 120.0, move || watch(o, from));
    }
}

/// Goes to the other layout, and says whether that was one smooth way there.
fn flight(top: bool, name: &'static str) -> Vec<Step> {
    let seen: Arc<Mutex<Vec<Moment>>> = Arc::default();
    let s = seen.clone();
    vec![
        (0.6, Box::new(move |b, _| {
            // (The first look is from before it: not from between being told to go, and going.)
            look(b, s.clone(), Instant::now());
            ui::turn(b, top);
            objc2_quartz_core::CATransaction::flush();
        })),
        (1.7, Box::new(move |_, t| {
            let all = seen.lock().unwrap();
            let on: Vec<&Moment> = all.iter().filter(|m| m.flies).collect();
            let (Some(first), Some(last), Some(end)) = (all.first(), on.last(), all.last()) else { return t.check("it was seen on the way", false) };
            // It's there before it's said to be: nothing jumps as it lands.
            let jump = last.all.iter().zip(&end.all).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
            // And none of it goes back on the way.
            let way: Vec<f64> = end.all.iter().zip(&first.all).map(|(a, b)| (a - b).signum()).collect();
            let back = all.windows(2).flat_map(|w| (0..way.len()).map(|i| (w[0].all[i] - w[1].all[i]) * way[i]).collect::<Vec<_>>()).fold(0.0, f64::max);
            // (A busy machine gets few looks at it. What's on the screen goes on without us.)
            // (The most of the way one thing goes from one look to the next, for as long as that took.)
            let far: Vec<f64> = end.all.iter().zip(&first.all).map(|(a, b)| (a - b).abs()).collect();
            let steps = all.windows(2).filter(|w| w[0].all != w[1].all).count();
            t.say(&format!("{name}: {} looks, {steps} of them different, over {:.2} s; the first tab went {:.0} and {:.0}, the page {:.0} and {:.0}", on.len(), last.at, far[0], far[1], far[6], far[7]));
            t.check(&format!("{name}: it flew, back by {back:.2} at most, and landed within {jump:.2}"), (steps > 8 || steps > 1 && on.len() < 10) && back < 1.5 && jump < 1.5);
        })),
    ]
}

pub fn steps() -> Vec<Step> {
    let dir = std::env::var("VOLANT_SMOKE_DIR").unwrap_or_default();
    let film = |name: &str, secs: u32| -> Step {
        let to = format!("{dir}/{name}.mov");
        (0.4, Box::new(move |b, _| {
            let (x, y) = on_screen(b, 0.0, 0.0);
            let s = b.window.frame().size;
            let at = format!("-R{x},{y},{},{}", s.width, s.height);
            let _ = std::process::Command::new("/usr/sbin/screencapture").args(["-x", "-v", "-V", &secs.to_string(), &at, &to]).spawn();
        }))
    };
    let mut all: Vec<Step> = vec![
        (0.3, Box::new(|b, _| {
            theme::apply_appearance(volant_core::store::Appearance::Light, b.mtm);
            theme::refresh(b);
            b.settings.onboarded = true;
            b.settings.top = false;
            for u in ["https://example.com/", "volant://history", "volant://bookmarks", "https://www.iana.org/help/example-domains", "volant://passwords", "https://example.org/"] {
                actions::open_tab(b, u, false);
            }
            actions::open_or_switch(b, "volant://settings");
        })),
        right(3.5, "the tabs are at the side to begin with", "80-side"),
        film("81-flights", 14),
        (1.6, Box::new(|_, _| {})),
    ];
    all.extend(flight(true, "to the top"));
    all.push(right(0.3, "the tabs are along the top", "82-top"));
    all.extend(flight(false, "to the side"));
    all.push(right(0.3, "and at the side again", ""));
    // Sent back when it's halfway.
    all.push((0.5, Box::new(|b, _| ui::turn(b, true))));
    all.push((0.16, Box::new(|b, t| {
        t.check("it's on its way", bar::flies(b));
        ui::turn(b, false);
    })));
    all.push((0.2, Box::new(|b, _| ui::turn(b, true))));
    all.push(right(1.4, "there and back and there, on the way", ""));

    // ---- the real pointer
    all.push((4.0, Box::new(|_, _| {})));
    all.push(film("83-hand", 16));
    all.push((1.6, Box::new(|_, _| {})));
    all.push((0.3, Box::new(|b, _| if let Some(at) = tabs::tab_at(b, 1) { hand(at, Hand::Over) })));
    all.push((0.5, Box::new(|b, t| {
        t.check("the light's at the tab the pointer's on", tabs::is_tab_lit(b, 1));
        if let Some(at) = tabs::tab_at(b, 1) {
            hand(at, Hand::Down);
            hand(at, Hand::Up);
        }
    })));
    all.push((0.6, Box::new(|b, t| t.check("a press puts the second in front", b.tabs.here().position(|t| Some(t.id) == b.tabs.active) == Some(1)))));
    all.push(right(0.1, "with the plate at it", ""));
    // Dragged past the two after it.
    let was: Arc<Mutex<(Vec<u64>, NSRect)>> = Arc::new(Mutex::new((Vec::new(), super::rect(0.0, 0.0, 0.0, 0.0))));
    let w = was.clone();
    all.push((0.3, Box::new(move |b, _| {
        *w.lock().unwrap() = (b.tabs.here().map(|t| t.id).collect(), b.window.frame());
        if let Some(at) = tabs::tab_at(b, 1) {
            hand(at, Hand::Down);
        }
    })));
    const PULLS: usize = 40;
    for i in 1..=PULLS {
        let w = was.clone();
        all.push((0.02, Box::new(move |b, _| {
            let id = w.lock().unwrap().0[1];
            // (Where it was pressed: that much of its width, twice over.)
            let wide = b.ui.rows.iter().find(|r| r.id == id).map_or(0.0, |r| r.hit.frame().size.width);
            let start = b.ui.scroll.frame().origin.x + wide + 2.0 + (wide / 2.0).min(90.0);
            hand(on_screen(b, start + (wide + 2.0) * 1.9 * i as f64 / PULLS as f64, 30.0), Hand::Pull);
        })));
        if i == PULLS / 2 {
            all.push(shot_of("84-drag"));
        }
    }
    let w = was.clone();
    all.push((0.3, Box::new(move |b, t| {
        let w = w.lock().unwrap();
        let now: Vec<u64> = b.tabs.here().map(|t| t.id).collect();
        t.check(&format!("dragged, it's two places further ({:?})", now.iter().position(|id| *id == w.0[1])), now.iter().position(|id| *id == w.0[1]) == Some(3) && now[0] == w.0[0] && now[1] == w.0[2]);
        let f = b.window.frame();
        t.check("and the window is where it was", near(f.origin.x, w.1.origin.x) && near(f.origin.y, w.1.origin.y));
        if let Some(at) = tabs::tab_at(b, 3) {
            hand(at, Hand::Up);
        }
    })));
    all.push(right(0.7, "let go, it's in its place", ""));
    // Closed one after another, with the pointer where it is. (Narrow ones have a button only in front.)
    all.push((0.3, Box::new(|b, _| actions::select_index(b, 1))));
    let wide = Arc::new(Mutex::new(0.0f64));
    for i in 0..2 {
        let w = wide.clone();
        all.push((0.5, Box::new(move |b, _| {
            let rows = tabs_in_window(b);
            if i == 0 {
                *w.lock().unwrap() = rows[1].1.size.width;
            }
            let r = rows[1].1;
            hand(on_screen(b, r.origin.x + r.size.width - 16.0, 27.0), Hand::Over);
        })));
        all.push((0.35, Box::new(move |b, t| {
            let r = tabs_in_window(b)[1];
            t.check("there's a button to close it, under the pointer", r.3);
            let at = on_screen(b, r.1.origin.x + r.1.size.width - 16.0, 27.0);
            hand(at, Hand::Down);
            hand(at, Hand::Up);
        })));
        all.push((0.1, Box::new(|b, t| {
            let (last, s) = (b.ui.rows.last().map(|r| anim::seen(&r.hit, &b.ui.root)), b.ui.scroll.frame());
            let (end, room) = (last.map_or(0.0, |r| r.origin.x + r.size.width), s.origin.x + s.size.width);
            t.check(&format!("the last one isn't cut off as it moves up ({end:.0} of {room:.0})"), end <= room + 0.5);
        })));
        let w = wide.clone();
        all.push((0.25, Box::new(move |b, t| {
            let (rows, w) = (tabs_in_window(b), *w.lock().unwrap());
            t.check(&format!("closed: {} left, as wide as they were ({:.0})", rows.len(), rows[1].1.size.width), near(rows[1].1.size.width, w) && rows.len() == 7 - i);
        })));
    }
    all.push((0.3, Box::new(|b, _| hand(on_screen(b, 700.0, 500.0), Hand::Over))));
    let w = wide.clone();
    all.push((1.0, Box::new(move |b, t| {
        let (rows, w) = (tabs_in_window(b), *w.lock().unwrap());
        t.check(&format!("and once the pointer's away they have the room ({w:.0}, now {:.0})", rows[1].1.size.width), rows[1].1.size.width > w + 4.0 || rows[1].1.size.width >= strip::WIDEST);
    })));
    all.push(right(0.1, "all in place", "85-closed"));

    // ---- many of them, and pinned ones
    all.push((0.3, Box::new(|b, _| {
        let ids: Vec<_> = b.tabs.here().map(|t| t.id).collect();
        actions::toggle_pin(b, ids[0]);
        actions::toggle_pin(b, ids[2]);
        for _ in 0..16 {
            actions::open_tab(b, "volant://history", false);
        }
    })));
    all.push(right(0.8, "with two pinned and a good many more", "86-many"));
    all.push((0.2, Box::new(|b, _| {
        actions::select_index(b, 8);
    })));
    let from = Arc::new(Mutex::new(0.0f64));
    let f = from.clone();
    all.push((0.8, Box::new(move |b, t| {
        let (rows, s) = (tabs_in_window(b), b.ui.scroll.frame());
        let r = rows[rows.len() - 1].1;
        t.check(&format!("the last one is scrolled to ({:.0} to {:.0}, in {:.0} to {:.0})", r.origin.x, r.origin.x + r.size.width, s.origin.x, s.origin.x + s.size.width), r.origin.x >= s.origin.x - 0.5 && r.origin.x + r.size.width <= s.origin.x + s.size.width + 0.5);
        t.check("the tabs are cut off at the edge", b.ui.list.frame().size.width > s.size.width);
        (t.shot)("87-last");
        *f.lock().unwrap() = b.ui.scroll.contentView().bounds().origin.x;
        switcher::try_swipe(b, 0, 400);
    })));
    all.push((0.6, Box::new(move |b, t| {
        let (was, now) = (*from.lock().unwrap(), b.ui.scroll.contentView().bounds().origin.x);
        t.check(&format!("two fingers scroll them ({was:.0} to {now:.0})"), near(was - now, 400.0));
    })));
    all.extend(flight(false, "a good many, to the side"));
    all.push(right(0.2, "a good many at the side", "88-many-side"));
    all.extend(flight(true, "a good many, to the top"));
    all.push(right(0.2, "a good many along the top", ""));
    all.push((0.2, Box::new(|b, _| {
        let ids: Vec<_> = b.tabs.here().skip(6).map(|t| t.id).collect();
        for id in ids {
            actions::close_tab(b, id);
        }
    })));

    // ---- hidden, and shown
    all.push((0.6, Box::new(|b, _| actions::toggle_sidebar(b))));
    all.push((1.2, Box::new(|b, t| {
        let c = b.ui.content.frame();
        t.check(&format!("hidden, the page is at {:.0}, {:.0}", c.origin.x, c.origin.y), b.ui.sidebar.isHidden() && near(c.origin.x, 8.0) && near(c.origin.y, 50.0) && !b.ui.show_sidebar.hit.isHidden());
        (t.shot)("89-hidden");
    })));
    all.push((0.2, Box::new(|b, _| actions::toggle_sidebar(b))));
    all.push(right(1.2, "and shown", ""));
    for (p, n) in [(0.7, "90-panel-a"), (0.35, "90-panel-b")] {
        all.push((0.2, Box::new(move |b, _| ui::hold_sidebar(b, Some(p)))));
        all.push(shot_of(n));
    }
    all.push((0.2, Box::new(|b, _| ui::hold_sidebar(b, None))));

    // ---- something being said, private tabs, a space's name, and little room
    all.push((0.4, Box::new(|b, _| {
        b.update.installing = true;
        ui::update_downloads(b);
    })));
    all.push(right(0.7, "a line in the second row, and the address beside it", "91-line"));
    all.push((0.1, Box::new(|b, _| {
        b.update.installing = false;
        ui::update_downloads(b);
        crate::shared::spaces::private(b);
    })));
    all.push(right(1.2, "private tabs", "92-private"));
    // From one place to the other with the real pointer: the light under it stays just as big as what it's on.
    for side in [false, true] {
        all.push((0.1, Box::new(move |b, _| if side { ui::turn(b, false) })));
        for (n, i) in [(0, 0), (1, 1), (2, 0)] {
            all.push((if n == 0 && side { 1.2 } else { 0.3 }, Box::new(move |b, _| if let Some((x, y)) = switcher::spot(b, i) { hand(on_screen(b, x, y), Hand::Over) })));
            all.push((0.3, Box::new(move |b, _| if let Some((x, y)) = switcher::spot(b, i) { hand(on_screen(b, x, y), Hand::Down) })));
            all.push((0.1, Box::new(move |b, _| if let Some((x, y)) = switcher::spot(b, i) { hand(on_screen(b, x, y), Hand::Up) })));
            all.push((0.7, Box::new(move |b, t| {
                let here = b.tabs.is_private() == (i == 1);
                t.check(&format!("{}: {} was pressed, and the light is as big as it ({})", if side { "at the side" } else { "along the top" }, if i == 1 { "Private" } else { "Personal" }, here), here && switcher::is_lit_right(b, i));
                if side && n > 0 {
                    (t.shot)(if i == 1 { "92-lit-private" } else { "92-lit-personal" });
                }
            })));
        }
    }
    all.push((0.2, Box::new(|b, _| {
        hand(on_screen(b, 700.0, 500.0), Hand::Over);
        ui::turn(b, true);
    })));
    all.push((1.2, Box::new(|b, _| crate::shared::spaces::close_private(b))));
    all.push((0.6, Box::new(|b, _| switcher::name(b, None))));
    all.push((0.7, Box::new(|b, t| {
        t.check("the tabs make room for a name", b.ui.scroll.frame().origin.x > switcher::end(b) && switcher::is_naming(b));
        (t.shot)("93-name");
        switcher::named(b);
    })));
    all.push(right(0.7, "and come back", ""));
    all.push((0.1, Box::new(|b, _| {
        let mut f = b.window.frame();
        (f.size.width, f.size.height) = (720.0, 520.0);
        b.window.setFrame_display(f, true);
    })));
    all.push(right(0.7, "in the smallest window", "94-narrow"));
    all.push((0.1, Box::new(|b, _| {
        let mut f = b.window.frame();
        (f.size.width, f.size.height) = (1240.0, 780.0);
        b.window.setFrame_display(f, true);
        theme::apply_appearance(volant_core::store::Appearance::Dark, b.mtm);
        theme::refresh(b);
        handle(b, None, "set", "tabs=side");
    })));
    all.push(right(1.4, "in dark, at the side by its setting", "95-dark-side"));
    all.push((0.1, Box::new(|b, _| handle(b, None, "set", "tabs=top"))));
    all.push(right(1.4, "and along the top", "96-dark-top"));
    // With things kept still, it's just so.
    all.push((0.1, Box::new(|b, t| {
        b.settings.motion = false;
        anim::refresh(b);
        ui::turn(b, false);
        let all = wrong(b);
        t.check(&format!("with things kept still it's there at once {}", all.join("; ")), all.is_empty());
        ui::turn(b, true);
        let all = wrong(b);
        t.check(&format!("and back {}", all.join("; ")), all.is_empty());
        b.settings.motion = true;
        anim::refresh(b);
        slowly(b, 1.0);
    })));
    // The window's own buttons stay put as the title changes, which macOS lays its title bar out for:
    // looked at right then, before anything's drawn, and filmed.
    all.push(film("99-buttons", 10));
    all.push((1.2, Box::new(|_, _| {})));
    let off = Arc::new(Mutex::new(Vec::new()));
    for i in 0..60 {
        let off = off.clone();
        all.push((0.1, Box::new(move |b, _| {
            actions::select_index(b, i % 3);
            let at = lights::middles(&b.window);
            if at.len() != 3 || at.iter().any(|m| !near(m.1, lights::CENTER_Y)) {
                off.lock().unwrap().push(format!("{at:.0?}"));
            }
        })));
    }
    all.push((0.3, Box::new(move |_, t| {
        let off = off.lock().unwrap();
        t.check(&format!("the window's buttons stay put through 60 changes of tab (out of place after {} of them {})", off.len(), off.first().cloned().unwrap_or_default()), off.is_empty());
    })));
    all.push((3.0, Box::new(|_, _| {})));
    all.push((0.3, Box::new(|b, _| b.window.toggleFullScreen(None))));
    all.push(right(3.0, "in full screen", "97-full"));
    all.push((0.1, Box::new(|b, _| b.window.toggleFullScreen(None))));
    all.push(right(3.0, "and in a window again", "98-again"));
    all.push((0.1, Box::new(|b, _| {
        b.settings.top = false;
        b.settings.save(&b.paths.settings);
    })));
    all
}

fn shot_of(name: &'static str) -> Step {
    (0.05, Box::new(move |_, t| (t.shot)(name)))
}
