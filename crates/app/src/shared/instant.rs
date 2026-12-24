//! Loads the page you're all but certain to open while you're still typing its
//! address, in a view that isn't a tab yet. Return turns it into one. Which
//! pages, and when not to, is Canard's to say (`canard::instant`).

use crate::os::{actions, after, now, ui, web, with, Browser};
use canard::instant::{Judge, KEEP_SECS};
use canard::sleep::{Said, ASK_JS};
use volant_core::omnibox;
use volant_core::tabs::TabId;

/// A page made ahead.
struct Spare {
    /// The number its view goes by.
    id: TabId,
    /// The address it was asked for.
    asked: String,
    /// The tab it's for, whose earlier pages it carries on from.
    over: Option<TabId>,
}

#[derive(Default)]
pub struct State {
    spare: Option<Spare>,
    /// The address being asked about, so it's asked once.
    wanted: String,
    judge: Judge,
}

/// Whether `id` is a page made ahead, not a tab. It makes no sound, opens
/// nothing, asks for nothing and leaves no history.
pub fn is_spare(b: &Browser, id: TabId) -> bool {
    b.instant.spare.as_ref().is_some_and(|s| s.id == id)
}

/// The address field says `shown`, of which `typed` was typed.
pub fn consider(b: &mut Browser, typed: &str, shown: &str) {
    let url = omnibox::resolve(shown, &b.settings.engine);
    let same = |a: &str, b: &str| omnibox::display(a).trim_end_matches('/') == omnibox::display(b).trim_end_matches('/');
    let on = b.settings.canard && b.settings.instant && !b.tabs.is_private() && super::sleep::limit(b).is_none_or(|most| b.sleep.used < most);
    let sure = on && b.history.sure(typed, now()).is_some_and(|p| same(&p.url, &url)) && b.instant.judge.may(&url);
    if !sure {
        b.instant.wanted.clear();
        return let_go(b, false);
    }
    if b.instant.wanted == url {
        return;
    }
    let_go(b, false);
    b.instant.wanted = url.clone();
    let Some((over, here)) = b.tabs.active_tab().map(|t| (t.id, t.url.clone())) else { return };
    // The same site as now: it may count on what this tab holds for it.
    if omnibox::host(&here) == omnibox::host(&url) {
        return;
    }
    let Some(w) = b.webs.get(&over).filter(|w| !web::is_loading(w)) else { return };
    // Leaving a page that's busy goes the usual way, so it can object.
    web::ask_beside(w, ASK_JS, move |answer| {
        let busy = answer.and_then(|a| Said::read(&a)).is_some_and(|s| s.busy);
        with(move |b| {
            if busy || b.instant.wanted != url || b.instant.spare.is_some() || b.tabs.active != Some(over) {
                return;
            }
            let id = b.tabs.reserve();
            let state = b.webs.get(&over).map(web::state).unwrap_or_default();
            b.instant.spare = Some(Spare { id, asked: url.clone(), over: Some(over) });
            web::open_behind(b, id, &url, &state);
            after(KEEP_SECS, move || with(move |b| if is_spare(b, id) { let_go(b, true) }));
        });
    });
}

/// The view `id` hit something only a real tab should deal with (an error, a
/// question, a download): it's dropped, and the page loads the usual way.
/// Returns whether it was a page made ahead.
pub fn spoil(b: &mut Browser, id: TabId) -> bool {
    let spare = is_spare(b, id);
    if spare {
        // Not now: this can be running inside one of its own calls.
        crate::os::later(move || with(move |b| if is_spare(b, id) { let_go(b, false) }));
    }
    spare
}

/// Drops the page made ahead, if there is one. `wrong`: it was a wrong guess.
pub fn let_go(b: &mut Browser, wrong: bool) {
    if let Some(s) = b.instant.spare.take() {
        b.instant.judge.went(&s.asked, !wrong);
        web::release(b, s.id);
    }
}

/// The address field closed. If nothing took the page made ahead, it was wrong.
pub fn field_closed(b: &mut Browser) {
    b.instant.wanted.clear();
    let id = b.instant.spare.as_ref().map(|s| s.id);
    if let Some(id) = id {
        crate::os::later(move || with(move |b| if is_spare(b, id) { let_go(b, true) }));
    }
}

/// Puts the page made ahead for `url` in the tab in front, if there is one.
pub fn take(b: &mut Browser, url: &str) -> bool {
    let active = b.tabs.active;
    if !b.instant.spare.as_ref().is_some_and(|s| s.asked == url && s.over == active) {
        return false;
    }
    let (Some(spare), Some(tab)) = (b.instant.spare.take(), active) else { return false };
    b.instant.judge.went(url, true);
    b.instant.wanted.clear();
    let Some(w) = b.webs.get(&spare.id) else { return false };
    let (at, title) = (web::uri(w), web::title(w));
    web::release(b, tab);
    b.tabs.renumber(tab, spare.id);
    if let Some(t) = b.tabs.get_mut(spare.id) {
        t.url = if at.starts_with("http") { at.clone() } else { url.to_string() };
        t.title = title;
        t.kept = None;
    }
    web::shown(b, spare.id);
    actions::select(b, spare.id);
    ui::update_chrome(b);
    crate::os::mark_dirty(b);
    true
}
