//! Putting tabs to sleep and waking them as they were, and keeping pages within
//! the memory limit. What to keep and who goes first is Canard's to say
//! (`canard::sleep`, `canard::budget`); this carries it out.

use crate::os::{actions, after, now, system, ui, web, with, Browser};
use super::pages::{self, News};
use super::places;
use canard::budget::{self, Candidate, JUST_LEFT_SECS};
use canard::sleep::{ready_js, Said, ASK_JS, PICTURE_SECS};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;
use volant_core::tabs::{Kept, TabId};

/// A tab that couldn't sleep isn't asked again for this long, unless it's had its time.
const ASK_AGAIN_SECS: u64 = 90;

#[derive(Default)]
pub struct State {
    /// Tabs that were asked to sleep lately, and when.
    asked: HashMap<TabId, u64>,
    /// The tab whose picture is standing in for it.
    covered: Option<TabId>,
    looking: bool,
    /// What pages took together when last measured, in bytes.
    pub used: u64,
}

// ---------------------------------------------------------------- to sleep

/// Puts tabs to sleep that have sat in the background past the time limit.
pub fn idle(b: &mut Browser) {
    let mins = b.settings.suspend_minutes as u64;
    for id in b.tabs.sleepy(now(), mins * 60) {
        put(b, id);
    }
}

/// Puts a tab to sleep, unless it's busy (playing, or holding something that
/// couldn't be brought back).
pub fn put(b: &mut Browser, id: TabId) {
    b.sleep.asked.insert(id, now());
    let Some(w) = b.webs.get(&id) else {
        if let Some(t) = b.tabs.get_mut(id) {
            t.asleep = true;
        }
        return;
    };
    if b.tabs.active == Some(id) || web::is_loading(w) || web::is_capturing(w) {
        return;
    }
    // Nothing is kept of what's private.
    if b.tabs.get(id).is_some_and(|t| places::at(&t.url).is_some()) {
        return close_eyes(b, id, Said::default(), None);
    }
    web::ask_beside(w, ASK_JS, move |answer| {
        // No answer: a page without scripts, or a picture or PDF by itself.
        let said = answer.and_then(|a| Said::read(&a)).unwrap_or_default();
        with(move |b| {
            if said.busy || b.tabs.active == Some(id) {
                return;
            }
            // With a picture if there's one soon, without if there isn't.
            let said = Rc::new(Cell::new(Some(said)));
            let late = said.clone();
            let go = move |said: Rc<Cell<Option<Said>>>, picture| {
                if let Some(said) = said.take() {
                    with(move |b| close_eyes(b, id, said, picture));
                }
            };
            web::picture(b, id, move |picture| go(said, picture));
            after(2.0, move || go(late, None));
        });
    });
}

fn close_eyes(b: &mut Browser, id: TabId, said: Said, picture: Option<web::Picture>) {
    // Things may have moved on while it was being asked.
    if b.tabs.active == Some(id) || b.tabs.get(id).is_none() || b.webs.get(&id).is_none_or(web::is_loading) {
        return;
    }
    let mut kept = keep(b, id);
    (kept.scroll, kept.origin, kept.storage) = (said.scroll, said.origin, said.storage);
    if let Some(p) = picture {
        (kept.picture, kept.size) = (p.jpeg, p.size);
    }
    web::release(b, id);
    b.tabs.slept(id, kept);
    b.sleep.asked.remove(&id);
    ui::update_row(b, id);
}

/// What the engine remembers of a tab that's awake.
fn keep(b: &Browser, id: TabId) -> Kept {
    let url = b.tabs.get(id).map(|t| t.url.clone()).unwrap_or_default();
    Kept { state: b.webs.get(&id).map(web::state).unwrap_or_default(), url, ..Kept::default() }
}

/// Before a tab closes: keeps its pages, so reopening it brings them back.
pub fn closing(b: &mut Browser, id: TabId) {
    b.sleep.asked.remove(&id);
    if b.webs.contains_key(&id) {
        let kept = keep(b, id);
        if let Some(t) = b.tabs.get_mut(id).filter(|_| !kept.state.is_empty()) {
            t.kept = Some(Box::new(kept));
        }
    }
}

/// Opens another tab like this one, with the same pages behind it.
pub fn duplicate(b: &mut Browser, id: TabId) {
    let Some(url) = b.tabs.get(id).map(|t| t.url.clone()) else { return };
    let kept = if b.webs.contains_key(&id) {
        keep(b, id)
    } else {
        b.tabs.get(id).and_then(|t| t.kept.as_deref().cloned()).unwrap_or_default()
    };
    let copy = b.tabs.open(&url, "", false, true, now());
    if !kept.state.is_empty() {
        b.tabs.slept(copy, kept);
    }
    actions::select(b, copy);
}

// ---------------------------------------------------------------- waking

/// Gives a sleeping tab its view back. Returns what to cover it with until
/// its page is there.
pub fn wake(b: &mut Browser, id: TabId) -> Option<Kept> {
    let t = b.tabs.get_mut(id)?;
    t.asleep = false;
    let (url, kept) = (t.url.clone(), t.kept.take());
    web::create(b, id, None);
    let Some(kept) = kept.filter(|k| !k.state.is_empty()) else {
        web::load(b, id, &url);
        return None;
    };
    // Sent somewhere else while it slept: that, after the pages it had.
    let same = kept.url == url;
    web::wake(b, id, &kept, (!same).then_some(url.as_str()));
    (same && !kept.picture.is_empty()).then_some(*kept)
}

/// Shows a waking tab's picture over it, until the page looks like it again.
pub fn cover(b: &mut Browser, id: TabId, kept: &Kept) {
    if ui::cover(b, kept) {
        b.sleep.covered = Some(id);
        watch(id, kept.scroll, Instant::now());
    }
}

fn watch(id: TabId, scroll: u32, since: Instant) {
    after(0.06, move || {
        with(move |b| {
            if b.sleep.covered != Some(id) {
                return;
            }
            if since.elapsed().as_secs_f64() > PICTURE_SECS {
                return uncover(b);
            }
            let Some(w) = b.webs.get(&id) else { return uncover(b) };
            web::ask_beside(w, &ready_js(scroll), move |ready| {
                if ready.as_deref() == Some("true") {
                    // It's been painted for the page; one more frame, and it's on the screen.
                    after(0.034, move || with(move |b| if b.sleep.covered == Some(id) { uncover(b) }));
                }
            });
            // (An answer that never comes doesn't stop the clock.)
            watch(id, scroll, since);
        })
    });
}

/// Takes the picture away: the page is ready, or is wanted now.
pub fn uncover(b: &mut Browser) {
    if b.sleep.covered.take().is_some() {
        ui::uncover(b);
    }
}

pub fn is_covered(b: &Browser) -> bool {
    b.sleep.covered.is_some()
}

/// The tab in front changed.
pub fn front_changed(b: &mut Browser) {
    if b.sleep.covered.is_some() && b.sleep.covered != b.tabs.active {
        uncover(b);
    }
}

// ---------------------------------------------------------------- the memory limit

pub fn limit(b: &Browser) -> Option<u64> {
    budget::limit(b.settings.memory_limit, system::ram())
}

/// Something may have grown (a page loaded): looks at how much memory pages
/// take, once things have settled.
pub fn look_soon(b: &mut Browser) {
    look_in(b, 3.0);
}

fn look_in(b: &mut Browser, secs: f64) {
    if limit(b).is_some() && !std::mem::replace(&mut b.sleep.looking, true) {
        after(secs, || with(look));
    }
}

/// Measures, tells Settings, and puts tabs to sleep if pages are over the limit.
pub fn look(b: &mut Browser) {
    b.sleep.looking = false;
    system::measure(b, |b, used, sizes| {
        b.sleep.used = used;
        tell(b);
        let Some(limit) = limit(b) else { return };
        let t = now();
        let candidates: Vec<Candidate> = b
            .tabs
            .list
            .iter()
            .filter(|x| Some(x.id) != b.tabs.active && b.webs.get(&x.id).is_some_and(|w| !web::is_loading(w)))
            .filter(|x| b.sleep.asked.get(&x.id).is_none_or(|at| t.saturating_sub(*at) >= ASK_AGAIN_SECS))
            .map(|x| Candidate { id: x.id, idle: t.saturating_sub(x.last_active), pinned: x.pinned, bytes: sizes.get(&x.id).copied() })
            .collect();
        let go = budget::to_sleep(used, limit, &candidates);
        for &id in &go {
            put(b, id);
        }
        if !go.is_empty() {
            look_soon(b);
        } else if used > limit && candidates.iter().any(|c| c.idle < JUST_LEFT_SECS) {
            // Over it, and the rest were only just left: again once they weren't.
            look_in(b, JUST_LEFT_SECS as f64);
        }
    });
}

/// Tells the Settings page how things stand.
fn tell(b: &Browser) {
    let asleep = b.tabs.list.iter().filter(|t| !b.webs.contains_key(&t.id)).count();
    let mb = |x: u64| x >> 20;
    pages::tell(b, News::Memory { used: mb(b.sleep.used), limit: limit(b).map_or(0, mb), tabs: b.tabs.len(), asleep });
}
