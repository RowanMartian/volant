//! `--canard-selftest`: checks on real pages, from a small server in here, that
//! tabs sleep and wake as they were, that pages keep to the memory limit, and
//! that a page made ahead is there on Return. Writes canard.txt to
//! $VOLANT_SMOKE_DIR and quits; CI fails unless its last line is PASS.

use super::{instant, logins, sleep, spaces};
use crate::os::{actions, after, quit, vault, web, with, Browser};
use canard::logins::Login;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use volant_core::tabs::TabId;

const PAGE: &str = r#"<!doctype html><title>TITLE</title><body style="font:20px sans-serif">
<input id=a name=a><input type=password id=p><textarea id=t></textarea><input type=checkbox id=c><div id=e contenteditable>
</div><div style="height:4000px;background:linear-gradient(#cde,#345)">PATH</div>"#;

type Asked = Arc<Mutex<HashMap<String, u32>>>;

fn serve() -> Option<(u16, Asked)> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    let port = listener.local_addr().ok()?.port();
    let asked: Asked = Default::default();
    let count = asked.clone();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let count = count.clone();
            std::thread::spawn(move || {
                // All of the request, with the form that may come after its head.
                let (mut head, mut buf) = (String::new(), [0u8; 4096]);
                loop {
                    let n = s.read(&mut buf).unwrap_or(0);
                    head.push_str(&String::from_utf8_lossy(&buf[..n]));
                    let form = head.to_lowercase().split_once("content-length: ").and_then(|(_, l)| l.lines().next()?.trim().parse().ok()).unwrap_or(0);
                    if n == 0 || head.split_once("\r\n\r\n").is_some_and(|(_, rest)| rest.len() >= form) {
                        break;
                    }
                }
                // Connections are made in advance, and some close without having asked for anything.
                let Some(path) = head.split_whitespace().nth(1).map(str::to_string) else {
                    *count.lock().unwrap().entry(String::new()).or_default() += 1;
                    return;
                };
                // As far away as a typical site.
                if path == "/" || path == "/plain" {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
                *count.lock().unwrap().entry(path.clone()).or_default() += 1;
                let (status, body) = if path.contains("icon") { ("404 Not Found", String::new()) } else { ("200 OK", PAGE.replace("TITLE", &format!("Page {path}")).replace("PATH", &path)) };
                // Signed in: it no longer asks for a password.
                let body = if path == "/in" { body.replace("type=password", "") } else { body };
                let frame = |m: &str| format!("<iframe width=400 height=300 src='https://www.youtube.com/embed/aqz-KE-bpKQ{m}'></iframe>");
                let body = if path == "/embeds" { body + &frame("") + &frame("?_load=1") } else { body };
                let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    Some((port, asked))
}

/// What the steps pass on to each other.
struct Run {
    site: String,
    asked: Asked,
    report: String,
    a: TabId,
    b: TabId,
    writing: TabId,
    used: u64,
}

impl Run {
    fn check(&mut self, what: &str, ok: bool, detail: &str) {
        self.report.push_str(&format!("{} {what}{}{detail}\n", if ok { "ok  " } else { "FAIL" }, if detail.is_empty() { "" } else { ": " }));
    }
    fn times(&self, path: &str) -> u32 {
        self.asked.lock().unwrap().get(path).copied().unwrap_or(0)
    }
}

type R = Rc<RefCell<Run>>;
type Step = (f64, Box<dyn FnOnce(&mut Browser, &R)>);

const FILL: &str = "a.value='hello';p.value='secret';t.value='a draft';c.checked=true;sessionStorage.setItem('cart','3 \"things\"');scrollTo(0,1500);''";
const LOOK: &str = "[location.pathname,Math.round(scrollY),a.value,p.value,t.value,c.checked,sessionStorage.getItem('cart'),history.length,document.visibilityState].join('|')";
const WRITE: &str = "e.textContent='some words';e.dispatchEvent(new InputEvent('input',{bubbles:true,composed:true}));''";

const SIGN_IN: &str = "document.cookie='who=ada;max-age=9999';localStorage.setItem('who','ada');'ada|'+localStorage.getItem('who')";
const SIGNED_IN: &str = "[location.pathname,document.cookie,localStorage.getItem('who')||''].join('|')";

/// Asks the page in a tab for `js` and hands the answer on with the run.
fn ask(b: &Browser, id: TabId, r: &R, js: &str, then: impl FnOnce(&mut Run, String) + 'static) {
    let r = r.clone();
    match b.webs.get(&id) {
        Some(w) => web::ask(w, js, move |t| then(&mut r.borrow_mut(), t.unwrap_or_else(|| "no answer".into()))),
        None => then(&mut r.borrow_mut(), "no view".into()),
    }
}

fn asked_for(r: &Run, n: u32) -> String {
    format!("asked for {n} times, and {} connections asked for nothing", r.times(""))
}

/// Times how long the page asked for just now takes to be on the screen.
fn time(r: &R, what: &'static str, path: &'static str, since: Instant) {
    let r = r.clone();
    after(0.004, move || {
        with(move |b| {
            let late = since.elapsed().as_secs() >= 3;
            let js = "location.pathname+' '+document.visibilityState+' '+performance.getEntriesByName('first-contentful-paint').length";
            let Some(id) = b.tabs.active.filter(|_| !late) else { return };
            let again = r.clone();
            ask(b, id, &r, js, move |run, got| {
                if got == format!("{path} visible 1") {
                    run.report.push_str(&format!("     {what}: {} ms from Return to painted\n", since.elapsed().as_millis()));
                } else {
                    time(&again, what, path, since);
                }
            });
        })
    });
}

pub fn start(b: &mut Browser) {
    b.settings.onboarded = true;
    b.settings.ublock = false;
    b.settings.canard = true;
    b.settings.instant = true;
    b.settings.memory_limit = 0;
    let Some((port, asked)) = serve() else { return finish("FAIL no server\n") };
    let run = Run { site: format!("http://127.0.0.1:{port}"), asked, report: String::new(), a: 0, b: 0, writing: 0, used: 0 };
    let steps: Vec<Step> = vec![
        // A tab with a page behind it, half filled in and scrolled down.
        (2.0, Box::new(|b, r| {
            let url = format!("{}/one", r.borrow().site);
            r.borrow_mut().a = actions::open_tab(b, &url, true);
        })),
        (2.5, Box::new(|b, r| ask(b, r.borrow().a, r, "location.href='/two';''", |_, _| {}))),
        (2.0, Box::new(|b, r| ask(b, r.borrow().a, r, FILL, |_, _| {}))),
        (0.7, Box::new(|b, r| {
            let url = format!("{}/b", r.borrow().site);
            r.borrow_mut().b = actions::open_tab(b, &url, true);
        })),
        (2.0, Box::new(|b, r| sleep::put(b, r.borrow().a))),
        (1.5, Box::new(|b, r| {
            let id = r.borrow().a;
            let asleep = !b.webs.contains_key(&id) && b.tabs.get(id).is_some_and(|t| t.asleep);
            let kept = b.tabs.get(id).and_then(|t| t.kept.as_ref()).map(|k| (k.state.len(), k.picture.len(), k.size, k.scroll, k.storage.len()));
            r.borrow_mut().check("it sleeps", asleep, &format!("{kept:?}"));
            r.borrow_mut().check("with a picture", kept.is_some_and(|k| k.1 > 1000), "");
            actions::select(b, id);
            let covered = sleep::is_covered(b);
            r.borrow_mut().check("the picture shows at once", covered, "");
        })),
        (2.0, Box::new(|b, r| {
            let covered = sleep::is_covered(b);
            r.borrow_mut().check("and goes when the page is back", !covered, "");
            let id = r.borrow().a;
            ask(b, id, r, LOOK, |r, got| {
                r.check("it wakes as it was, without the password", got == "/two|1500|hello||a draft|true|3 \"things\"|2|visible", &got);
            });
            let visits = b.history.get(&format!("{}/two", r.borrow().site)).map_or(0, |p| p.visits);
            r.borrow_mut().check("waking isn't a visit", visits == 1, &visits.to_string());
            actions::back(b);
        })),
        (1.5, Box::new(|b, r| {
            let id = r.borrow().a;
            ask(b, id, r, "location.pathname", |r, got| r.check("Back still works", got == "/one", &got));
            // Closed and reopened, it has the same pages.
            actions::forward(b);
        })),
        (1.5, Box::new(|b, r| {
            actions::close_tab(b, r.borrow().a);
            actions::reopen_closed(b);
            r.borrow_mut().a = b.tabs.active.unwrap_or(0);
        })),
        (2.0, Box::new(|b, r| {
            let id = r.borrow().a;
            ask(b, id, r, "location.pathname+'|'+history.length", |r, got| r.check("a reopened tab has its pages", got == "/two|2", &got));
            let url = format!("{}/write", r.borrow().site);
            r.borrow_mut().writing = actions::open_tab(b, &url, true);
        })),
        (2.0, Box::new(|b, r| {
            ask(b, r.borrow().writing, r, WRITE, |_, _| {});
            let url = format!("{}/front", r.borrow().site);
            actions::open_tab(b, &url, true);
        })),
        // The memory limit.
        (2.0, Box::new(|b, _| {
            b.tabs.list.iter_mut().for_each(|t| t.last_active = t.last_active.saturating_sub(1000));
            sleep::look(b);
        })),
        (1.0, Box::new(|b, r| {
            r.borrow_mut().used = b.sleep.used;
            b.settings.memory_limit = 1;
            sleep::look(b);
        })),
        (14.0, Box::new(|b, r| {
            let mut r = r.borrow_mut();
            let (before, used) = (r.used >> 20, b.sleep.used >> 20);
            r.check("pages are measured", before > 20, "");
            r.check("sleep gives the memory back", used * 4 < before * 3, &format!("{before} MB, then {used} MB"));
            let (a, c, w) = (b.webs.contains_key(&r.a), b.webs.contains_key(&r.b), b.webs.contains_key(&r.writing));
            r.check("over the limit, tabs sleep", !a && !c, &format!("{} of {} awake", b.webs.len(), b.tabs.len()));
            r.check("but not one that's being written in", w, "");
            r.check("nor the one in front", b.tabs.active.is_some_and(|id| b.webs.contains_key(&id)), "");
            b.settings.memory_limit = 0;
        })),
        (0.3, Box::new(|b, r| {
            let url = format!("{}/plain", r.borrow().site);
            time(r, "a page the usual way", "/plain", Instant::now());
            actions::navigate(b, &url);
        })),
        (2.0, Box::new(|b, _| actions::back(b))),
        // A page made ahead. (localhost, not 127.0.0.1: another site than the one in front.)
        (1.5, Box::new(|b, r| {
            let url = format!("{}/", r.borrow().site.replace("127.0.0.1", "localhost"));
            for _ in 0..6 {
                b.history.visit(&url, "Often", crate::os::now());
            }
            let typed = volant_core::omnibox::display(&url);
            instant::consider(b, &typed, &typed);
        })),
        (2.5, Box::new(|b, r| {
            let url = format!("{}/", r.borrow().site.replace("127.0.0.1", "localhost"));
            let (n, visits) = (r.borrow().times("/"), b.history.get(&url).map_or(0, |p| p.visits));
            let asked = asked_for(&r.borrow(), n);
            r.borrow_mut().check("the page loads ahead", n == 1, &asked);
            r.borrow_mut().check("out of sight of the history", visits == 6 && b.tabs.list.iter().all(|t| t.url != url), &visits.to_string());
            let typed = volant_core::omnibox::resolve(&volant_core::omnibox::display(&url), &b.settings.engine);
            time(r, "a page made ahead", "/", Instant::now());
            actions::navigate(b, &typed);
        })),
        (0.7, Box::new(|b, r| {
            let Some(id) = b.tabs.active else { return };
            let url = format!("{}/", r.borrow().site.replace("127.0.0.1", "localhost"));
            let (n, visits) = (r.borrow().times("/"), b.history.get(&url).map_or(0, |p| p.visits));
            let asked = asked_for(&r.borrow(), n);
            r.borrow_mut().check("Return shows it, without asking again", n == 1, &asked);
            r.borrow_mut().check("and it's been visited", visits == 7 && b.tabs.get(id).is_some_and(|t| t.url == url && t.title == "Page /"), &visits.to_string());
            ask(b, id, r, "location.pathname+'|'+document.visibilityState+'|'+innerWidth+'|'+history.length", |r, got| {
                let wide = got.split('|').nth(2).and_then(|w| w.parse::<u32>().ok()).is_some_and(|w| w > 300);
                r.check("in sight, with the earlier page behind it", got.starts_with("/|visible|") && got.ends_with("|2") && wide, &got);
            });
        })),
        (0.7, Box::new(|b, _| actions::back(b))),
        (2.0, Box::new(|b, r| {
            let Some(id) = b.tabs.active else { return };
            ask(b, id, r, "location.pathname", |r, got| r.check("which Back returns to", got == "/front", &got));
            // A wrong guess goes away.
            let url = format!("{}/", r.borrow().site.replace("127.0.0.1", "localhost"));
            let typed = volant_core::omnibox::display(&url);
            instant::consider(b, &typed, &typed);
        })),
        (1.0, Box::new(|b, r| {
            let before = b.webs.len();
            instant::field_closed(b);
            let r = r.clone();
            after(0.5 * pace(), move || {
                with(move |b| {
                    r.borrow_mut().check("a wrong guess is let go", b.webs.len() == before - 1, &format!("{before} views, then {}", b.webs.len()));
                })
            });
        })),
        // Private tabs and spaces: what one knows, the others don't.
        (1.0, Box::new(|b, r| {
            let Some(id) = b.tabs.active else { return };
            ask(b, id, r, SIGN_IN, |r, got| r.check("signed in", got == "ada|ada", &got));
        })),
        (0.3, Box::new(|b, r| {
            spaces::private(b);
            let url = format!("{}/secret", r.borrow().site);
            actions::navigate(b, &url);
        })),
        (2.0, Box::new(|b, r| {
            let Some(id) = b.tabs.active else { return };
            ask(b, id, r, SIGNED_IN, |r, got| r.check("a private tab has no sign-ins", got == "/secret||", &got));
            ask(b, id, r, SIGN_IN, |_, _| {});
        })),
        (0.5, Box::new(|b, r| {
            let url = format!("{}/secret", r.borrow().site);
            let written = b.tabs.to_session().serialize();
            r.borrow_mut().check("it's in no history and no session", b.history.get(&url).is_none() && !written.contains("secret"), "");
            actions::close_current(b);
            r.borrow_mut().check("closing it goes back", !b.tabs.is_private() && b.tabs.active_tab().is_some_and(|t| !t.url.contains("secret")), "");
            spaces::private(b);
            actions::navigate(b, &url);
        })),
        (2.0, Box::new(|b, r| {
            let Some(id) = b.tabs.active else { return };
            ask(b, id, r, SIGNED_IN, |r, got| r.check("the next private tab knows nothing of it", got == "/secret||", &got));
        })),
        (0.5, Box::new(|b, r| {
            actions::close_current(b);
            if web::has_spaces() {
                spaces::add(b, "Work");
                let id = b.spaces.list[1].id;
                spaces::go(b, id);
                let url = format!("{}/work", r.borrow().site);
                actions::navigate(b, &url);
            }
        })),
        (2.0, Box::new(|b, r| {
            if let Some(id) = b.tabs.active.filter(|_| web::has_spaces()) {
                ask(b, id, r, SIGNED_IN, |r, got| r.check("a new space has no sign-ins", got == "/work||", &got));
                ask(b, id, r, SIGN_IN.replace("ada", "worker").as_str(), |_, _| {});
                actions::open_tab(b, &format!("{}/work2", r.borrow().site), true);
            }
        })),
        (2.0, Box::new(|b, r| {
            if let Some(id) = b.tabs.active.filter(|_| web::has_spaces()) {
                ask(b, id, r, SIGNED_IN, |r, got| r.check("its tabs share theirs", got == "/work2|who=worker|worker", &got));
            }
        })),
        (0.5, Box::new(|b, r| {
            spaces::go(b, 0);
            if let Some(id) = b.tabs.active {
                ask(b, id, r, SIGNED_IN, |r, got| r.check("the first space kept its own", got.ends_with("|who=ada|ada"), &got));
            }
            if let Some(id) = b.spaces.list.get(1).map(|s| s.id) {
                spaces::remove(b, id);
            }
        })),
        (4.5, Box::new(|b, r| {
            let mut r = r.borrow_mut();
            r.check("a deleted space is gone, with its data", b.spaces.list.len() == 1 && b.spaces.gone.is_empty() && b.tabs.list.iter().all(|t| t.space == 0), &format!("{:?}", b.spaces.gone));
        })),
        // A password: offered for saving, kept by the system, filled in when asked.
        (0.1, Box::new(|b, r| {
            b.logins.yes = true;
            actions::navigate(b, &format!("{}/login", r.borrow().site));
        })),
        (1.5, Box::new(|b, r| {
            let Some(id) = b.tabs.active else { return };
            r.borrow_mut().check("no key for a site that's new", logins::choices(b).is_empty(), "");
            ask(b, id, r, "document.body.innerHTML='<form action=/in><input name=u autocomplete=username><input type=password id=p name=w><button>In</button></form>';u=document.forms[0].u;u.value='ada';p.value='l0ve \"lace';document.forms[0].method='post';document.forms[0].requestSubmit();''", |_, _| {});
        })),
        (5.0, Box::new(|b, r| {
            let Some(id) = b.tabs.active else { return };
            ask(b, id, r, "location.href", |r, got| r.check("the form was sent", got.ends_with("/in"), &got));
        })),
        (0.5, Box::new(|b, r| {
            actions::navigate(b, &format!("{}/login", r.borrow().site));
        })),
        (2.0, Box::new(|b, r| {
            let had = logins::choices(b);
            r.borrow_mut().check("the system kept the password", had.len() == 1 && had[0].name == "ada", &format!("{had:?}, {:?}", vault::list().map(|l| l.len())));
            if let Some(id) = b.tabs.active {
                ask(b, id, r, "[a.value,p.value].join('|')", |r, got| r.check("nothing's filled in unasked", got == "|", &got));
            }
            logins::fill(b, 0);
        })),
        (1.5, Box::new(|b, r| {
            let Some(id) = b.tabs.active else { return };
            ask(b, id, r, "[a.value,p.value,typeof canardFill,typeof (window.webkit&&webkit.messageHandlers&&webkit.messageHandlers.canardLogins)].join('|')", |r, got| {
                r.check("and filled it in, out of the page's reach", got == "ada|l0ve \"lace|undefined|undefined", &got)
            });
        })),
        (0.5, Box::new(|b, r| {
            let mut r = r.borrow_mut();
            let login = Login { site: r.site.replace("http://", ""), name: "ada".into() };
            let gone = vault::remove(&login).and_then(|_| vault::list());
            r.check("and forgets it when told", gone.as_ref().is_ok_and(|all| !all.contains(&login)), &format!("{:?}", gone.map(|l| l.len())));
            drop(r);
            // An address that tracks, as from a link in another app.
            let url = format!("{}/letter", b.tabs.active_tab().map(|t| t.url.trim_end_matches("/login").to_string()).unwrap_or_default());
            actions::navigate(b, &url);
        })),
        (1.5, Box::new(|b, r| {
            let Some(id) = b.tabs.active else { return };
            let js = "location.href='/story?utm_source=letter&id=7&fbclid=x#end';''";
            ask(b, id, r, js, |_, _| {});
        })),
        (1.5, Box::new(|b, r| {
            let Some(id) = b.tabs.active else { return };
            let site = r.borrow().site.clone();
            let tracked: Vec<String> = b.history.recent(99).iter().filter(|p| p.url.contains("utm_")).map(|p| p.url.clone()).collect();
            let clean = b.history.get(&format!("{site}/story?id=7#end")).is_some() && tracked.is_empty();
            r.borrow_mut().check("an address loses its tracking, and so does the history", clean, &format!("{tracked:?} {:?}", b.tabs.active_tab().map(|t| t.url.clone())));
            let js = "document.body.innerHTML='<a id=l href=\"https://b.example/x?gclid=1&q=2\">x</a>';l.dispatchEvent(new PointerEvent('pointerdown',{bubbles:true}));location.search+' '+l.href";
            ask(b, id, r, js, |r, got| r.check("the page sees it clean, and its links are", got == "?id=7 https://b.example/x?q=2", &got));
        })),
        (0.3, Box::new(|b, r| {
            let url = format!("{}/embeds", r.borrow().site);
            actions::navigate(b, &url);
        })),
        (4.0, Box::new(|b, r| {
            let Some(id) = b.tabs.active else { return };
            let js = "[...document.querySelectorAll('iframe')].map((f)=>f.contentDocument?f.contentDocument.body.textContent.slice(0,12)||'nothing':'loaded').join('|')";
            ask(b, id, r, js, |r, got| r.check("a player waits to be pressed, and loads when it has been", got == "Load YouTube|loaded", &got));
        })),
        (0.5, Box::new(|_, r| finish(&r.borrow().report))),
    ];
    next(steps.into_iter(), Rc::new(RefCell::new(run)));
}

/// How many times longer the tests wait between steps: $VOLANT_TEST_PACE, for a slow (emulated) computer.
pub fn pace() -> f64 {
    std::env::var("VOLANT_TEST_PACE").ok().and_then(|p| p.parse().ok()).unwrap_or(1.0)
}

fn next(mut steps: std::vec::IntoIter<Step>, run: R) {
    let Some((secs, f)) = steps.next() else { return };
    after(secs * pace(), move || {
        let r = run.clone();
        with(move |b| f(b, &r));
        next(steps, run);
    });
}

fn finish(report: &str) {
    let text = format!("{report}{}\n", if report.contains("FAIL") { "FAIL" } else { "PASS" });
    eprint!("{text}");
    let dir = std::env::var("VOLANT_SMOKE_DIR").unwrap_or_else(|_| "/tmp/volant-smoke".into());
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(format!("{dir}/canard.txt"), text);
    quit();
}
