//! The tab strip as data: order, pinning, selection, closed-tab memory and
//! which tabs have been idle long enough to sleep. The app mirrors this
//! with web views; keeping the rules here makes them testable anywhere.

use crate::store::{SavedTab, Session, Spaces};

pub type TabId = u64;

/// Which sign-ins and site data a tab uses: 0 is the first space, others are
/// made in Settings (see [`crate::store::Spaces`]).
pub type SpaceId = u32;

/// The space whose tabs leave nothing behind.
pub const PRIVATE: SpaceId = SpaceId::MAX;

/// What a tab was like when its web view was let go, to bring it back as it was.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Kept {
    /// The engine's own record of it: the pages behind and ahead of it, how far
    /// each was scrolled and what was typed into it (never passwords).
    pub state: Vec<u8>,
    /// The page it was on.
    pub url: String,
    /// How far down it was scrolled.
    pub scroll: u32,
    /// The page's session storage (which goes with the view), and whose it is.
    pub storage: String,
    pub origin: String,
    /// What it looked like (a JPEG), and how big it was then.
    pub picture: Vec<u8>,
    pub size: (u32, u32),
}

impl std::fmt::Debug for Kept {
    /// Not what's in it: that's the person's.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Kept({} + {} + {} bytes)", self.state.len(), self.storage.len(), self.picture.len())
    }
}

/// Sleeping tabs that keep their picture. The rest just wait for their page.
pub const PICTURES: usize = 24;

#[derive(Clone, Debug)]
pub struct Tab {
    pub id: TabId,
    pub url: String,
    pub title: String,
    pub pinned: bool,
    pub space: SpaceId,
    /// When this tab was last in front (seconds).
    pub last_active: u64,
    /// Asleep: its web view has been released, and comes back when it's selected.
    pub asleep: bool,
    /// What to bring back then.
    pub kept: Option<Box<Kept>>,
}

#[derive(Default)]
pub struct Tabs {
    pub list: Vec<Tab>,
    pub active: Option<TabId>,
    closed: Vec<(SavedTab, usize, Option<Box<Kept>>)>,
    next_id: TabId,
    /// Background tabs opened in a row from the same tab, so the next one goes after them.
    run: Option<(TabId, usize)>,
    /// The space in front: new tabs belong to it, and only its tabs are listed.
    space: SpaceId,
    /// The last one that wasn't private, to come back to.
    before: SpaceId,
    /// The tab last in front in each space.
    fronts: Vec<(SpaceId, TabId)>,
}

impl Tabs {
    pub fn new() -> Self {
        Self { next_id: 1, ..Default::default() }
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn index(&self, id: TabId) -> Option<usize> {
        self.list.iter().position(|t| t.id == id)
    }

    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.list.iter().find(|t| t.id == id)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.list.iter_mut().find(|t| t.id == id)
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        self.active.and_then(|id| self.get(id))
    }

    pub fn space(&self) -> SpaceId {
        self.space
    }

    pub fn is_private(&self) -> bool {
        self.space == PRIVATE
    }

    /// The tabs of the space in front, in order.
    pub fn here(&self) -> impl DoubleEndedIterator<Item = &Tab> {
        self.list.iter().filter(|t| t.space == self.space)
    }

    /// The tab here that shows `url`, whatever part of it (`#…`) either is at.
    pub fn showing(&self, url: &str) -> Option<TabId> {
        let page = |u: &str| u.split('#').next().unwrap_or_default().to_string();
        let tab = self.here().find(|t| page(&t.url) == page(url)).map(|t| t.id);
        tab
    }

    /// New tabs belong to `space` from now on.
    pub fn enter(&mut self, space: SpaceId) {
        self.space = space;
        if space != PRIVATE {
            self.before = space;
        }
    }

    /// Links from elsewhere aren't opened in private.
    pub fn leave_private(&mut self) {
        if self.is_private() {
            self.enter(self.before);
        }
    }

    /// The tab to show when going to `space`.
    pub fn front_of(&self, space: SpaceId) -> Option<TabId> {
        let mut tabs = self.list.iter().filter(|t| t.space == space);
        let last = self.fronts.iter().find(|f| f.0 == space).map(|f| f.1);
        tabs.clone().find(|t| Some(t.id) == last).or(tabs.next()).map(|t| t.id)
    }

    fn pinned_count(&self) -> usize {
        self.list.iter().filter(|t| t.pinned).count()
    }

    /// A number no tab has or will have, for a view that isn't one (yet).
    pub fn reserve(&mut self) -> TabId {
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        id
    }

    /// The tab `from` goes by the number `to` from now on.
    pub fn renumber(&mut self, from: TabId, to: TabId) {
        if let Some(t) = self.get_mut(from) {
            t.id = to;
        }
        if self.active == Some(from) {
            self.active = Some(to);
        }
        self.run = None;
    }

    /// Notes that a tab's view is gone, and what it was like.
    pub fn slept(&mut self, id: TabId, kept: Kept) {
        if let Some(t) = self.get_mut(id) {
            t.asleep = true;
            t.kept = Some(Box::new(kept));
        }
        let mut pictured: Vec<(u64, TabId)> = self.list.iter().filter(|t| t.kept.as_ref().is_some_and(|k| !k.picture.is_empty())).map(|t| (t.last_active, t.id)).collect();
        pictured.sort_unstable();
        for (_, id) in pictured.iter().rev().skip(PICTURES) {
            if let Some(k) = self.get_mut(*id).and_then(|t| t.kept.as_mut()) {
                k.picture = Vec::new();
            }
        }
    }

    /// Opens a tab. New tabs go right after the current one (or after the pinned tabs).
    pub fn open(&mut self, url: &str, title: &str, pinned: bool, next_to_active: bool, now: u64) -> TabId {
        let id = self.reserve();
        let tab = Tab { id, url: url.into(), title: title.into(), pinned, space: self.space, last_active: now, asleep: false, kept: None };
        let at = if pinned {
            self.pinned_count()
        } else if next_to_active {
            // Like Chrome and Safari: links opened one after another from the same
            // page line up in the order you opened them, right after that page.
            let after = match (self.active, self.run) {
                (Some(a), Some((opener, n))) if opener == a => n,
                _ => 0,
            };
            if let Some(a) = self.active {
                self.run = Some((a, after + 1));
            }
            self.active.and_then(|a| self.index(a)).map(|i| i + 1 + after).unwrap_or(self.list.len()).max(self.pinned_count())
        } else {
            self.list.len()
        };
        self.list.insert(at.min(self.list.len()), tab);
        id
    }

    pub fn select(&mut self, id: TabId, now: u64) -> bool {
        if self.active != Some(id) {
            self.run = None;
        }
        if let Some(t) = self.get_mut(id) {
            t.last_active = now;
            let space = t.space;
            self.active = Some(id);
            self.enter(space);
            self.fronts.retain(|f| f.0 != space);
            self.fronts.push((space, id));
            true
        } else {
            false
        }
    }

    /// Closes a tab and returns which tab should be in front next.
    pub fn close(&mut self, id: TabId) -> Option<TabId> {
        let i = self.index(id)?;
        let mut t = self.list.remove(i);
        if let Some(k) = t.kept.as_mut() {
            k.picture = Vec::new();
        }
        if t.space != PRIVATE {
            self.closed.push((SavedTab { url: t.url, title: t.title, pinned: t.pinned, space: t.space }, i, t.kept));
        }
        if self.closed.len() > 50 {
            self.closed.remove(0);
        }
        if self.active == Some(id) {
            // Like Safari: the tab to the right, else the one to the left.
            let here = |t: &&Tab| t.space == self.space;
            self.active = self.list[i..].iter().find(here).or_else(|| self.list[..i].iter().rev().find(here)).map(|t| t.id);
            if self.active.is_none() && self.is_private() {
                self.leave_private();
                self.active = self.front_of(self.space);
            }
        }
        self.active
    }

    /// The closed tabs there are to bring back, the newest first, each with its number for [`Tabs::reopen_at`].
    pub fn recently_closed(&self) -> Vec<(usize, &SavedTab)> {
        self.closed.iter().enumerate().rev().map(|(i, c)| (i, &c.0)).collect()
    }

    /// Forgets the closed tabs of a space that's gone.
    pub fn forget_closed(&mut self, space: SpaceId) {
        self.closed.retain(|c| c.0.space != space);
    }

    /// Brings back the most recently closed tab (⇧⌘T), asleep if there's
    /// something to wake it to.
    pub fn reopen(&mut self, now: u64) -> Option<TabId> {
        self.reopen_at(self.closed.len().checked_sub(1)?, now)
    }

    /// The same, for any of them.
    pub fn reopen_at(&mut self, i: usize, now: u64) -> Option<TabId> {
        if i >= self.closed.len() {
            return None;
        }
        let (s, at, kept) = self.closed.remove(i);
        self.enter(s.space);
        let id = self.open(&s.url, &s.title, s.pinned, false, now);
        let cur = self.index(id)?;
        let mut t = self.list.remove(cur);
        t.asleep = true;
        t.kept = kept;
        let at = at.min(self.list.len());
        self.list.insert(at, t);
        self.select(id, now);
        Some(id)
    }

    pub fn set_pinned(&mut self, id: TabId, pinned: bool) {
        let Some(i) = self.index(id) else { return };
        let mut t = self.list.remove(i);
        t.pinned = pinned;
        let at = self.pinned_count();
        self.list.insert(at, t);
    }

    /// Puts a tab in the `to`th place of its space, as far as it stays among its kind, pinned or not.
    pub fn shift(&mut self, id: TabId, to: usize) {
        let Some(from) = self.index(id) else { return };
        let (space, pinned) = (self.list[from].space, self.list[from].pinned);
        let all: Vec<TabId> = self.list.iter().filter(|t| t.space == space).map(|t| t.id).collect();
        let kin: Vec<usize> = (0..all.len()).filter(|&i| self.get(all[i]).is_some_and(|t| t.pinned == pinned)).collect();
        let to = to.clamp(kin[0], kin[kin.len() - 1]);
        let other = self.index(all[to]).unwrap_or(from);
        if other != from {
            // (Where the other one is now: before it, or after it.)
            let t = self.list.remove(from);
            self.list.insert(other, t);
            self.run = None;
        }
    }

    /// The tab `delta` steps away from the current one, wrapping around (⌃Tab).
    pub fn neighbor(&self, delta: isize) -> Option<TabId> {
        let ids: Vec<TabId> = self.here().map(|t| t.id).collect();
        let n = ids.len() as isize;
        if n == 0 {
            return None;
        }
        let i = ids.iter().position(|id| Some(*id) == self.active).unwrap_or(0) as isize;
        Some(ids[(i + delta).rem_euclid(n) as usize])
    }

    /// Tabs that have sat in the background longer than `idle_secs` and are still awake.
    pub fn sleepy(&self, now: u64, idle_secs: u64) -> Vec<TabId> {
        if idle_secs == 0 {
            return Vec::new();
        }
        self.list
            .iter()
            .filter(|t| Some(t.id) != self.active && !t.asleep && now.saturating_sub(t.last_active) >= idle_secs)
            .map(|t| t.id)
            .collect()
    }

    /// What to come back to next time: everything but private tabs.
    pub fn to_session(&self) -> Session {
        let front = if self.is_private() { self.front_of(self.before) } else { self.active };
        let kept = || self.list.iter().filter(|t| t.space != PRIVATE);
        Session {
            tabs: kept().map(|t| SavedTab { url: t.url.clone(), title: t.title.clone(), pinned: t.pinned, space: t.space }).collect(),
            active: kept().position(|t| Some(t.id) == front).unwrap_or(0),
        }
    }

    /// Opens a session's tabs, all asleep. Returns the one that was in front.
    /// Tabs of a space that isn't there any more go to the first one.
    pub fn restore(&mut self, s: &Session, spaces: &Spaces, now: u64) -> Option<TabId> {
        let mut ids = Vec::new();
        for t in &s.tabs {
            self.space = if spaces.get(t.space).is_some() { t.space } else { 0 };
            let id = self.open(&t.url, &t.title, t.pinned, false, now);
            self.get_mut(id).expect("just opened").asleep = true;
            ids.push(id);
        }
        self.space = 0;
        ids.get(s.active).or(ids.first()).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_is_put_somewhere_else() {
        let mut t = Tabs::new();
        let p = t.open("p", "", true, false, 0);
        let ids: Vec<TabId> = ["a", "b", "c"].iter().map(|u| t.open(u, "", false, false, 0)).collect();
        // Another space's tabs are between them in the list, and stay where they are.
        t.enter(5);
        let other = t.open("x", "", false, false, 0);
        t.enter(0);
        let d = t.open("d", "", false, false, 0);
        let here = |t: &Tabs| t.here().map(|t| t.url.clone()).collect::<String>();
        t.shift(ids[0], 3);
        assert_eq!(here(&t), "pbcad");
        t.shift(d, 1);
        assert_eq!(here(&t), "pdbca");
        t.shift(d, 0);
        assert_eq!(here(&t), "pdbca", "not among the pinned");
        t.shift(p, 4);
        assert_eq!(here(&t), "pdbca");
        t.shift(d, 9);
        assert_eq!(here(&t), "pbcad");
        assert!(t.get(other).is_some() && t.len() == 6);
    }

    #[test]
    fn open_close_reopen() {
        let mut t = Tabs::new();
        let a = t.open("a", "", false, true, 0);
        t.select(a, 0);
        let b = t.open("b", "", false, true, 0);
        let c = t.open("c", "", false, true, 0); // a run from a: b, then c
        assert_eq!(t.list.iter().map(|x| x.url.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
        t.select(b, 1);
        let d = t.open("d", "", false, true, 1); // a new run starts after b
        assert_eq!(t.list.iter().map(|x| x.url.as_str()).collect::<Vec<_>>(), ["a", "b", "d", "c"]);
        t.close(d);
        t.select(c, 1);
        assert_eq!(t.close(c), Some(b));
        assert_eq!(t.close(b), Some(a));
        let r = t.reopen(2).unwrap();
        assert_eq!(t.get(r).unwrap().url, "b");
        assert_eq!(t.active, Some(r));
    }

    #[test]
    fn spaces_and_private_tabs() {
        let mut t = Tabs::new();
        let a = t.open("a", "", false, true, 0);
        t.select(a, 0);
        t.enter(7);
        let w = t.open("w", "", false, true, 1);
        t.select(w, 1);
        let w2 = t.open("w2", "", false, true, 1);
        assert_eq!(t.here().map(|x| x.id).collect::<Vec<_>>(), [w, w2]);
        assert_eq!((t.neighbor(1), t.neighbor(-1)), (Some(w2), Some(w2)));
        t.enter(PRIVATE);
        let p = t.open("secret", "", false, true, 2);
        t.select(p, 2);
        let s = t.to_session();
        assert_eq!((s.tabs.len(), s.tabs[s.active].url.as_str()), (3, "w"));
        assert!(!s.serialize().contains("secret"));
        // The last private tab closes: back to the space before, and nothing to reopen.
        assert_eq!(t.close(p), Some(w));
        t.select(w, 3);
        assert_eq!((t.space(), t.reopen(3)), (7, None));
        // The last tab of a space closes: there's nothing to show there.
        t.close(w2);
        assert_eq!((t.close(w), t.space()), (None, 7));
        assert_eq!(t.front_of(0), Some(a));
        // Reopening goes to where it was.
        t.select(a, 4);
        let r = t.reopen(5).unwrap();
        assert_eq!((t.get(r).unwrap().url.as_str(), t.space()), ("w", 7));
        // A session comes back, minus spaces that are gone.
        let (mut u, mut spaces) = (Tabs::new(), Spaces::default());
        assert_eq!(u.restore(&s, &spaces, 0).and_then(|id| u.get(id)).map(|x| (x.url.as_str(), x.space)), Some(("w", 0)));
        spaces.list.push(crate::store::Space { id: 7, name: "Work".into() });
        let mut u = Tabs::new();
        let front = u.restore(&s, &spaces, 0).unwrap();
        assert_eq!(u.get(front).map(|x| x.space), Some(7));
    }

    #[test]
    fn pinning_and_neighbors() {
        let mut t = Tabs::new();
        let a = t.open("a", "", false, false, 0);
        let b = t.open("b", "", false, false, 0);
        t.set_pinned(b, true);
        assert_eq!(t.list[0].id, b);
        let p = t.open("p", "", true, false, 0);
        assert_eq!(t.list[1].id, p);
        assert_eq!(t.list[2].id, a, "unpinned tabs stay below pinned ones");
        t.select(a, 0);
        assert_eq!(t.neighbor(1), Some(b));
        assert_eq!(t.neighbor(-1), Some(p));
    }

    #[test]
    fn sleeping() {
        let mut t = Tabs::new();
        let a = t.open("a", "", false, false, 0);
        let b = t.open("b", "", false, false, 0);
        t.select(b, 1000);
        assert_eq!(t.sleepy(1000, 600), vec![a]);
        assert!(t.sleepy(1000, 0).is_empty());
    }

    fn kept(url: &str) -> Kept {
        Kept { state: vec![1], url: url.into(), picture: vec![2], ..Kept::default() }
    }

    #[test]
    fn a_closed_tab_comes_back_as_it_was() {
        let mut t = Tabs::new();
        t.open("a", "", false, false, 0);
        let b = t.open("b", "", false, false, 0);
        t.get_mut(b).unwrap().kept = Some(Box::new(kept("b")));
        t.close(b);
        let b = t.reopen(1).and_then(|id| t.get(id)).unwrap();
        let k = b.kept.as_ref().unwrap();
        assert!(b.asleep && k.state == [1] && k.picture.is_empty(), "with its history, without its picture");
    }

    #[test]
    fn only_the_latest_sleepers_keep_pictures() {
        let mut t = Tabs::new();
        let ids: Vec<TabId> = (0..PICTURES as u64 + 3).map(|n| t.open("x", "", false, false, n)).collect();
        ids.iter().for_each(|&id| t.slept(id, kept("x")));
        let pictured = |id: TabId| !t.get(id).unwrap().kept.as_ref().unwrap().picture.is_empty();
        assert!(ids[..3].iter().all(|&id| !pictured(id)) && ids[3..].iter().all(|&id| pictured(id)));
    }

    #[test]
    fn a_reserved_number_becomes_a_tabs() {
        let mut t = Tabs::new();
        let a = t.open("a", "", false, false, 0);
        t.select(a, 0);
        let spare = t.reserve();
        let b = t.open("b", "", false, false, 0);
        assert!(spare != a && spare != b && t.get(spare).is_none());
        t.renumber(a, spare);
        assert_eq!((t.active, t.get(a).is_none()), (Some(spare), true));
        assert_eq!(t.active_tab().unwrap().url, "a");
    }
}
