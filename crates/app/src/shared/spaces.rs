//! Spaces: sets of tabs with sign-ins and site data of their own. And private
//! tabs, which are a space that keeps nothing: no history, no session, and its
//! cookies and data are gone with its last tab.

use super::pages;
use crate::os::{actions, command, ui, web, Browser};
use volant_core::json;
use volant_core::tabs::{SpaceId, TabId, PRIVATE};

/// Goes to a space, to the tab last in front there.
pub fn go(b: &mut Browser, space: SpaceId) {
    if b.tabs.space() == space {
        return;
    }
    command::close(b);
    match b.tabs.front_of(space) {
        Some(id) => actions::select(b, id),
        None => {
            b.tabs.enter(space);
            actions::open_tab(b, actions::NEWTAB, true);
        }
    }
}

/// Opens a private tab.
pub fn private(b: &mut Browser) {
    if b.tabs.is_private() {
        return actions::new_tab(b);
    }
    command::close(b);
    b.tabs.enter(PRIVATE);
    actions::open_tab(b, actions::NEWTAB, true);
}

/// A tab was closed. If it was the last private one, all they had goes too.
pub fn closed(b: &mut Browser) {
    if !b.tabs.list.iter().any(|t| t.space == PRIVATE) {
        web::forget_private(b);
    }
}

fn close_all(b: &mut Browser, space: SpaceId) {
    let front = b.tabs.active;
    let mut ids: Vec<TabId> = b.tabs.list.iter().filter(|t| t.space == space).map(|t| t.id).collect();
    // The one in front last, so the others aren't woken on the way.
    ids.sort_by_key(|id| Some(*id) == front);
    for id in ids {
        actions::close_tab(b, id);
    }
}

fn is_private(b: &Browser, id: TabId) -> bool {
    b.tabs.get(id).is_some_and(|t| t.space == PRIVATE)
}

/// A tab went to a page: that's history, unless it's private.
pub fn visited(b: &mut Browser, id: TabId, url: &str, title: &str) {
    if !is_private(b, id) {
        b.history.visit(url, title, crate::os::now());
    }
}

pub fn titled(b: &mut Browser, id: TabId, url: &str, title: &str) {
    if !is_private(b, id) {
        b.history.set_title(url, title);
    }
}

// ---------------------------------------------------------------- the switcher

/// The name beside New Tab, once there's more than one space to be in.
pub fn label(b: &Browser) -> Option<String> {
    if b.tabs.is_private() {
        return Some("Private".into());
    }
    b.spaces.get(b.tabs.space()).filter(|_| b.spaces.list.len() > 1).map(|s| s.name.clone())
}

const NEW_PRIVATE: u64 = 100;
const CLOSE_PRIVATE: u64 = 101;
const EDIT: u64 = 102;

/// The switcher's menu: words, and what to give to [`chosen`].
pub fn menu(b: &Browser) -> Vec<(String, u64)> {
    let mut items = Vec::new();
    if b.spaces.list.len() > 1 || b.tabs.is_private() {
        for (i, s) in b.spaces.list.iter().enumerate() {
            items.push((if s.id == b.tabs.space() { format!("{}  ✓", s.name) } else { s.name.clone() }, i as u64));
        }
    }
    items.push(("New Private Tab".into(), NEW_PRIVATE));
    if b.tabs.list.iter().any(|t| t.space == PRIVATE) {
        items.push(("Close Private Tabs".into(), CLOSE_PRIVATE));
    }
    if web::has_spaces() {
        items.push(("Edit Spaces…".into(), EDIT));
    }
    items
}

pub fn chosen(b: &mut Browser, n: u64) {
    match n {
        NEW_PRIVATE => private(b),
        CLOSE_PRIVATE => close_all(b, PRIVATE),
        EDIT => actions::open_or_switch(b, "volant://settings#spaces"),
        i => {
            if let Some(id) = b.spaces.list.get(i as usize).map(|s| s.id) {
                go(b, id);
            }
        }
    }
}

// ---------------------------------------------------------------- editing them

pub fn json(b: &Browser) -> String {
    json::array(b.spaces.list.iter().map(|s| json::array([s.id.to_string(), json::string(&s.name)])))
}

fn changed(b: &mut Browser) {
    b.spaces.save(&b.paths.spaces);
    pages::notify(b, &format!("window.volantSpaces && volantSpaces({})", json(b)));
    ui::update_chrome(b);
}

pub fn add(b: &mut Browser, name: &str) {
    if web::has_spaces() && b.spaces.add(name, crate::os::now()).is_some() {
        changed(b);
    }
}

pub fn rename(b: &mut Browser, id: SpaceId, name: &str) {
    b.spaces.rename(id, name);
    changed(b);
}

/// Deletes a space: its tabs, its sign-ins and its sites' data.
pub fn remove(b: &mut Browser, id: SpaceId) {
    if id == 0 || b.spaces.get(id).is_none() {
        return;
    }
    if b.tabs.space() == id {
        go(b, 0);
    }
    close_all(b, id);
    b.tabs.forget_closed(id);
    b.spaces.remove(id);
    changed(b);
    web::delete_space(b, id);
}

/// Deletes what's left of spaces that were removed, if Volant ended before it was gone.
pub fn tidy(b: &mut Browser) {
    for id in b.spaces.gone.clone() {
        web::delete_space(b, id);
    }
}

/// A removed space's data is gone.
pub fn deleted(b: &mut Browser, id: SpaceId) {
    b.spaces.gone.retain(|g| *g != id);
    b.spaces.save(&b.paths.spaces);
}
