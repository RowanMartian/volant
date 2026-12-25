//! The part of `--smoke-test` that goes through Mail, Notes and the Vault. With
//! $VOLANT_SMOKE_FILES, a folder of files to put in the vault; with
//! $VOLANT_SMOKE_IMAP ("host:port email password"), mail from a real server.

use super::{actions, ns, theme, web, with, Browser};
use crate::shared::{locker, mail, notes, stash};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{define_class, msg_send, AnyThread};
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeFileURL};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use volant_core::imap::Role;
use volant_core::notes::{Stroke, Tool};

type Shot = Arc<dyn Fn(&str) + Send + Sync>;
/// How long after the last one, and what's done.
type Step = (f64, Box<dyn FnOnce(&mut Browser, &Tale) + Send>);

/// Where it's written down how it went.
#[derive(Clone)]
pub struct Tale {
    pub report: Arc<Mutex<String>>,
    pub shot: Shot,
}

impl Tale {
    fn say(&self, line: &str) {
        self.report.lock().unwrap().push_str(&format!("{line}\n"));
        eprintln!("{line}");
    }

    fn check(&self, what: &str, good: bool) {
        self.say(&format!("private pages: {what}: {}", if good { "yes" } else { "WENT WRONG" }));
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

fn js(b: &Browser, code: &str) {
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
    let mut at = from;
    for (secs, f) in steps() {
        at += secs;
        let t = tale.clone();
        plan.at(at, Box::new(move |b| f(b, &t)));
    }
    at - from
}
