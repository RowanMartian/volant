//! Passwords. They're kept in the system's own store (`os::vault`), noticed and
//! filled in by Canard (`canard::logins`); this asks the person in between.
//! Nothing's saved without asking, or filled in without being asked to.

use super::{instant, pages};
use crate::os::{after, command, on_main, system, ui, vault, web, with, Browser};
use canard::logins::{self, Login, Said};
use std::collections::HashMap;
use volant_core::json;
use volant_core::tabs::{TabId, PRIVATE};

#[derive(Default)]
pub struct State {
    /// The accounts in the store, once they've been needed. (Not the passwords.)
    known: Option<Vec<Login>>,
    /// Tabs with a sign-in form, and the site it's for.
    forms: HashMap<TabId, String>,
    /// What was entered in a tab, until it's known whether it worked.
    sent: HashMap<TabId, (Login, String)>,
    /// The self-test's answer to every offer: yes.
    pub yes: bool,
    /// What was filled in, so it's not asked about again.
    filled: HashMap<TabId, (Login, String)>,
}

/// Runs `job` with the store on a thread (it may ask the person to unlock it),
/// then hands what it gave back.
fn at_the_store<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&mut Browser, T) + Send + 'static) {
    std::thread::spawn(move || {
        let got = job();
        on_main(move || with(move |b| then(b, got)));
    });
}

fn load(b: &mut Browser) {
    let _ = b;
    at_the_store(vault::list, |b, all| {
        let (mut all, error) = match all {
            Ok(all) => (all, String::new()),
            Err(e) => (Vec::new(), e),
        };
        all.sort();
        all.dedup();
        b.logins.known = Some(all);
        ui::update_chrome(b);
        tell(b, &error);
    });
}

/// Tells the Passwords page what there is.
fn tell(b: &Browser, note: &str) {
    let all = b.logins.known.iter().flatten().map(|l| json::array([json::string(&l.site), json::string(&l.name)]));
    pages::notify(b, &format!("window.volantLogins && volantLogins({}, {})", json::array(all), json::string(note)));
}

/// A page's sign-in form has something to say.
pub fn said(b: &mut Browser, id: TabId, text: &str) {
    if instant::is_spare(b, id) || b.tabs.get(id).is_none() {
        return;
    }
    match Said::read(text) {
        Some(Said::Form(site)) => {
            b.logins.forms.insert(id, site);
            if b.logins.known.is_none() {
                load(b);
            }
            ui::update_chrome(b);
        }
        Some(Said::None) => gone(b, id),
        Some(Said::Sent(login, secret)) => {
            let private = b.tabs.get(id).is_some_and(|t| t.space == PRIVATE);
            let same = b.logins.filled.get(&id).is_some_and(|f| f.0 == login && f.1 == secret);
            if private || same || !b.settings.passwords || b.settings.passwords_never.contains(&login.site) {
                return;
            }
            if b.logins.sent.insert(id, (login, secret)).is_none() {
                see(id, 0);
            }
        }
        None => {}
    }
}

/// The page went, or its form did: what was filled in there needn't be known.
pub fn gone(b: &mut Browser, id: TabId) {
    b.logins.filled.remove(&id);
    if b.logins.forms.remove(&id).is_some() {
        ui::update_chrome(b);
    }
}

/// Offers to save what was entered once the page has stopped asking for it.
fn see(id: TabId, tries: u32) {
    after(2.0, move || {
        with(move |b| {
            let Some(w) = b.webs.get(&id) else {
                b.logins.sent.remove(&id);
                return;
            };
            if web::is_loading(w) && tries < 4 {
                return see(id, tries + 1);
            }
            web::ask_beside(w, logins::STILL_ASKING_JS, move |asking| {
                with(move |b| {
                    if asking.as_deref() == Some("true") {
                        if tries < 4 {
                            return see(id, tries + 1);
                        }
                        // It was wrong, or something else is.
                        b.logins.sent.remove(&id);
                        return;
                    }
                    if let Some((login, secret)) = b.logins.sent.remove(&id) {
                        compare(login, secret);
                    }
                })
            });
        })
    });
}

fn compare(login: Login, secret: String) {
    at_the_store(
        move || {
            let had = vault::list().ok().filter(|all| all.contains(&login)).map(|_| vault::get(&login));
            (login, secret, had)
        },
        |b, (login, secret, had)| match had {
            None => offer(b, login, secret, false),
            Some(Ok(old)) if old != secret => offer(b, login, secret, true),
            Some(_) => {}
        },
    );
}

fn offer(b: &mut Browser, login: Login, secret: String, new: bool) {
    if b.logins.yes {
        return at_the_store(move || vault::put(&login, &secret), |b, _| load(b));
    }
    let who = if login.name.is_empty() { String::new() } else { format!(" for {}", login.name) };
    let (text, save) = if new { (format!("Update the password{who} on {}?", login.site), "Update") } else { (format!("Save the password{who} on {}?", login.site), "Save") };
    ui::question(b, &text, &["Never Here", "Not Now", save], move |b, answer| match answer {
        0 => {
            b.settings.passwords_never.push(login.site);
            b.settings.save(&b.paths.settings);
        }
        2 => at_the_store(move || vault::put(&login, &secret), |b, done| {
            load(b);
            if let Err(e) = done {
                ui::question(b, &format!("The password wasn’t saved: {e}"), &["OK"], |_, _| {});
            }
        }),
        _ => {}
    });
}

// ---------------------------------------------------------------- filling in

/// The accounts for the form in front: what the key button offers.
pub fn choices(b: &Browser) -> Vec<Login> {
    let site = b.tabs.active.and_then(|id| b.logins.forms.get(&id)).filter(|_| b.settings.passwords);
    // The page may have moved on since it spoke.
    let site = site.filter(|s| b.tabs.active_tab().and_then(|t| logins::site(&t.url)).as_ref() == Some(s));
    b.logins.known.iter().flatten().filter(|l| Some(&l.site) == site).cloned().collect()
}

pub fn words(l: &Login) -> String {
    if l.name.is_empty() { "Password only".into() } else { l.name.clone() }
}

/// Fills in one of [`choices`]: the person pressed its name.
pub fn fill(b: &mut Browser, i: usize) {
    let (Some(login), Some(id)) = (choices(b).into_iter().nth(i), b.tabs.active) else { return };
    command::close(b);
    at_the_store(move || (vault::get(&login), login), move |b, (secret, login)| {
        let Ok(secret) = secret else { return };
        let Some(w) = b.webs.get(&id).filter(|_| b.tabs.active == Some(id)) else { return };
        // Still that site: and the script looks again, where it can't have changed.
        let url = web::uri(w);
        let Some(origin) = logins::origin(&url).filter(|_| logins::site(&url).as_ref() == Some(&login.site)) else { return };
        let js = logins::fill_js(origin, &login.name, &secret);
        web::ask_beside(w, &js, |_| {});
        b.logins.filled.insert(id, (login, secret));
    });
}

// ---------------------------------------------------------------- the Passwords page

/// A message from the Passwords page.
pub fn handle(b: &mut Browser, cmd: &str, value: &str) {
    let login = || value.split_once('\t').map(|(site, name)| Login { site: site.into(), name: name.into() });
    match cmd {
        "loginList" => load(b),
        "loginCopy" => {
            let Some(l) = login() else { return };
            at_the_store(move || vault::get(&l), |b, got| match got {
                Ok(secret) => {
                    system::copy_text(b, &secret);
                    tell(b, "Password copied.");
                }
                Err(e) => tell(b, &e),
            });
        }
        "loginRemove" => {
            let Some(l) = login() else { return };
            at_the_store(move || vault::remove(&l), |b, _| load(b));
        }
        "loginImport" => {
            let all = logins::from_csv(value);
            at_the_store(
                move || {
                    let n = all.len();
                    match all.iter().try_for_each(|(l, secret)| vault::put(l, secret)) {
                        _ if n == 0 => "There are no passwords in that file.".to_string(),
                        Ok(()) => format!("{n} passwords imported. The file still has them: delete it now."),
                        Err(e) => format!("The passwords weren’t all imported: {e}"),
                    }
                },
                |b, note| {
                    load(b);
                    after(0.4, move || with(move |b| tell(b, &note)));
                },
            );
        }
        _ => {}
    }
}
