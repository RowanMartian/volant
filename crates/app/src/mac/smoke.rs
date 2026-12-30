//! The parts of `--smoke-test` that go through the menus, and through Mail, Notes and the Vault. With
//! $VOLANT_SMOKE_FILES, a folder of files to put in the vault; with
//! $VOLANT_SMOKE_IMAP ("host:port email password"), mail from a real server.

use super::{actions, ns, theme, web, with, Browser};
use crate::shared::{locker, mail, notes, stash};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{define_class, msg_send, AnyThread};
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeFileURL};
use objc2_quartz_core::CAMediaTiming;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use volant_core::imap::Role;
use volant_core::notes::{Stroke, Tool};

type Shot = Arc<dyn Fn(&str) + Send + Sync>;
/// How long after the last one, and what's done.
pub type Step = (f64, Box<dyn FnOnce(&mut Browser, &Tale) + Send>);

/// Where it's written down how it went.
#[derive(Clone)]
pub struct Tale {
    pub report: Arc<Mutex<String>>,
    pub shot: Shot,
}

impl Tale {
    pub fn say(&self, line: &str) {
        self.report.lock().unwrap().push_str(&format!("{line}\n"));
        eprintln!("{line}");
    }

    pub fn check(&self, what: &str, good: bool) {
        self.say(&format!("{what}: {}", if good { "yes" } else { "WENT WRONG" }));
    }

    /// Whether what a script in the page here gives is as it should be.
    fn page(&self, b: &Browser, what: &'static str, js: &str, good: impl Fn(&str) -> bool + 'static) {
        let me = self.clone();
        let Some(w) = b.tabs.active.and_then(|id| b.webs.get(&id)) else { return self.check(what, false) };
        web::ask(w, &format!("String((()=>{{{js}}})())"), move |got| {
            let got = got.unwrap_or_else(|| "no answer".into());
            me.check(&format!("{what} ({got})"), good(&got));
        });
    }
}

pub fn js(b: &Browser, code: &str) {
    if let Some(w) = b.tabs.active.and_then(|id| b.webs.get(&id)) {
        web::eval(w, code);
    }
}

fn go(name: &'static str) -> Step {
    (0.3, Box::new(move |b, _| actions::open_or_switch(b, &format!("volant://{name}"))))
}

fn shot(secs: f64, name: &'static str) -> Step {
    (secs, Box::new(move |_, t| (t.shot)(name)))
}

define_class!(
    /// Something let go of over a page, as far as the page's view can tell.
    // SAFETY: NSObject has no subclassing requirements; Dropped does not implement Drop.
    #[unsafe(super(NSObject))]
    struct Dropped;

    impl Dropped {
        #[unsafe(method_id(draggingPasteboard))]
        fn pasteboard(&self) -> Retained<NSPasteboard> {
            NSPasteboard::pasteboardWithName(&ns("volant-smoke"))
        }
    }
);

fn drop_on_page(b: &Browser, file: &std::path::Path) -> bool {
    let board = NSPasteboard::pasteboardWithName(&ns("volant-smoke"));
    board.clearContents();
    let url = objc2_foundation::NSURL::fileURLWithPath(&ns(&file.to_string_lossy())).absoluteString().unwrap_or_default();
    board.setString_forType(&url, unsafe { NSPasteboardTypeFileURL });
    let info: Retained<Dropped> = unsafe { msg_send![Dropped::alloc(), init] };
    let info: &AnyObject = &info;
    let Some(w) = b.tabs.active.and_then(|id| b.webs.get(&id)) else { return false };
    unsafe {
        let how: usize = msg_send![&*w.web, draggingEntered: info];
        how == 1 && msg_send![&*w.web, performDragOperation: info]
    }
}

fn steps() -> Vec<Step> {
    let files: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let rest = files.clone();
    let look = || -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = std::env::var("VOLANT_SMOKE_FILES").or_else(|_| std::env::var("VOLANT_SMOKE_DIR")).map(|d| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect()).unwrap_or_default();
        files.retain(|p| p.is_file());
        files.sort();
        files.truncate(24);
        files
    };
    // Every kind there is, filling the page: what's in it shows, or plays.
    const KINDS: &str = "window.kinds = []; const seen = new Set(); let list = shelf.items.filter((i) => { const k = i.kind + (/heic$/i.test(i.name) ? '-heic' : ''); return !seen.has(k) && seen.add(k); });
        const next = () => { const i = list.shift(); if (!i) return; view(i.id); setTimeout(() => {
            const s = $('#big'), im = $('#big > img'), m = $('video,audio', s), p = $('pre', s), f = $$('.sheets img', s);
            kinds.push(i.name + ': ' + (im ? (im.src.includes('/file/') && im.naturalWidth === i.wide ? 'whole' : 'NOT ' + im.src + ' ' + im.naturalWidth + ' of ' + i.wide)
                : m ? (m.currentTime > 0.2 && m.duration > 0 ? 'plays' + (m.dataset.whole ? ' (whole)' : ' in parts') : 'NOT ' + m.readyState + ' ' + (m.error && m.error.message))
                : p ? (p.textContent.length ? 'read' : 'NOT') : i.kind === 'pdf' ? (f[0] && f[0].naturalWidth > 500 ? f.length + ' pages' : 'NOT') : 'icon')); next(); }, 1800); }; next();";
    let mut all: Vec<Step> = vec![
        (0.3, Box::new(|b, _| {
            super::theme::apply_appearance(volant_core::store::Appearance::Light, b.mtm);
            theme::refresh(b);
            b.settings.onboarded = true;
        })),
        go("mail"),
        (2.0, Box::new(|b, t| {
            t.check("the folder is open", b.locker.store.is_some() && !b.locker.is_locked());
            t.page(b, "the first page asks for an account", "return !$('#form').hidden && $('#both').hidden", |g| g == "true");
            (t.shot)("20-mail-first");
        })),
        (0.3, Box::new(|b, _| mail::pretend(b))),
        (0.8, Box::new(|b, t| {
            t.page(b, "messages are listed", "return $$('#list .item').length", |g| g.parse::<u32>().is_ok_and(|n| n > 3));
            js(b, "$('#list .item').click()");
        })),
        (1.5, Box::new(|b, t| {
            t.page(b, "one's shown", "return !!$('#paper iframe') && $('#subject').textContent.length > 2", |g| g == "true");
            (t.shot)("21-mail");
        })),
        go("notes"),
        (1.5, Box::new(|b, _| {
            let id = notes::add(b);
            notes::write(b, id, Some("Books\nStick and Rudder\nWind, Sand and Stars".into()), None);
            let id = notes::add(b);
            notes::write(b, id, Some("Saturday\n\nTen at the harbour. Jonas brings the thermos, and the bad map.\n\nAsk Mira about the ridge.".into()), None);
            let line = |color, width, f: &dyn Fn(f64) -> (f64, f64)| Stroke { tool: Tool::Pen, color, width, points: (0..=60).map(|i| f(i as f64 / 60.0)).map(|(x, y)| [x, y, 0.6]).collect() };
            let ink = vec![
                line(0, 3.0, &|t| (60.0 + 420.0 * t, 330.0 - 110.0 * (t * 9.0).sin().abs() * (1.0 - (t - 0.5).abs()))),
                line(3, 3.0, &|t| (430.0 + 26.0 * (t * 6.3).cos(), 190.0 + 26.0 * (t * 6.3).sin())),
                line(1, 5.0, &|t| (60.0 + 420.0 * t, 350.0 + 6.0 * (t * 30.0).sin())),
            ];
            notes::write(b, id, None, Some(ink));
            actions::reload(b, false);
        })),
        (1.5, Box::new(|b, t| {
            // Written in, and drawn on.
            js(b, "document.querySelector('textarea').value += '\\nBring a torch.'; document.querySelector('textarea').dispatchEvent(new Event('input', { bubbles: true })); $('[data-h=pen]').click()");
            t.page(b, "two notes are listed", "return $$('.list .item').length", |g| g == "2");
        })),
        (0.6, Box::new(|b, _| {
            js(b, "{ const c = $$('canvas').at(-1), r = c.getBoundingClientRect(), at = (type, i) => c.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 1, pointerType: 'mouse', button: 0, buttons: 1, isPrimary: true, clientX: r.left + 80 + i * 6, clientY: r.top + 420 + 30 * Math.sin(i / 4) })); at('pointerdown', 0); for (let i = 1; i < 50; i++) at('pointermove', i); at('pointerup', 50); }");
        })),
        (1.6, Box::new(|b, t| {
            let n = b.notes.all.iter().find(|n| n.text.starts_with("Saturday"));
            t.check("what's written is kept", n.is_some_and(|n| n.text.ends_with("Bring a torch.")));
            t.check(&format!("what's drawn is kept ({} strokes)", n.map_or(0, |n| n.ink.len())), n.is_some_and(|n| n.ink.len() == 4));
            (t.shot)("22-notes");
        })),
        go("vault"),
        shot(1.5, "23-vault-empty"),
        (0.2, Box::new(move |b, _| {
            let mut all = look();
            *files.lock().unwrap() = all.pop().into_iter().collect();
            stash::add(b, all);
        })),
        (8.0, Box::new(move |b, t| {
            t.check(&format!("{} files came in", b.stash.shelf.items.len()), b.stash.adding.is_none() && !b.stash.shelf.items.is_empty());
            for i in &b.stash.shelf.items {
                t.say(&format!("  {} {} {}x{} taken {}{}", i.name, i.size, i.wide, i.high, i.taken, if i.thumb { ", small picture" } else { "" }));
            }
            t.page(b, "small pictures show", "const a = $$('.shot img'); return a.length > 0 && a.every((i) => i.naturalWidth > 0)", |g| g == "true");
            if let Some(f) = rest.lock().unwrap().pop() {
                let n = b.stash.shelf.items.len();
                t.check("a file can be let go of over it", drop_on_page(b, &f));
                super::after(2.0, {
                    let t = t.clone();
                    move || with(move |b| t.check("and it's in the vault", b.stash.shelf.items.len() == n + 1))
                });
            }
        })),
        (2.5, Box::new(|b, t| {
            (t.shot)("24-vault");
            js(b, KINDS);
        })),
        shot(1.4, "25-viewer"),
        (15.0, Box::new(|b, t| {
            t.page(b, "every kind of file shows", "return kinds.join('; ')", |g| !g.is_empty() && !g.contains("NOT"));
            js(b, "{ const p = shelf.items.find((i) => i.kind === 'pdf'); if (p) view(p.id); }");
        })),
        (1.5, Box::new(|b, t| {
            (t.shot)("26-pdf");
            js(b, "close(); $('[data-t=files]').click()");
        })),
        shot(1.0, "27-files"),
        // Another page can't have what's in it.
        go("history"),
        (1.2, Box::new(|b, _| js(b, "fetch('volant://vault/file/1').then((r) => { window.got = r.status; }).catch(() => { window.got = 'refused'; }); { const i = new Image(); i.onload = () => { window.pic = 'seen'; }; i.onerror = () => { window.pic = 'refused'; }; i.src = 'volant://vault/file/1'; }"))),
        (1.0, Box::new(|b, t| t.page(b, "another page can't have a file", "return got + ' ' + pic", |g| (g.starts_with("404") || g.starts_with("refused")) && g.ends_with("refused")))),
        go("vault"),
        (0.6, Box::new(|b, _| {
            b.stash.originals.clear();
            locker::set_pass(b, "", "correct horse");
        })),
        (5.0, Box::new(|b, t| {
            t.check("a pass was set", b.locker.has_pass() && !b.locker.is_locked() && !b.locker.converting);
            t.page(b, "and it all still shows", "const a = $$('.shot img'); return a.length > 0 && a.every((i) => i.naturalWidth > 0)", |g| g == "true");
            locker::lock(b);
        })),
        (1.5, Box::new(|b, t| {
            t.check("locked", b.locker.is_locked() && b.stash.shelf.items.is_empty() && b.notes.all.is_empty() && b.mail.open.is_none());
            t.page(b, "nothing's left on the page", "return $$('.shot').length + ' ' + (typeof shelf === 'undefined' ? 0 : shelf.items.length)", |g| g == "0 0");
            (t.shot)("28-locked");
            locker::unlock(b, "wrong horse");
        })),
        (2.5, Box::new(|b, t| {
            t.check("a wrong pass is refused", b.locker.is_locked());
            (t.shot)("29-wrong");
            locker::unlock(b, "correct horse");
        })),
        (3.0, Box::new(|b, t| {
            t.check("unlocked", !b.locker.is_locked() && !b.stash.shelf.items.is_empty());
            t.page(b, "it's all back", "return $$('.shot img').length", |g| g.parse::<u32>().is_ok_and(|n| n > 0));
            super::theme::apply_appearance(volant_core::store::Appearance::Dark, b.mtm);
            theme::refresh(b);
        })),
        shot(1.5, "30-vault-dark"),
        go("notes"),
        shot(1.5, "31-notes-dark"),
        go("mail"),
        (0.6, Box::new(|b, _| mail::pretend(b))),
        (0.5, Box::new(|b, _| js(b, "$('#list .item').click()"))),
        shot(1.2, "32-mail-dark"),
        go("settings"),
        (1.5, Box::new(|b, _| js(b, "$('#pass-says').scrollIntoView({ block: 'center' })"))),
        (0.6, Box::new(|b, t| {
            t.page(b, "settings know there's a pass", "return $('#pass-set').hidden && !$('#pass-clear').hidden && !$('#lock-row').hidden", |g| g == "true");
            (t.shot)("33-settings");
            locker::clear_pass(b, "correct horse");
            super::theme::apply_appearance(volant_core::store::Appearance::Light, b.mtm);
            theme::refresh(b);
        })),
        (4.0, Box::new(|b, t| {
            t.check("the pass is gone", !b.locker.has_pass() && !b.locker.converting && !b.stash.shelf.items.is_empty());
            for a in b.mail.accounts.iter().map(|a| a.id).collect::<Vec<_>>() {
                mail::remove(b, a);
            }
        })),
    ];
    if std::env::var("VOLANT_SMOKE_PART").is_ok_and(|p| p == "mail") {
        all.clear();
    }
    if let Ok(server) = std::env::var("VOLANT_SMOKE_IMAP") {
        all.extend(posted(&server));
    }
    all
}

fn posted(server: &str) -> Vec<Step> {
    let mut words = server.split(' ').map(String::from);
    let (server, email, pass) = (words.next().unwrap_or_default(), words.next().unwrap_or_default(), words.next().unwrap_or_default());
    let find = |b: &Browser, words: &str, role: Role| mail::list(b, role, None, words, false).first().map(|m| (m.0, m.1, m.2.uid));
    let (server2, email2) = (server.clone(), email.clone());
    vec![
        go("mail"),
        (2.0, Box::new(move |b, _| {
            b.mail.pretend = false;
            mail::add(b, "other", &email, "not this one", &server);
        })),
        (5.0, Box::new(move |b, t| {
            t.check("a wrong password is refused by the server", b.mail.accounts.is_empty() && !b.mail.adding);
            t.page(b, "and the page says so", "return $('#wrong').hidden ? '' : $('#wrong').textContent", |g| !g.is_empty());
            mail::add(b, "other", &email2, &pass, &server2);
        })),
        (8.0, Box::new(move |b, t| {
            let n = mail::list(b, Role::Inbox, None, "", false).len();
            t.check(&format!("signed in, and {n} messages came"), b.mail.accounts.len() == 1 && n >= 40 && mail::has_more(b, Role::Inbox, None));
            if let Some(w) = find(b, "newsletter", Role::Inbox) {
                js(b, &format!("show('{}')", mail::word(&w)));
            }
        })),
        (2.5, Box::new(move |b, t| {
            t.check("a message in HTML opened", b.mail.open.as_ref().is_some_and(|o| o.1.html.is_some() && mail::calls_out(&o.1)));
            t.page(b, "the form went, and there's the list", "return $('#form').hidden && $$('#list .item').length", |g| g.parse::<u32>().is_ok_and(|n| n >= 40));
            t.page(b, "its pictures wait", "return !$('#pictures').hidden && document.title === 'Mail'", |g| g == "true");
            (t.shot)("34-real-mail");
            if let Some(w) = find(b, "a file", Role::Inbox) {
                mail::open(b, w);
            }
        })),
        (3.0, Box::new(move |b, t| {
            t.check("a file came whole", b.mail.open.as_ref().is_some_and(|o| o.1.attachments.iter().any(|a| a.data.len() == 1_024_000 && a.name == "Übersicht – plan.bin")));
            mail::save(b, 0, true);
            mail::search(b, "Number 77.");
            if let Some(w) = find(b, "Köln", Role::Inbox) {
                mail::put(b, w, Role::Archive);
            }
        })),
        (3.0, Box::new(move |b, t| {
            t.check("found on the server", b.mail.found.as_ref().is_some_and(|f| f.1.iter().any(|m| m.2.subject == "Older message 77")));
            t.check("kept in the vault", b.stash.shelf.items.iter().any(|i| i.size == 1_024_000));
            mail::look(b, Role::Archive);
        })),
        (3.0, Box::new(move |b, t| {
            t.check("archived", find(b, "Köln", Role::Archive).is_some() && find(b, "Köln", Role::Inbox).is_none());
            for a in b.mail.accounts.iter().map(|a| a.id).collect::<Vec<_>>() {
                mail::remove(b, a);
            }
            t.check("the account went", b.mail.accounts.is_empty());
        })),
    ]
}

/// Slows down everything that moves in the window, to have a look at it.
pub fn slowly(b: &Browser, speed: f32) {
    if let Some(l) = b.ui.root.layer() {
        l.setSpeed(speed);
    }
}

/// Has the real pointer go there, and press.
fn pointer(at: (f64, f64), press: bool) {
    use objc2_core_graphics::{CGEvent, CGEventTapLocation, CGEventType, CGMouseButton};
    let p = objc2_foundation::NSPoint::new(at.0, at.1);
    let kinds: &[CGEventType] = if press { &[CGEventType::LeftMouseDown, CGEventType::LeftMouseUp] } else { &[CGEventType::MouseMoved] };
    for k in kinds {
        let e = CGEvent::new_mouse_event(None, *k, p, CGMouseButton::Left);
        CGEvent::post(CGEventTapLocation::HIDEventTap, e.as_deref());
    }
}

/// Real presses on tabs, with a film of the screen and what's where at each moment of it.
fn clicks() -> Vec<Step> {
    let dir = std::env::var("VOLANT_SMOKE_DIR").unwrap_or_default();
    let mut all: Vec<Step> = Vec::new();
    let film = format!("{dir}/70-clicks.mov");
    all.push((0.5, Box::new(move |b, _| {
        let (o, high) = (b.window.frame(), objc2_app_kit::NSScreen::mainScreen(b.mtm).map_or(0.0, |s| s.frame().size.height));
        let at = format!("-R{},{},{},{}", o.origin.x, high - o.origin.y - o.size.height, 420, 460);
        let _ = std::process::Command::new("/usr/sbin/screencapture").args(["-x", "-v", "-V", "12", &at, &film]).spawn();
    })));
    /// When, where the plate is and where the light is; how many pointer steps there were by then; and whether there's more.
    #[derive(Default)]
    struct Seen {
        all: Vec<(f64, [[f64; 3]; 2], usize)>,
        did: Vec<(usize, bool)>,
        done: bool,
    }
    let on: Arc<Mutex<Seen>> = Arc::default();
    let o = on.clone();
    fn sample(o: Arc<Mutex<Seen>>, from: Instant) {
        super::after(1.0 / 125.0, move || {
            with(move |b| {
                let mut s = o.lock().unwrap();
                let n = s.did.len();
                s.all.push((from.elapsed().as_secs_f64(), super::ui::tabs_on_screen(b), n));
                let more = !s.done;
                drop(s);
                if more {
                    sample(o, from);
                }
            });
        });
    }
    all.push((2.0, Box::new(move |_, _| sample(o, Instant::now()))));
    for (i, press) in [(0, false), (0, true), (2, false), (2, true), (1, false), (1, true), (0, false), (1, false), (2, false), (0, false), (0, true)] {
        let o = on.clone();
        all.push((if press { 0.7 } else { 0.9 }, Box::new(move |b, t| {
            let Some(at) = super::ui::tab_at(b, i) else { return t.check("there's a tab to press", false) };
            o.lock().unwrap().did.push((i, press));
            pointer(at, press);
        })));
        if press {
            all.push((0.35, Box::new(move |b, t| t.check(&format!("tab {i} is in front once it's pressed"), b.tabs.here().position(|t| Some(t.id) == b.tabs.active) == Some(i)))));
        }
    }
    all.push((0.9, Box::new(move |_, t| {
        pointer((700.0, 500.0), false);
        let mut o = on.lock().unwrap();
        o.done = true;
        let mut text = String::new();
        for (n, d) in o.did.iter().enumerate() {
            text.push_str(&format!("-- {} {}\n", if d.1 { "press" } else { "over" }, d.0));
            let these: Vec<_> = o.all.iter().filter(|s| s.2 == n + 1).collect();
            for (at, [p, l], _) in &these {
                text.push_str(&format!("{at:.3}  {:.1}-{:.1} {:.2}  {:.1}-{:.1} {:.2}\n", p[0], p[1], p[2], l[0], l[1], l[2]));
            }
            if !d.1 || these.len() < 8 {
                continue;
            }
            // Neither edge ever goes back, and it's as it should be at the end.
            let (a, z) = (these[0].1[0], these[these.len() - 1].1[0]);
            let way = if z[0] > a[0] { 1.0 } else { -1.0 };
            let back = these.windows(2).flat_map(|w| [0, 1].map(|e| (w[0].1[0][e] - w[1].1[0][e]) * way)).fold(0.0, f64::max);
            let steps = these.windows(2).filter(|w| w[0].1[0] != w[1].1[0]).count();
            t.check(&format!("pressed, the plate went from {:.0} to {:.0} in {steps} steps, and back by {back:.2} at most", a[0], z[0]), back < 0.3 && (z[1] - z[0] - 34.0).abs() < 1.0 && z[2] == 1.0);
        }
        let _ = std::fs::write(format!("{dir}/70-clicks.txt"), text);
    })));
    all
}

/// Every menu, with its lines of lines; what Volant asks; and how they move, slowed down.
fn fluid() -> Vec<Step> {
    use super::views::Kind;
    use super::{find, help, sheet, switcher, ui};
    fn menu(b: &Browser, kind: Kind) {
        let (data, by) = match kind {
            Kind::Address => (0, &b.ui.address),
            Kind::Shield => (0, &b.ui.shield.hit),
            Kind::NewTab => (0, &b.ui.new_tab),
            Kind::Settings => (0, &b.ui.settings.hit),
            Kind::Place => (1, &b.ui.places[1].hit),
            Kind::Space => return switcher::try_menu(b),
            _ => match b.ui.rows.last() {
                Some(r) => (r.id, &r.hit),
                None => return,
            },
        };
        actions::asked(kind, data, by);
    }
    let open = |kind: Kind| -> Step { (0.4, Box::new(move |b, _| menu(b, kind))) };
    // What's on it, with the drop where it should be and the paper as big as it gets.
    let has = |name: &'static str, words: &'static [&'static str]| -> Step {
        (0.7, Box::new(move |_, t| {
            let (all, right, (w, h)) = sheet::says();
            let good = right && w > 240.0 && h > 60.0 && words.iter().all(|w| all.iter().any(|a| a == w));
            t.check(&format!("menu {name}, {w:.0} by {h:.0}: {}", all.join(", ")), good);
            (t.shot)(name);
        }))
    };
    let press = |secs: f64, words: &'static str| -> Step { (secs, Box::new(move |_, t| t.check(&format!("\u{201c}{words}\u{201d} can be pressed"), sheet::press(words)))) };
    let key = |code: u16| -> Step { (0.25, Box::new(move |_, t| t.check(&format!("key {code}"), sheet::key(code, "")))) };
    let shut = || -> Step { (0.2, Box::new(|_, t| t.check("it closes", sheet::close() && !sheet::is_open()))) };
    let mut all: Vec<Step> = vec![
        (0.3, Box::new(|b, _| {
            theme::apply_appearance(volant_core::store::Appearance::Light, b.mtm);
            theme::refresh(b);
            b.settings.onboarded = true;
            actions::open_tab(b, "https://www.iana.org/help/example-domains", true);
            actions::open_tab(b, "https://example.com/", true);
        })),
        (2.5, Box::new(|b, _| menu(b, Kind::Address))),
        has("40-page", &["Bookmark", "Copy", "Reader", "Print", "Find on Page…", "Less", "More", "Block Ads Here", "Hide Part of the Page…"]),
        key(125),
        key(124),
        key(125),
        (0.5, Box::new(|_, t| {
            t.check("the drop went along with the keys", sheet::says().1);
            (t.shot)("41-page-keys");
        })),
        press(0.1, "More"),
        (0.5, Box::new(|b, t| {
            let z = b.tabs.active.and_then(|id| b.webs.get(&id)).map_or(0.0, web::zoom);
            t.check(&format!("bigger ({z})"), z > 1.05);
            (t.shot)("42-page-zoom");
        })),
        press(0.1, "As It Was"),
        key(53),
        (0.4, Box::new(|_, t| t.check("Escape closed it", !sheet::is_open()))),
        open(Kind::Shield),
        has("43-shield", &["Block Ads Here", "Hide Part of the Page…", "Filter Lists and Settings"]),
        shut(),
        open(Kind::Tab),
        has("44-tab", &["Pin", "Duplicate", "Copy Link", "Move To", "Close Tab"]),
        press(0.1, "Move To"),
        has("45-tab-move", &["Move To"]),
        key(123),
        has("46-tab-back", &["Pin", "Move To"]),
        press(0.1, "Duplicate"),
        (1.5, Box::new(|b, t| {
            t.check("and it's pressed once it's gone", !sheet::is_open() && b.tabs.here().filter(|t| t.url.contains("example.com")).count() > 1);
            actions::close_current(b);
        })),
        open(Kind::NewTab),
        has("47-new", &["New Private Tab", "Reopen Closed Tab", "Recently Closed"]),
        press(0.1, "Recently Closed"),
        has("48-closed", &["Recently Closed"]),
        shut(),
        open(Kind::Settings),
        has("49-settings", &["Bookmarks", "History", "Passwords", "Light", "Dark", "Block Ads and Trackers", "All Settings", "Keyboard Shortcuts", "About Volant"]),
        press(0.1, "Dark"),
        (1.0, Box::new(|_, t| {
            t.check("it's still open, in dark", sheet::is_open() && theme::current().dark);
            (t.shot)("50-settings-dark");
        })),
        press(0.1, "Light"),
        (0.5, Box::new(|_, t| t.check("and light again", sheet::is_open() && !theme::current().dark))),
        shut(),
        open(Kind::Place),
        has("51-notes", &["Open Notes", "Take Out of the Bar"]),
        shut(),
        open(Kind::Space),
        has("52-space", &["New Tab There", "Rename…"]),
        shut(),
        (0.4, Box::new(|b, t| {
            let t = t.clone();
            ui::question(b, "Delete “Work”? Its 3 tabs close, and what its sites kept goes with it.", &["Delete", "Cancel"], move |_, i| t.check("Return says the likely answer", i == 1));
        })),
        (0.7, Box::new(|_, t| {
            (t.shot)("53-question");
            sheet::key(36, "");
        })),
        (0.6, Box::new(|b, _| help::shortcuts(b))),
        shot(0.8, "54-shortcuts"),
        shut(),
        (0.3, Box::new(|b, _| help::about(b))),
        has("55-about", &["Website", "Source", "Check for Updates"]),
        shut(),
        (0.3, Box::new(|b, _| {
            find::open(b);
            ui::notice(b, "Nothing to undo");
        })),
        shot(0.8, "56-find-and-notice"),
        (0.2, Box::new(|b, _| {
            find::close(b);
            slowly(b, 0.1);
            menu(b, Kind::Address);
        })),
    ];
    // Ten times as slow: a third of a second of it each.
    all.extend(["60-pour-a", "60-pour-b", "60-pour-c", "60-pour-d", "60-pour-e"].map(|n| shot(0.35, n)));
    all.push((0.1, Box::new(|b, _| {
        slowly(b, 1.0);
        sheet::close();
    })));
    all.push((0.6, Box::new(|b, _| {
        slowly(b, 0.1);
        crate::shared::spaces::private(b);
    })));
    all.extend(["61-flow-a", "61-flow-b", "61-flow-c", "61-flow-d", "61-flow-e"].map(|n| shot(0.3, n)));
    all.push((0.1, Box::new(|b, _| {
        slowly(b, 1.0);
        crate::shared::spaces::close_private(b);
    })));
    all.push((0.6, Box::new(|b, _| {
        slowly(b, 0.1);
        super::command::open(b, super::command::Mode::NewTab, "");
    })));
    all.extend(["62-bar-a", "62-bar-b", "62-bar-c", "62-bar-d"].map(|n| shot(0.35, n)));
    all.push((0.1, Box::new(|b, _| {
        slowly(b, 1.0);
        super::command::close(b);
    })));
    // Lines of lines, sliding in where the menu is.
    all.push((0.6, Box::new(|b, _| menu(b, Kind::Tab))));
    all.push((0.8, Box::new(|b, _| {
        slowly(b, 0.1);
        sheet::press("Move To");
    })));
    all.extend(["63-slide-a", "63-slide-b", "63-slide-c", "63-slide-d"].map(|n| shot(0.4, n)));
    all.push((0.1, Box::new(|b, _| {
        slowly(b, 1.0);
        sheet::close();
    })));
    // What the window's own work for one comes to, before it's shown.
    all.push((0.5, Box::new(|b, t| {
        let (mut took, mut all) = (Vec::new(), true);
        for i in 0..9 {
            let from = std::time::Instant::now();
            // (Right here: asked for the usual way it waits until this is done.)
            if i % 2 == 0 {
                let by = b.ui.address.clone();
                sheet::open(b, &by, |b| crate::shared::menus::address(b));
            } else {
                let by = b.ui.settings.hit.clone();
                sheet::open(b, &by, |b| Some(crate::shared::menus::settings(b)));
            }
            took.push(from.elapsed().as_secs_f64() * 1000.0);
            all &= sheet::close();
        }
        took.sort_by(f64::total_cmp);
        t.check(&format!("a menu is made in {:.1} ms (the middle of nine)", took[4]), all && took[4] < 60.0);
    })));
    all.extend(clicks());
    // The pointer goes over the tabs, past the one in front and the gaps, and back: the light never goes out.
    // When, how much of the light there was, and what the pointer went over then.
    let saw: Arc<Mutex<Vec<(f64, f64, Option<usize>)>>> = Arc::default();
    all.push((0.3, Box::new(|b, _| super::ui::point_at_tab(b, Some(0)))));
    // (It comes up first.)
    all.push((0.6, Box::new(|_, _| {})));
    let began = Instant::now();
    for at in [Some(0), Some(1), None, Some(2), Some(1), None, Some(0), Some(2), None, Some(1), Some(0)] {
        let w = saw.clone();
        all.push((if at.is_some() { 0.05 } else { 0.02 }, Box::new(move |b, _| {
            w.lock().unwrap().push((began.elapsed().as_secs_f64(), super::ui::tabs_on_screen(b)[1][2], at));
            super::ui::point_at_tab(b, at);
        })));
    }
    all.push((0.6, Box::new(move |b, t| {
        let saw = saw.lock().unwrap();
        // (A Mac that's busy can make more of a gap than a pointer does; it dims in one that long, and is back.)
        let held = saw.windows(2).any(|w| w[0].2.is_none() && w[1].0 - w[0].0 > 0.08);
        // (Held up for longer than that over nothing, it's right to go out. What's seen until it's back says nothing.)
        let stuck: Vec<f64> = saw.windows(2).filter(|w| w[0].2.is_none() && w[1].0 - w[0].0 > 0.2).map(|w| w[1].0).collect();
        let judged: Vec<f64> = saw.iter().filter(|s| !stuck.iter().any(|t| (0.0..0.3).contains(&(s.0 - t)))).map(|s| s.1).collect();
        let (lit, there) = (judged.len() > 6 && judged.iter().all(|l| *l > if held { 0.5 } else { 0.99 }), super::ui::is_tab_lit(b, 0));
        if held || !lit || !there {
            t.say(&format!("(when, how much of the light, over what: {saw:.2?})"));
            t.say(&format!("and at the end {:?}, at tab 0: {there}", super::ui::tabs_on_screen(b)));
        }
        t.check("the light went along with the pointer, and never went out", lit && there);
        super::ui::point_at_tab(b, None);
    })));
    // The sidebar on its way out, held there: the page is right beside it, and between where it was and will be.
    for (p, n) in [(0.85, "65-panel-a"), (0.4, "65-panel-b"), (0.1, "65-panel-c")] {
        all.push((0.3, Box::new(move |b, _| super::ui::hold_sidebar(b, Some(p)))));
        all.push((0.4, Box::new(move |b, t| {
            let (x, y) = super::anim::seen_from(&b.ui.content, &b.ui.root);
            t.check(&format!("the page is at {x:.0}, {y:.0} with the sidebar there by {p}"), (x - 8.0 - 244.0 * p).abs() < 1.0 && (y - 50.0 + 42.0 * p).abs() < 1.0);
        })));
        all.push(shot(0.1, n));
    }
    all.push((0.3, Box::new(|b, _| super::ui::hold_sidebar(b, None))));
    // How far the plate is drawn out on the way from one space to the other.
    all.push((0.6, Box::new(|b, _| crate::shared::spaces::private(b))));
    let most = Arc::new(Mutex::new(0.0f64));
    for _ in 0..6 {
        let m = most.clone();
        all.push((0.03, Box::new(move |b, _| {
            let mut m = m.lock().unwrap();
            *m = m.max(switcher::stretch(b));
        })));
    }
    all.push((1.0, Box::new(move |b, t| {
        let (m, still) = (*most.lock().unwrap(), switcher::stretch(b));
        t.check(&format!("the plate flowed: drawn out by {m:.2}, then {still:.2}"), m > 0.05 && still.abs() < 0.01 && switcher::is_right(b));
        menu(b, Kind::Tab);
    })));
    all.push(has("64-private-tab", &["Duplicate", "Move To", "Close Tab"]));
    all.push((0.1, Box::new(|b, _| {
        sheet::close();
        crate::shared::spaces::close_private(b);
    })));
    all
}

/// What a test does, and when: so many seconds after it began.
#[derive(Default)]
pub struct Plan(std::cell::RefCell<Vec<(f64, Box<dyn FnOnce(&mut Browser) + Send>)>>);

impl Plan {
    pub fn at(&self, secs: f64, f: Box<dyn FnOnce(&mut Browser) + Send>) {
        self.0.borrow_mut().push((secs, f));
    }

    /// Off it goes, a step at a time. When one's held up (a Mac that's busy can
    /// take seconds over a picture), so are the ones after it: what the app was
    /// to have time for, it has time for.
    pub fn go(self, report: Arc<Mutex<String>>) {
        let mut all = self.0.into_inner();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        std::thread::spawn(move || {
            let (began, mut late) = (Instant::now(), 0.0f64);
            for (secs, f) in all {
                let due = Duration::from_secs_f64(secs + late);
                std::thread::sleep(due.saturating_sub(began.elapsed()));
                let (tx, rx) = std::sync::mpsc::channel();
                super::on_main(move || {
                    let now = Instant::now();
                    with(f);
                    let _ = tx.send(now);
                });
                let Ok(now) = rx.recv() else { continue };
                let behind = now.duration_since(began).as_secs_f64() - secs;
                if behind > late + 1.0 {
                    report.lock().unwrap().push_str(&format!("(the test was held up for {:.1} s before {secs:.1} s, so the rest comes later)\n", behind - late));
                }
                late = late.max(behind);
            }
        });
    }
}

/// Plans it all from this many seconds on, and says how many it takes.
pub fn private(from: f64, tale: Tale, plan: &Plan) -> f64 {
    all(from, steps(), tale, plan)
}

/// The same for the menus.
pub fn menus(from: f64, tale: Tale, plan: &Plan) -> f64 {
    all(from, fluid(), tale, plan)
}

/// The same for the tabs, at the side and along the top.
pub fn tabs(from: f64, tale: Tale, plan: &Plan) -> f64 {
    all(from, super::smoke_tabs::steps(), tale, plan)
}

/// The same for the Mac's own look.
pub fn glass(from: f64, tale: Tale, plan: &Plan) -> f64 {
    all(from, super::smoke_glass::steps(), tale, plan)
}

fn all(from: f64, steps: Vec<Step>, tale: Tale, plan: &Plan) -> f64 {
    let mut at = from;
    for (secs, f) in steps {
        at += secs;
        let t = tale.clone();
        plan.at(at, Box::new(move |b| f(b, &t)));
    }
    at - from
}
