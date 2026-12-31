//! The application delegate: launch, quit, links from other apps, window
//! events, text fields, menus and the housekeeping timer.

use super::{actions, command, find, jet, lights, menu, sheet, switcher, ui, with, Browser};
use crate::shared::{flights, spaces};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, Sel};
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationDelegate, NSApplicationTerminateReply, NSControl, NSControlTextEditingDelegate, NSMenuItem, NSTextFieldDelegate,
    NSTextView, NSWindowDelegate,
};
use objc2_foundation::{NSArray, NSNotification, NSTimer, NSURL};

define_class!(
    // SAFETY: NSObject has no subclassing requirements; Delegate does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    pub struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _n: &NSNotification) {
            let me: Retained<Delegate> = unsafe { Retained::retain(self as *const Self as *mut Self) }.expect("delegate");
            super::start(me, self.mtm());
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _app: &NSApplication) -> NSApplicationTerminateReply {
            super::try_with(|b| {
                b.session_dirty = true;
                actions::save_session(b);
                crate::shared::locker::quitting(b);
            });
            NSApplicationTerminateReply::TerminateNow
        }

        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _app: &NSApplication, urls: &NSArray<NSURL>) {
            for u in urls.iter() {
                if let Some(s) = u.absoluteString() {
                    super::queue_url(s.to_string());
                }
            }
        }

        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, _app: &NSApplication, visible: bool) -> bool {
            if !visible {
                with(|b| b.window.makeKeyAndOrderFront(None));
            }
            true
        }
    }

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _sender: &objc2_app_kit::NSWindow) -> bool {
            // The red button hides the window; tabs stay as they are. Click the Dock icon to come back.
            with(|b| {
                command::close(b);
                b.window.orderOut(None);
            });
            false
        }

        #[unsafe(method(windowDidResize:))]
        fn did_resize(&self, _n: &NSNotification) {
            sheet::close();
            with(ui::layout);
        }

        #[unsafe(method(windowDidEnterFullScreen:))]
        fn did_enter_full_screen(&self, _n: &NSNotification) {
            with(ui::layout);
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn did_exit_full_screen(&self, _n: &NSNotification) {
            with(ui::layout);
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn did_become_key(&self, _n: &NSNotification) {
            lights::moved();
            with(|b| {
                super::anim::refresh(b);
                super::glass::follow(b);
                flights::look(b);
            });
        }

        #[unsafe(method(windowDidBecomeMain:))]
        fn did_become_main(&self, _n: &NSNotification) {
            with(|b| super::glass::front(b));
        }

        #[unsafe(method(windowDidResignMain:))]
        fn did_resign_main(&self, _n: &NSNotification) {
            with(|b| super::glass::front(b));
        }

        #[unsafe(method(otherAppInFront:))]
        fn other_app_in_front(&self, _n: &NSNotification) {
            super::glass::watch();
        }

        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn did_change_occlusion(&self, _n: &NSNotification) {
            with(flights::look);
        }

        #[unsafe(method(windowDidResignKey:))]
        fn did_resign_key(&self, _n: &NSNotification) {
            lights::moved();
            sheet::close();
            with(flights::look);
        }
    }

    unsafe impl NSControlTextEditingDelegate for Delegate {
        #[unsafe(method(controlTextDidChange:))]
        fn text_did_change(&self, n: &NSNotification) {
            let ptr = n.object().map(|o| Retained::as_ptr(&o) as *const u8 as usize).unwrap_or(0);
            with(move |b| {
                if command::is_field(b, ptr) {
                    command::changed(b);
                } else if find::is_field(b, ptr) {
                    find::changed(b);
                }
            });
        }

        #[unsafe(method(controlTextDidEndEditing:))]
        fn text_did_end(&self, n: &NSNotification) {
            let ptr = n.object().map(|o| Retained::as_ptr(&o) as *const u8 as usize).unwrap_or(0);
            with(move |b| {
                if switcher::is_field(b, ptr) {
                    switcher::named(b);
                }
            });
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn do_command(&self, control: &NSControl, _tv: &NSTextView, selector: Sel) -> bool {
            let ptr = control as *const NSControl as usize;
            let name = selector.name().to_string_lossy().into_owned();
            super::try_with(|b| {
                if command::is_field(b, ptr) {
                    command::key(b, &name)
                } else if find::is_field(b, ptr) {
                    find::key(b, &name)
                } else if switcher::is_field(b, ptr) {
                    switcher::key(b, &name)
                } else {
                    false
                }
            })
            .unwrap_or(false)
        }
    }

    unsafe impl NSTextFieldDelegate for Delegate {}

    impl Delegate {
        #[unsafe(method(menu:))]
        fn menu_action(&self, sender: &NSMenuItem) {
            let tag = sender.tag();
            with(move |b| menu::run(b, tag));
        }

        /// macOS moved one of the window's buttons, or what they're in.
        #[unsafe(method(lightsMoved:))]
        fn lights_moved(&self, _n: &NSNotification) {
            lights::moved();
        }

        /// The next frame of the jet.
        #[unsafe(method(jetTick:))]
        fn jet_tick(&self, _from: &NSObject) {
            super::try_with(jet::tick);
        }

        #[unsafe(method(tick:))]
        fn tick(&self, _t: &NSTimer) {
            with(housekeeping);
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, _item: &NSMenuItem) -> bool {
            true
        }
    }
);

impl Delegate {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

/// Everything else is event-driven; this is Volant's only regular wake-up.
const TICK_SECS: f64 = 60.0;

pub fn start_timers(b: &Browser) {
    let timer = unsafe { NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(TICK_SECS, &b.delegate, sel!(tick:), None, true) };
    // Let macOS batch our wake-up with others to save power.
    timer.setTolerance(10.0);
}

fn housekeeping(b: &mut Browser) {
    actions::save_session(b);
    crate::shared::sleep::idle(b);
    if crate::shared::sleep::limit(b).is_some() {
        crate::shared::sleep::look(b);
    }
    super::blocking::ask(b, |sh, s| sh.tick(s));
    crate::shared::weather::tick(b);
    crate::shared::locker::tick(b);
    crate::shared::mail::tick(b);
    super::updater::tick(b);
}

/// The window's buttons must be level with Volant's own whenever anyone can
/// look (and stay clear of the corner). Says so in the report, once per `when`.
fn check_lights(b: &Browser, when: &str, report: &std::sync::Arc<std::sync::Mutex<String>>) {
    let all = lights::middles(&b.window);
    let own = b.ui.reload.hit.convertRect_toView(b.ui.reload.hit.bounds(), None);
    let level = b.window.frame().size.height - own.origin.y - own.size.height / 2.0;
    let level = if b.settings.sidebar && !b.settings.top { level } else { lights::CENTER_Y };
    let good = all.len() == 3 && all.iter().all(|(x, y)| (y - level).abs() <= 1.0 && *x > 20.0);
    let said: Vec<String> = all.iter().map(|(x, y)| format!("({x:.1}, {y:.1})")).collect();
    let line = format!("window buttons {when}: {} at {}, Volant's own at {level:.1}; macOS moved them {} times so far\n", if good { "level" } else { "NOT LEVEL" }, said.join(" "), lights::times_moved());
    eprint!("{line}");
    report.lock().unwrap().push_str(&line);
}

/// Memory footprint, the figure Activity Monitor shows (RSS overcounts shared system libraries).
pub fn footprint() -> String {
    let pid = std::process::id().to_string();
    let out = std::process::Command::new("/usr/bin/top").args(["-l", "1", "-pid", &pid, "-stats", "mem"]).output().ok();
    out.and_then(|o| String::from_utf8(o.stdout).ok()).and_then(|s| s.lines().last().map(|l| l.trim().to_string())).unwrap_or_default()
}

/// `--smoke-test`: drives the real app through its main screens, saves
/// screenshots and a short report to $VOLANT_SMOKE_DIR, then quits. CI runs this.
pub fn smoke_test(b: &Browser) {
    let dir = std::env::var("VOLANT_SMOKE_DIR").unwrap_or_else(|_| "/tmp/volant-smoke".into());
    let _ = std::fs::create_dir_all(&dir);
    let window_id = b.window.windowNumber();
    let report = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let plan = super::smoke::Plan::default();
    let step = |secs: f64, f: Box<dyn FnOnce(&mut Browser) + Send>| plan.at(secs, f);
    let shot = {
        let dir = dir.clone();
        move |name: &str| {
            let path = format!("{dir}/{name}.png");
            let _ = std::process::Command::new("/usr/sbin/screencapture").args(["-x", "-o", &format!("-l{window_id}"), &path]).status();
        }
    };
    let r = report.clone();
    let mem = move |label: &str| {
        let foot = footprint();
        let line = format!("{label}: Volant app process footprint {foot}\n");
        r.lock().unwrap().push_str(&line);
        eprint!("{line}");
    };
    let finish = {
        let (report, dir) = (report.clone(), dir.clone());
        move |_b: &mut Browser| {
            let mut all = report.lock().unwrap();
            let bad = ["NOT LEVEL", "WENT WRONG", "DIDN'T FLY", "DIDN'T GLIDE"].iter().any(|w| all.contains(w));
            all.push_str(if bad { "FAIL\n" } else { "PASS\n" });
            let _ = std::fs::write(format!("{dir}/report.txt"), all.as_str());
            drop(all);
            NSApplication::sharedApplication(MainThreadMarker::new().unwrap()).terminate(None);
        }
    };
    let tale = super::smoke::Tale { report: report.clone(), shot: std::sync::Arc::new(shot.clone()) };
    // Only Mail, Notes and the Vault, or only a mail server, when that's what is asked for.
    if std::env::var("VOLANT_SMOKE_PART").is_ok_and(|p| p == "private" || p == "mail") {
        let took = super::smoke::private(3.0, tale, &plan);
        step(took + 5.0, Box::new(finish));
        return plan.go(report);
    }
    // Or only the menus, or the tabs.
    if let Some(part) = std::env::var("VOLANT_SMOKE_PART").ok().filter(|p| p == "fluid" || p == "tabs" || p == "glass") {
        step(0.5, Box::new(|b| super::anim::insist(b)));
        let run = match part.as_str() {
            "tabs" => super::smoke::tabs,
            "glass" => super::smoke::glass,
            _ => super::smoke::menus,
        };
        let took = run(3.0, tale, &plan);
        step(took + 5.0, Box::new(finish));
        return plan.go(report);
    }
    let since_exec = super::SHOWN.with(|t| t.get()).unwrap_or_default();
    report.lock().unwrap().push_str(&format!("window shown {:.0} ms after the process started\n", since_exec.as_secs_f64() * 1000.0));
    let (s1, s2, s3, s4, s5, s6, s7, s8) = (shot.clone(), shot.clone(), shot.clone(), shot.clone(), shot.clone(), shot.clone(), shot.clone(), shot.clone());
    let (s9, s10) = (shot.clone(), shot.clone());
    let (j0, j1, j2, j3, k0, k1) = (shot.clone(), shot.clone(), shot.clone(), shot.clone(), shot.clone(), shot);
    let look = |when: &'static str| {
        let r = report.clone();
        move |b: &mut Browser| check_lights(b, when, &r)
    };
    step(0.5, Box::new(|b| {
        eprintln!("this Mac asks for less motion: {}", super::anim::calm());
        super::anim::insist(b);
    }));
    // What used to leave them in the corner: the title changing, on every page.
    step(4.0, Box::new(look("at the start")));
    let r = report.clone();
    step(4.2, Box::new(move |b| {
        let before = lights::times_moved();
        for i in 0..20 {
            b.window.setTitle(&super::ns(&format!("Another title {i}")));
        }
        r.lock().unwrap().push_str(&format!("20 titles set: macOS moved the buttons {} times\n", lights::times_moved() - before));
    }));
    step(4.6, Box::new(look("after 20 titles")));
    step(13.8, Box::new(look("on a page")));
    step(24.8, Box::new(look("in dark")));
    step(38.8, Box::new(look("without the sidebar")));
    step(41.0, Box::new(|b| {
        let mut f = b.window.frame();
        f.size.width -= 120.0;
        f.size.height -= 60.0;
        b.window.setFrame_display(f, true);
    }));
    step(41.5, Box::new(look("after the window was resized")));
    let (m1, m2) = (mem.clone(), mem);
    step(5.0, Box::new(move |_b| {
        m1("idle, welcome page");
        s1("1-welcome");
    }));
    step(6.0, Box::new(|b| {
        b.settings.onboarded = true;
        for u in ["https://example.com/", "https://en.wikipedia.org/wiki/Jet_aircraft", "volant://settings", "volant://history"] {
            actions::open_tab(b, u, false);
        }
        actions::navigate(b, "https://en.wikipedia.org/wiki/Jet_aircraft");
    }));
    step(14.0, Box::new(move |_b| s2("2-browsing")));
    step(15.0, Box::new(|b| command::open(b, command::Mode::Current, "")));
    step(15.5, Box::new(|b| {
        b.command.field.setStringValue(&super::ns("wiki"));
        command::changed(b);
    }));
    step(17.0, Box::new(move |_b| s3("3-command-bar")));
    step(18.0, Box::new(|b| {
        command::close(b);
        actions::open_or_switch(b, "volant://settings");
    }));
    step(21.0, Box::new(move |_b| s4("4-settings")));
    step(22.0, Box::new(|b| {
        super::theme::apply_appearance(volant_core::store::Appearance::Dark, b.mtm);
        super::theme::refresh(b);
        actions::select_index(b, 0);
    }));
    step(25.0, Box::new(move |_b| {
        m2("5 tabs open, 2 loaded");
        s5("5-dark");
    }));
    step(26.0, Box::new(actions::toggle_reader));
    step(29.0, Box::new(move |_b| s6("6-reader")));
    // The home page: favourites, live weather, the edit panel, then the sidebar hidden.
    step(30.0, Box::new(|b| {
        super::theme::apply_appearance(volant_core::store::Appearance::Light, b.mtm);
        super::theme::refresh(b);
        for (u, t) in [("github.com", "GitHub"), ("en.wikipedia.org", "Wikipedia"), ("news.ycombinator.com", "Hacker News"), ("apple.com", "Apple"), ("rust-lang.org", "Rust")] {
            b.favorites.add(u, t);
        }
        b.settings.weather = true;
        b.settings.weather_place = "Toronto, Ontario".into();
        b.settings.weather_at = Some((43.70643, -79.39864));
        actions::open_tab(b, actions::NEWTAB, true);
    }));
    step(35.0, Box::new(move |_b| s7("7-home")));
    step(35.5, Box::new(|b| {
        if let Some(w) = b.tabs.active.and_then(|id| b.webs.get(&id)) {
            unsafe { w.web.evaluateJavaScript_completionHandler(&super::ns("document.getElementById('edit').click()"), None) };
        }
    }));
    step(37.0, Box::new(move |_b| s8("8-home-edit")));
    step(37.5, Box::new(actions::toggle_sidebar));
    // The page goes over to the left with the sidebar, and is seen on its way there.
    let page = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    for i in 1..=8 {
        let p = page.clone();
        step(37.5 + i as f64 * 0.04, Box::new(move |b| p.lock().unwrap().push(super::anim::seen_from(&b.ui.content, &b.ui.root).0)));
    }
    let r = report.clone();
    step(38.6, Box::new(move |b| {
        let (all, end) = (page.lock().unwrap(), super::anim::seen_from(&b.ui.content, &b.ui.root));
        let between = all.iter().filter(|x| **x > 9.0 && **x < 251.0).count();
        let good = between > 0 && all.windows(2).all(|w| w[1] <= w[0] + 0.5) && (end.0 - 8.0).abs() < 0.5 && b.ui.sidebar.isHidden();
        r.lock().unwrap().push_str(&format!("the sidebar went, and the page went along: {all:.0?}, then {:.0}{}\n", end.0, if good { "" } else { ": it DIDN'T GLIDE" }));
    }));
    step(39.0, Box::new(move |_b| s9("9-no-sidebar")));
    // The blocker's own page, in dark (for the website).
    step(39.5, Box::new(|b| {
        actions::toggle_sidebar(b);
        super::theme::apply_appearance(volant_core::store::Appearance::Dark, b.mtm);
        super::theme::refresh(b);
        actions::open_or_switch(b, "volant://blocker");
    }));
    step(42.5, Box::new(move |_b| s10("10-blocker")));
    // A tab above is closed: the last one moves up into place, and passes what's between on the way.
    let went = std::sync::Arc::new(std::sync::Mutex::new([0.0; 2]));
    let last = |b: &Browser| b.ui.rows.last().map_or(-1.0, |r| super::anim::seen_at(&r.hit, &b.ui.root));
    let w = went.clone();
    step(42.6, Box::new(move |b| {
        let id = b.tabs.here().nth(1).map(|t| t.id);
        w.lock().unwrap()[0] = last(b);
        if let Some(id) = id {
            actions::close_tab(b, id);
        }
    }));
    // (Looked at a few times, since a busy Mac starts late.)
    for i in 1..=8 {
        let w = went.clone();
        step(42.6 + i as f64 * 0.04, Box::new(move |b| {
            let mut w = w.lock().unwrap();
            if w[1] == 0.0 || w[1] == w[0] {
                w[1] = last(b);
            }
        }));
    }
    let (w, r) = (went, report.clone());
    step(43.3, Box::new(move |b| {
        let [from, on_the_way] = *w.lock().unwrap();
        let to = last(b);
        // (It goes a little too far before it's there. One that jumped would be right there.)
        let good = from - to > 30.0 && on_the_way < from && on_the_way > to - 3.0 && (on_the_way - to).abs() > 0.05;
        r.lock().unwrap().push_str(&format!("a tab closed, and the last one moved up from {from:.0} by {on_the_way:.1} to {to:.0}{}\n", if good { "" } else { ": it DIDN'T GLIDE" }));
    }));
    // The jet: past a new tab, and in a flash over the page that's asked for.
    step(43.5, Box::new(|b| {
        super::theme::apply_appearance(volant_core::store::Appearance::Light, b.mtm);
        super::theme::refresh(b);
        b.settings.weather = false;
        actions::open_tab(b, actions::NEWTAB, true);
    }));
    let r = report.clone();
    step(45.5, Box::new(move |b| {
        r.lock().unwrap().push_str(&format!("this window is the one in use: {}; the next flight is on its way: {}\n", b.window.isKeyWindow(), flights::is_waiting(b)));
        jet::pass(b, &mut volant_core::jet::Dice::new(2));
    }));
    let flew = std::sync::Arc::new(std::sync::Mutex::new([false; 4]));
    let f = flew.clone();
    step(46.1, Box::new(move |b| {
        f.lock().unwrap()[0] = b.jet.is_flying();
        j0("11-jet-passes");
    }));
    let f = flew.clone();
    step(48.6, Box::new(move |b| {
        f.lock().unwrap()[1] = !b.jet.is_flying();
        crate::shared::pages::handle(b, None, "go", "example.com");
    }));
    let f = flew.clone();
    step(48.72, Box::new(move |b| {
        f.lock().unwrap()[2] = b.jet.flown.get() >= 2;
        j1("12-jet-dash");
    }));
    // (Looked for over a moment: each picture takes it on by a tenth of a second
    // at most, so on a Mac that's busy it takes longer.)
    for i in 0..10 {
        let f = flew.clone();
        step(49.4 + i as f64 * 0.2, Box::new(move |b| {
            f.lock().unwrap()[3] |= !b.jet.is_flying() && b.jet.flown.get() >= 2;
        }));
    }
    let r = report.clone();
    step(51.4, Box::new(move |_b| {
        let how = *flew.lock().unwrap();
        r.lock().unwrap().push_str(&format!("the jet {}\n", if how == [true; 4] { "flew past, and by when something was looked for".into() } else { format!("DIDN'T FLY as it should: {how:?}") }));
    }));
    // Spaces: a new one, its tabs, private ones, and back.
    let spaces_ok = std::sync::Arc::new(std::sync::Mutex::new(Vec::<&'static str>::new()));
    let check = move |ok: &std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>, what: &'static str, good: bool| {
        if !good {
            ok.lock().unwrap().push(what);
        }
    };
    let o = spaces_ok.clone();
    step(51.6, Box::new(move |b| {
        switcher::name(b, None);
        b.ui.switcher.field.setStringValue(&super::ns("Work"));
        check(&o, "naming", switcher::is_naming(b));
    }));
    step(52.0, Box::new(move |_b| j2("13-new-space")));
    step(52.4, Box::new(move |b| {
        switcher::key(b, "insertNewline:");
        actions::open_tab(b, "https://example.com/", false);
        actions::open_tab(b, "volant://history", false);
    }));
    let o = spaces_ok.clone();
    step(53.6, Box::new(move |b| {
        check(&o, "Work", spaces::places(b).len() == 3 && b.tabs.space() == b.spaces.list[1].id && b.ui.rows.len() == 3 && switcher::is_right(b));
        j3("14-space");
        spaces::step(b, 1);
    }));
    let o = spaces_ok.clone();
    step(55.6, Box::new(move |b| {
        check(&o, "private", b.tabs.is_private() && b.ui.rows.len() == 1 && switcher::is_right(b));
        k0("15-private");
    }));
    step(55.9, Box::new(look("in private")));
    let o = spaces_ok.clone();
    step(56.2, Box::new(move |b| {
        spaces::go(b, 0);
        check(&o, "back", b.tabs.space() == 0 && switcher::is_right(b));
    }));
    // Two fingers over the tabs: on to Work, back again, and up and down, which is for the list.
    step(56.5, Box::new(|b| switcher::try_swipe(b, -120, 8)));
    let o = spaces_ok.clone();
    step(56.7, Box::new(move |b| {
        check(&o, "a swipe on", b.tabs.space() == b.spaces.list[1].id);
        switcher::try_swipe(b, 120, 8);
    }));
    let o = spaces_ok.clone();
    step(56.9, Box::new(move |b| {
        check(&o, "a swipe back", b.tabs.space() == 0);
        switcher::try_swipe(b, -40, 200);
    }));
    let o = spaces_ok.clone();
    step(57.2, Box::new(move |b| {
        check(&o, "scrolling is no swipe", b.tabs.space() == 0);
        check(&o, "private stays open", spaces::places(b).last().is_some_and(|p| p.open));
        k1("16-private-open");
        spaces::close_private(b);
        let work = b.spaces.list[1].id;
        if let Some(id) = b.tabs.active {
            spaces::send(b, id, work);
            check(&o, "a tab moved", b.tabs.space() == work && b.ui.rows.len() == 4);
        }
        spaces::go(b, 0);
        spaces::remove(b, work);
        check(&o, "gone", spaces::places(b).len() == 2 && !spaces::places(b)[1].open && b.tabs.list.iter().all(|t| t.space == 0) && switcher::is_right(b));
    }));
    let r = report.clone();
    step(58.1, Box::new(move |_b| {
        let bad = spaces_ok.lock().unwrap().join(", ");
        r.lock().unwrap().push_str(&if bad.is_empty() { "spaces and private tabs came and went as they should\n".to_string() } else { format!("SPACES WENT WRONG: {bad}\n") });
    }));
    let took = super::smoke::private(58.6, tale, &plan);
    step(60.6 + took, Box::new(finish));
    plan.go(report);
}

