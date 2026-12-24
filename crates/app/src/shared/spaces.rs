//! Spaces: sets of tabs with sign-ins and site data of their own. And private
//! tabs, which are a space that keeps nothing: no history, no session, and its
//! cookies and data are gone with its last tab.

use super::pages::{tell, News};
use crate::os::{actions, command, ui, web, Browser};
use volant_core::store::MAX_SPACES;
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

pub fn is_private(b: &Browser, id: TabId) -> bool {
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

/// One of the places the switcher above the tabs goes to.
pub struct Place {
    pub id: SpaceId,
    pub name: String,
    /// It's private, and has tabs open.
    pub open: bool,
}

pub const PRIVATE_NAME: &str = "Private";

/// Every space, in order, and then the private one.
pub fn places(b: &Browser) -> Vec<Place> {
    let open = b.tabs.list.iter().any(|t| t.space == PRIVATE);
    let all = b.spaces.list.iter().map(|s| Place { id: s.id, name: s.name.clone(), open: false });
    all.chain([Place { id: PRIVATE, name: PRIVATE_NAME.into(), open }]).collect()
}

/// Whether there can be another.
pub fn can_add(b: &Browser) -> bool {
    web::has_spaces() && b.spaces.list.len() < MAX_SPACES
}

/// What a place's button says when pointed at.
pub fn hint(p: &Place) -> String {
    if p.id == PRIVATE { "Private tabs keep nothing once they're closed".into() } else { format!("{}: tabs and sign-ins of its own", p.name) }
}

/// Whether `to` is to the right of `from` in the switcher.
pub fn is_after(b: &Browser, to: SpaceId, from: SpaceId) -> bool {
    let at = |id| b.spaces.list.iter().position(|s| s.id == id).unwrap_or(usize::MAX);
    at(to) > at(from)
}

/// Goes to the next one that way, if there is one.
pub fn step(b: &mut Browser, by: isize) {
    let all = places(b);
    let at = all.iter().position(|p| p.id == b.tabs.space()).unwrap_or(0);
    if let Some(p) = at.checked_add_signed(by).and_then(|i| all.get(i)) {
        go(b, p.id);
    }
}

/// How wide each place's button is in `room`, and whether its whole name goes
/// on it. `names`: how wide they'd like to be. Everyone's name if they fit,
/// else that of the one in front, and the others make do with `least`.
pub fn fit(names: &[f64], front: usize, room: f64, least: f64) -> Vec<(f64, bool)> {
    let spare = room - names.iter().sum::<f64>();
    if spare >= 0.0 {
        return names.iter().map(|w| (w + spare / names.len() as f64, true)).collect();
    }
    let others = (names.len() - 1) as f64;
    let mine = names[front].min(room - least * others).max(least);
    let each = (room - mine) / others;
    (0..names.len()).map(|i| if i == front { (mine, true) } else { (each, names[i] <= each) }).collect()
}

/// What stands for a name there's no room for.
pub fn initial(name: &str) -> String {
    name.chars().find(|c| c.is_alphanumeric()).map_or("•".into(), |c| c.to_uppercase().to_string())
}

/// Closes every private tab, which goes back to the space before.
pub fn close_private(b: &mut Browser) {
    close_all(b, PRIVATE);
}

/// A tab of one space goes to another. It starts over there, with that one's sign-ins.
pub fn send(b: &mut Browser, id: TabId, to: SpaceId) {
    let Some((url, title)) = b.tabs.get(id).filter(|t| t.space != to).map(|t| (t.url.clone(), t.title.clone())) else { return };
    let (front, here) = (b.tabs.active == Some(id), b.tabs.space());
    b.tabs.enter(to);
    let new = b.tabs.open(&url, &title, false, false, crate::os::now());
    b.tabs.enter(here);
    if let Some(t) = b.tabs.get_mut(new) {
        t.asleep = true;
    }
    if front {
        actions::select(b, new);
    }
    actions::close_tab(b, id);
}

/// The other places a tab can go, for its menu.
pub fn elsewhere(b: &Browser, id: TabId) -> Vec<(SpaceId, String)> {
    let here = b.tabs.get(id).map(|t| t.space);
    places(b).into_iter().filter(|p| Some(p.id) != here).map(|p| (p.id, format!("Move to {}", p.name))).collect()
}

// ---------------------------------------------------------------- editing them

fn changed(b: &mut Browser) {
    b.spaces.save(&b.paths.spaces);
    tell(b, News::Spaces);
    ui::update_chrome(b);
}

pub fn add(b: &mut Browser, name: &str) {
    if web::has_spaces() && b.spaces.add(name, crate::os::now()).is_some() {
        changed(b);
    }
}

/// Makes a space and goes there.
pub fn make(b: &mut Browser, name: &str) {
    let before = b.spaces.list.len();
    add(b, name);
    if let Some(id) = b.spaces.list.get(before).map(|s| s.id) {
        go(b, id);
    }
}

pub fn rename(b: &mut Browser, id: SpaceId, name: &str) {
    b.spaces.rename(id, name);
    changed(b);
}

/// Asks first.
pub fn ask_remove(b: &mut Browser, id: SpaceId) {
    let Some(s) = b.spaces.get(id).filter(|_| id != 0) else { return };
    let text = format!("Delete “{}”? Its tabs close, and its sign-ins and site data are deleted.", s.name);
    ui::question(b, &text, &["Delete", "Cancel"], move |b, i| {
        if i == 0 {
            remove(b, id);
        }
    });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_fit_or_give_way() {
        let whole = |all: &[(f64, bool)]| (all.iter().map(|a| a.0).sum::<f64>() - 200.0).abs() < 1e-9;
        // Room for all: shared out.
        let two = fit(&[70.0, 60.0], 0, 200.0, 20.0);
        assert!(whole(&two) && two.iter().all(|t| t.1) && two[0].0 == 105.0);
        // Not for all: the one in front says its name.
        let four = fit(&[70.0, 60.0, 90.0, 60.0], 2, 200.0, 20.0);
        assert!(whole(&four) && four[2] == (90.0, true) && !four[0].1);
        // As many as there can be, with a long name in front.
        let nine = fit(&[150.0; 9], 4, 200.0, 20.0);
        assert!(whole(&nine) && nine[4] == (40.0, true) && nine[0] == (20.0, false));
        assert_eq!(fit(&[150.0], 0, 100.0, 20.0), [(100.0, true)]);
        assert_eq!((initial("work"), initial("🎈 fun"), initial("—")), ("W".into(), "F".into(), "•".into()));
    }
}
