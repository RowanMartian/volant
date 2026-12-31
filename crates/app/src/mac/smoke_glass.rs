//! The part of `--smoke-test` about the Mac's own look: nothing is elsewhere or
//! another size in it, it comes and goes with everything where it is, and what
//! it looks like and costs.

use super::smoke::Step;
use super::{actions, anim, find, glass, lights, sheet, theme, ui, Browser};
use crate::shared::pages::handle;
use objc2_app_kit::NSView;
use std::sync::{Arc, Mutex};
use volant_core::store::Appearance;

/// Where everything that's seen in the window is, to a tenth, and what it is.
fn places(b: &Browser) -> Vec<(String, [i64; 4])> {
    fn go(v: &NSView, root: &NSView, all: &mut Vec<(String, [i64; 4])>) {
        if v.isHidden() || v.alphaValue() < 0.01 {
            return;
        }
        let r = v.convertRect_toView(v.bounds(), Some(root));
        // (While something of macOS's own follows a view, it goes by another name.)
        all.push((v.class().to_string().replace("NSKVONotifying_", ""), [r.origin.x, r.origin.y, r.size.width, r.size.height].map(|n| (n * 10.0).round() as i64)));
        v.subviews().iter().for_each(|v| go(&v, root, all));
    }
    let mut all = Vec::new();
    go(&b.ui.root, &b.ui.root, &mut all);
    all.extend(lights::middles(&b.window).iter().map(|m| ("light".into(), [(m.0 * 10.0).round() as i64, (m.1 * 10.0).round() as i64, 0, 0])));
    all
}

type Places = Arc<Mutex<Vec<(String, [i64; 4])>>>;

fn turn(b: &mut Browser, on: bool) {
    handle(b, None, "set", if on { "glass=1" } else { "glass=0" });
}

/// The same places with it and without it: once with `open` done, which is gone again as it's turned.
fn same(secs: f64, when: &'static str, name: &'static str, open: fn(&mut Browser)) -> Vec<Step> {
    let was: Places = Arc::default();
    let (a, c) = (was.clone(), was);
    vec![
        (secs, Box::new(move |b, _| open(b))),
        (1.0, Box::new(move |b, t| {
            *a.lock().unwrap() = places(b);
            t.check(&format!("{when}: there's no glass before it's asked for {:?}", glass::count(b)), glass::count(b) == (0, 0));
            (t.shot)(&format!("{name}-0"));
            t.say(&format!("{when}: Volant's footprint is {} without it", super::delegate::footprint()));
            turn(b, true);
        })),
        (0.3, Box::new(move |b, t| {
            open(b);
            if b.find.open {
                t.say(&format!("{when}: the keys go to the find bar as it's asked for: {}", b.find.field.currentEditor().is_some()));
            }
        })),
        (1.0, Box::new(move |b, t| {
            // (There's more with it, for the glass: but each that was there is still.)
            let (was, mut now, n) = (c.lock().unwrap(), places(b), glass::count(b));
            let off: Vec<_> = was.iter().filter(|p| now.iter().position(|q| q == *p).map(|i| now.swap_remove(i)).is_none()).collect();
            t.check(&format!("{when}: all {} parts are where they were, and as large ({} aren't {:?})", was.len(), off.len(), off.iter().take(6).collect::<Vec<_>>()), off.is_empty() && was.len() > 60);
            if !off.is_empty() {
                let all = places(b);
                let times: Vec<_> = off.iter().take(6).map(|o| (was.iter().filter(|p| p == o).count(), all.iter().filter(|p| p == o).count())).collect();
                t.say(&format!("{when}: how often each was there, and is now: {times:?}; the bar's field: hidden {}, alpha {}, {:?}", b.command.field.isHidden(), b.command.field.alphaValue(), b.command.field.frame()));
                let like: Vec<_> = now.iter().filter(|p| off.iter().any(|o| o.0 == p.0 || o.1 == p.1)).take(6).collect();
                t.say(&format!("{when}: there are {like:?} instead; the keys go to the find bar: {}", b.find.field.currentEditor().is_some()));
            }
            if when == "the command bar" {
                t.say(&format!("{when}: its field is of {}", b.command.field.class()));
            }
            t.check(&format!("{when}: it's of glass {n:?}"), n.1 > 0 && (n.0 > 4 || !glass::is_liquid()));
            (t.shot)(name);
            t.say(&format!("{when}: and {} with it", super::delegate::footprint()));
        })),
    ]
}

/// And without it again, as it was.
fn off(name: &'static str) -> [Step; 2] {
    [
        (0.1, Box::new(|b, _| {
            sheet::close();
            super::find::close(b);
            super::command::close(b);
            turn(b, false);
        })),
        (0.6, Box::new(move |_, t| (t.shot)(name))),
    ]
}

fn menu(b: &mut Browser) {
    let at = b.ui.address.clone();
    actions::asked(super::views::Kind::Address, 0, &at);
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

/// Moves the slider from outside, as System Settings does. (Not on a Mac that's somebody's.)
fn slide(to: &'static str) {
    run("/usr/bin/defaults", vec!["write", "-g", glass::SLIDER, "-float", to]);
}

fn run(what: &'static str, with: Vec<&'static str>) {
    if can_slide() {
        std::thread::spawn(move || std::process::Command::new(what).args(with).status());
    }
}

fn screen(secs: f64, name: &'static str) -> Step {
    (secs, Box::new(move |_, _| {
        if let (true, Ok(dir)) = (can_slide(), std::env::var("VOLANT_SMOKE_DIR")) {
            std::thread::spawn(move || std::process::Command::new("/usr/sbin/screencapture").args(["-x", &format!("{dir}/{name}.png")]).status());
        }
    }))
}

/// Something with colours in it behind the window.
fn wallpaper(b: &Browser) {
    let all = std::fs::read_dir("/System/Library/Desktop Pictures").into_iter().flatten().flatten().map(|f| f.path());
    let mut all: Vec<_> = all.filter(|p| p.extension().is_some_and(|e| e == "heic" || e == "madesktop" || e == "jpg")).collect();
    all.sort();
    all.retain(|p| p.extension().is_some_and(|e| e != "madesktop"));
    eprintln!("wallpapers: {all:?}");
    // (The largest file is of the most colours.)
    let some = all.iter().max_by_key(|p| p.metadata().map_or(0, |m| m.len()));
    if let (Some(p), Some(screen)) = (some, objc2_app_kit::NSScreen::mainScreen(b.mtm)) {
        let url = objc2_foundation::NSURL::fileURLWithPath(&super::ns(&p.to_string_lossy()));
        let done = unsafe { objc2_app_kit::NSWorkspace::sharedWorkspace().setDesktopImageURL_forScreen_options_error(&url, &screen, &objc2_foundation::NSDictionary::new()) };
        eprintln!("wallpaper {p:?}: {done:?}");
    }
}

fn can_slide() -> bool {
    std::env::var_os("CI").is_some()
}

/// A new tab page with everything on it, and what it's made of.
const HOME: &str = r#"Object.assign(W, {on: true, place: 'Toronto, Ontario'});
volantFavorites([['https://github.com/','GitHub'],['https://news.ycombinator.com/','Hacker News'],['https://en.wikipedia.org/','Wikipedia'],['https://www.youtube.com/','YouTube'],['https://www.apple.com/','Apple']]);
renderWeather(JSON.stringify({current:{temperature_2m:7.4,weather_code:2,is_day:1},daily:{temperature_2m_max:[9.1],temperature_2m_min:[2.3]}}));
document.title = `glass: ${CSS.supports('-apple-visual-effect', '-apple-system-glass-material')}, blur: ${CSS.supports('-apple-visual-effect', '-apple-system-blur-material')}, search: ${getComputedStyle($('#search')).getPropertyValue('-apple-visual-effect')}`;"#;
const SITE: &str = "document.title = String(CSS.supports('-apple-visual-effect', '-apple-system-blur-material'));";

pub fn steps() -> Vec<Step> {
    let mut all: Vec<Step> = vec![
        (0.3, Box::new(|b, t| {
            t.check("it's off by itself", !b.settings.glass && !glass::on());
            t.say(&format!("this Mac has Liquid Glass: {}", glass::is_liquid()));
            theme::apply_appearance(Appearance::Light, b.mtm);
            theme::refresh(b);
            b.settings.onboarded = true;
            // (Nothing's said of a new Volant halfway through, which would take a row of the tabs'.)
            b.update.checking = true;
            for u in ["https://example.com/", "volant://history", "volant://bookmarks", "https://www.iana.org/help/example-domains"] {
                actions::open_tab(b, u, false);
            }
            actions::open_or_switch(b, "https://example.com/");
        })),
    ];
    all.extend(same(3.0, "at the side", "g01-side", |_| {}));
    all.extend(off("g01-side-2"));
    all.extend(same(0.1, "a menu", "g18-menu", menu));
    all.extend(off("g18-menu-2"));
    all.extend(same(0.1, "the command bar", "g19-command", |b| super::command::open(b, super::command::Mode::NewTab, "exa")));
    all.extend(off("g19-command-2"));
    all.extend(same(0.1, "the find bar", "g20-find", find::open));
    // Asked for again while it's there, it's still where the keys go.
    all.push((0.1, Box::new(|b, _| find::open(b))));
    all.push((0.6, Box::new(|b, t| {
        t.check("the find bar has the keys", b.find.field.currentEditor().is_some());
        find::close(b);
        super::command::open(b, super::command::Mode::Current, "");
    })));
    all.push((0.6, Box::new(|b, _| super::command::open(b, super::command::Mode::NewTab, "a"))));
    all.push((0.6, Box::new(|b, t| {
        t.check("the command bar has the keys", b.command.field.currentEditor().is_some());
        super::command::close(b);
    })));
    all.push((0.1, Box::new(|b, _| super::smoke_tabs::rest_on(b, 1))));
    all.push(shot(0.6, "g02-side-over"));
    all.push((0.1, Box::new(|b, _| {
        menu(b);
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
    all.push((0.8, Box::new(|b, _| super::smoke::js(b, HOME))));
    all.push(shot(1.4, "g09-newtab"));
    all.push((0.1, Box::new(|b, t| {
        let says = b.tabs.active_tab().map(|t| t.title.clone()).unwrap_or_default();
        t.say(&format!("the new tab page: {says}"));
        t.check("its panes are of the system's glass where there is any", says.contains("glass: true") == glass::is_liquid());
        super::smoke::js(b, "openPop(true)");
    })));
    all.push(shot(0.15, "g21-newtab-edit-early"));
    all.push(shot(0.8, "g22-newtab-edit"));
    all.push((0.1, Box::new(|b, _| super::smoke::js(b, "openPop(false)"))));
    all.push(shade(0.1, Appearance::Dark));
    all.push(shot(1.0, "g23-newtab-dark"));
    all.push(shade(0.1, Appearance::Light));
    // Turned on while it's there, it's of the same; and a site has never heard of it.
    all.push((0.3, Box::new(|b, _| turn(b, false))));
    all.push(shot(0.8, "g24-newtab-off"));
    all.push((0.1, Box::new(|b, _| turn(b, true))));
    all.push(shot(1.2, "g25-newtab-on"));
    // The slider is moved while System Settings is in front of Volant, and Volant's in front again.
    all.push((0.1, Box::new(|_, _| run("/usr/bin/open", vec!["-b", "com.apple.systempreferences"]))));
    all.push((4.0, Box::new(|b, _| if can_slide() { wallpaper(b) })));
    for (to, name) in [("0", "g26-slider-clear"), ("1", "g27-slider-tinted"), ("0.5", "g28-slider-middle")] {
        all.push((0.1, Box::new(move |_, _| slide(to))));
        all.push((1.4, Box::new(move |_, t| {
            if can_slide() {
                t.check(&format!("it goes by the slider at {to} ({}, and it's at {})", glass::slider(), glass::amount()), glass::slider() == to.parse::<f64>().unwrap());
                (t.shot)(name);
            }
        })));
        // At its clearest the page is still told from the window around it.
        if to == "0" {
            all.push(shade(0.1, Appearance::Dark));
            all.push(shot(0.8, "g29-slider-clear-dark"));
            all.push((0.1, Box::new(|b, _| handle(b, None, "set", "tabs=top"))));
            all.push(shot(1.2, "g30-slider-clear-top-dark"));
            all.push(shade(0.1, Appearance::Light));
            all.push(shot(0.8, "g31-slider-clear-top"));
            all.push((0.1, Box::new(|b, _| handle(b, None, "set", "tabs=side"))));
            all.push((1.0, Box::new(|_, _| {})));
        }
    }
    all.push((0.1, Box::new(|_, _| slide("0"))));
    all.push((1.0, Box::new(|b, _| {
        run("/usr/bin/killall", vec!["System Settings"]);
        if can_slide() {
            #[allow(deprecated)]
            objc2_app_kit::NSApplication::sharedApplication(b.mtm).activateIgnoringOtherApps(true);
            b.window.makeKeyAndOrderFront(None);
        }
    })));
    // In front, what's behind the window is seen in it: so that's of the whole screen.
    all.push(screen(2.0, "g32-screen-clear"));
    all.push(shade(0.1, Appearance::Dark));
    all.push(screen(1.5, "g33-screen-clear-dark"));
    all.push((1.0, Box::new(|_, _| slide("0.5"))));
    all.push((1.0, Box::new(|b, _| glass::follow(b))));
    all.push(screen(1.0, "g34-screen-middle-dark"));
    all.push(shade(1.0, Appearance::Light));
    all.push(screen(1.5, "g35-screen-middle"));
    all.push((0.1, Box::new(|b, _| actions::open_or_switch(b, "https://example.com/"))));
    all.push((1.0, Box::new(|b, _| super::smoke::js(b, SITE))));
    all.push((0.4, Box::new(|b, t| {
        let says = b.tabs.active_tab().map(|t| t.title.clone()).unwrap_or_default();
        t.check(&format!("a site isn't given it ({says})"), says == "false");
    })));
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
    all.extend(same(1.6, "along the top, in dark", "g13-top-dark", |_| {}));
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
        menu(b);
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
