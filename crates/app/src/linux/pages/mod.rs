//! Volant's own pages, made of GNOME's widgets.
//!
//! Each is a page in its tab like any other: WebKit has it in the tab's list of
//! pages, so Back, sleep and sessions work as they do anywhere. All WebKit gets
//! to show is an empty page, though; GTK draws the real one over it.

mod blocker;
mod home;
mod import;
mod lists;
mod looks;
mod mail;
mod missing;
mod notes;
mod private;
mod settings;
mod vault;
mod welcome;

use super::ffi::*;
use super::gtk::{add, class, clamp, column, words, START};
use super::{theme, ui, water, web, Browser};
pub use crate::shared::pages::News;
pub use private::{is_dark, is_player};
use crate::shared::pages::{asset, real_page, stand_in};
use std::cell::RefCell;
use std::ffi::c_int;
use std::rc::Rc;
use volant_core::tabs::TabId;

/// What a page of Volant's can do.
pub trait Page {
    fn root(&self) -> P;
    /// Puts the cursor where it's most use.
    fn focus(&self) {
        unsafe { gtk_widget_grab_focus(self.root()) };
    }
    /// Something it may be showing has changed.
    fn hear(&self, _: &Browser, _: &News) {}
    /// The window became narrow, or wide again.
    fn narrow(&self, _on: bool) {}
    /// Something was typed that isn't saved.
    fn unsaved(&self) -> bool {
        false
    }
    /// Goes to its search field, if it has one.
    fn search(&self) -> bool {
        false
    }
    /// A key that's this page's before it's anyone else's.
    fn key(&self, _: &mut Browser, _mods: std::ffi::c_uint, _key: std::ffi::c_uint) -> bool {
        false
    }
    /// The part of it that's shown.
    fn place(&self) -> &'static str {
        ""
    }
    /// Shows the part of it with this name.
    fn go(&self, _place: &str) {}
}

/// A page that's open in a tab.
pub struct Open {
    pub name: &'static str,
    /// The address it was brought to last.
    at: RefCell<String>,
    page: Rc<dyn Page>,
}

impl Open {
    /// The page, to go on with while the browser changes.
    pub fn held(&self) -> Rc<dyn Page> {
        self.page.clone()
    }
}

impl std::ops::Deref for Open {
    type Target = dyn Page;
    fn deref(&self) -> &Self::Target {
        &*self.page
    }
}

/// Where a tab couldn't go, and why.
pub struct Failed {
    pub url: String,
    pub why: String,
}

/// The names of Volant's pages, and their titles.
const PAGES: [(&str, &str); 12] = [
    ("newtab", "New Tab"),
    ("welcome", "Welcome to Volant"),
    ("settings", "Settings"),
    ("history", "History"),
    ("bookmarks", "Bookmarks"),
    ("import", "Import"),
    ("passwords", "Passwords"),
    ("blocker", "Blocker"),
    ("mail", "Mail"),
    ("notes", "Notes"),
    ("vault", "Vault"),
    ("error", "Can’t Open This Page"),
];

/// Which of them an address is of.
fn page_at(url: &str) -> Option<(&'static str, &'static str)> {
    let path = url.strip_prefix("volant://")?.split(['?', '#']).next()?.trim_end_matches('/');
    let path = if path.is_empty() { "newtab" } else { path };
    PAGES.iter().find(|p| p.0 == path).copied()
}

/// Answers WebKit's request for a volant:// address.
pub fn serve(url: &str, private: bool) -> (&'static str, String) {
    let path = url.strip_prefix("volant://").unwrap_or("").split(['?', '#']).next().unwrap_or("").trim_end_matches('/');
    if let Some(found) = asset(path) {
        return found;
    }
    if matches!(path, "error" | "reader") {
        return ("text/html", String::from_utf8(real_page(url)).unwrap_or_default());
    }
    let title = match page_at(url) {
        Some(("newtab", _)) if private => "Private Tab",
        Some((_, title)) => title,
        None => "Not Found",
    };
    ("text/html", empty_page(title))
}

fn empty_page(title: &str) -> String {
    format!("<!doctype html><meta name=color-scheme content='light dark'><title>{title}</title>")
}

/// The style of Reader, which is a page of HTML: it takes after the rest of the window.
pub fn look() -> String {
    super::try_with(|b| {
        let accent = theme::css_color(theme::color(b, "accent_bg_color"));
        let bg = theme::css_color(theme::color(b, "view_bg_color"));
        let vars = |fill: &str, hover: &str, soft: &str, text: &str, t2: &str, t3: &str| {
            format!("--fill:{fill};--fill-hover:{hover};--fill-soft:{soft};--text:{text};--text2:{t2};--text3:{t3};--accent:{accent};--accent-hover:{accent};--bg:{bg}")
        };
        let light = vars("#ebebeb", "#dfdfdf", "#f6f6f6", "#2e2e33", "#6d6d71", "#96969a");
        let dark = vars("#353538", "#434347", "#29292c", "#ffffff", "#b4b4b8", "#8b8b90");
        format!("\n:root{{{light}}}\n@media (prefers-color-scheme: dark){{:root{{{dark}}}}}\nbody{{font-family:system-ui,sans-serif}}\n")
    })
    .unwrap_or_default()
}

// ---------------------------------------------------------------- in tabs

fn make(b: &mut Browser, id: TabId, name: &str) -> Rc<dyn Page> {
    match name {
        "newtab" => home::make(b, id),
        "welcome" => welcome::make(b),
        "settings" => settings::make(b),
        "blocker" => blocker::make(b),
        "import" => import::make(b),
        "mail" => private::make(b, mail::make),
        "notes" => private::make(b, notes::make),
        "vault" => private::make(b, vault::make),
        "error" => missing::make(b, id),
        _ => lists::make(b, name),
    }
}

/// Puts up the page of Volant's a tab is going to, if it's going to one.
pub fn open(b: &mut Browser, id: TabId) {
    let Some(w) = b.webs.get(&id) else { return };
    let url = web::uri(w);
    let Some((name, _)) = page_at(&url).filter(|p| p.0 != "error" || w.failed.is_some()) else { return };
    if let Some(p) = w.page.as_ref().filter(|p| p.name == name) {
        // Another part of the same one.
        if p.at.replace(url.clone()) != url {
            if let Some((_, place)) = url.split_once('#') {
                p.go(place);
            }
        }
        return;
    }
    close(b, id);
    let page = make(b, id, name);
    page.narrow(ui::is_narrow(b));
    unsafe { gtk_stack_add_child(b.ui.stack, page.root()) };
    if let Some((_, place)) = url.split_once('#') {
        page.go(place);
    }
    b.webs.get_mut(&id).expect("checked").page = Some(Open { name, at: RefCell::new(url), page });
    if b.tabs.active == Some(id) {
        ui::bring(b);
    }
}

fn close(b: &mut Browser, id: TabId) {
    let Some(page) = b.webs.get_mut(&id).and_then(|w| w.page.take()) else { return };
    let focused = unsafe {
        let focus = gtk_window_get_focus(b.window);
        !focus.is_null() && gtk_widget_is_ancestor(focus, page.root()) != 0
    };
    if b.tabs.active == Some(id) {
        ui::bring(b);
        if focused {
            ui::focus_page(b);
        }
    }
    // Not while something in it is being clicked.
    let (stack, root) = (b.ui.stack, page.root());
    super::later(move || {
        unsafe { gtk_stack_remove(stack, root) };
        drop(page);
    });
}

/// A tab got to where it was going: if that's on the web, Volant's page makes way.
pub fn arrived(b: &mut Browser, id: TabId) {
    let Some(w) = b.webs.get_mut(&id) else { return };
    let url = web::uri(w);
    if !url.starts_with("volant://error") {
        w.failed = None;
    }
    if page_at(&url).is_none_or(|p| p.0 == "error" && w.failed.is_none()) {
        close(b, id);
    }
}

/// Reload: makes the page again.
pub fn reopen(b: &mut Browser, id: TabId) {
    close(b, id);
    open(b, id);
    ui::focus_page(b);
}

pub fn go_to(b: &Browser, id: TabId, place: &str) {
    if let Some(p) = b.webs.get(&id).and_then(|w| w.page.as_ref()) {
        p.go(place);
    }
}

/// Says why a tab couldn't get to a page.
pub fn failed(b: &mut Browser, id: TabId, why: Failed) {
    let at = stand_in("error", &why.url);
    close(b, id);
    if let Some(w) = b.webs.get_mut(&id) {
        w.failed = Some(why);
    }
    web::load_page(b, id, &empty_page(missing::title(b, id)), &at);
    open(b, id);
    if b.tabs.active == Some(id) {
        ui::focus_page(b);
    }
}

/// Tells the open pages about a change.
pub fn tell(b: &Browser, news: News) {
    match news {
        News::Say(what) => return ui::notice(b, what),
        News::Locker(what) if !what.is_empty() && !b.locker.is_locked() => ui::notice(b, what),
        _ => {}
    }
    for p in b.webs.values().filter_map(|w| w.page.as_ref()) {
        p.hear(b, &news);
    }
}

// ---------------------------------------------------------------- what they're made of

/// A page that scrolls, with a heading and things under it.
pub struct Sheet {
    pub root: P,
    pub column: P,
}

pub fn sheet(title: &str, width: c_int) -> Sheet {
    unsafe {
        let root = gtk_scrolled_window_new();
        gtk_scrolled_window_set_policy(root, 2, 1);
        class(root, "page");
        let col = column(24);
        class(col, "sheet");
        if !title.is_empty() {
            add(col, &[words(title, "title-1")]);
        }
        gtk_scrolled_window_set_child(root, clamp(col, width));
        Sheet { root, column: col }
    }
}

/// The parts of a page that has several: what's chosen at its top slides in under that.
pub struct Panes {
    /// What to choose from. (In a narrow window it's swiped along.)
    pub bar: P,
    pub stack: P,
    /// What each part goes in.
    pub parts: Vec<P>,
    choice: Rc<water::Choice>,
    /// The same to choose from, one under another, for beside them.
    beside: Vec<P>,
}

impl Panes {
    pub fn new(names: &[&str]) -> Self {
        Self::made(names, Vec::new())
    }

    /// With the same to choose from in a column too, each with an icon. It's what's second.
    pub fn beside(names: &[(&str, &str)]) -> (Rc<Self>, P) {
        let pool = water::marked_column(2, water::Ink::Soft(0.1), 9.0);
        class(pool.root, "beside");
        let all: Vec<P> = names.iter().map(|(name, picture)| {
            let line = super::gtk::row(11);
            add(line, &[super::gtk::icon(picture, 16), super::gtk::label(name)]);
            let w = super::gtk::button(line, "");
            class(w, "flat");
            w
        }).collect();
        add(pool.root, &all);
        water::follow(&pool, &all);
        let me = Rc::new(Self::made(&names.iter().map(|n| n.0).collect::<Vec<_>>(), all));
        for (i, w) in me.beside.iter().enumerate() {
            let me = Rc::downgrade(&me);
            super::gtk::when_clicked(*w, move |_| if let Some(me) = me.upgrade() { me.show(i) });
        }
        me.show(0);
        (me, pool.root)
    }

    fn bring(stack: P, parts: &[P], beside: &[P], i: usize) {
        for (n, w) in beside.iter().enumerate() {
            super::gtk::set_class(*w, "on", n == i);
        }
        if let Some(col) = parts.get(i) {
            unsafe { gtk_stack_set_visible_child(stack, *col) };
        }
    }

    fn made(names: &[&str], side: Vec<P>) -> Self {
        unsafe {
            let stack = gtk_stack_new();
            // Only as big as the one that shows.
            gtk_stack_set_vhomogeneous(stack, 0);
            gtk_stack_set_hhomogeneous(stack, 0);
            // It comes from the side that was pressed.
            gtk_stack_set_transition_type(stack, 6);
            gtk_stack_set_transition_duration(stack, 260);
            gtk_stack_set_interpolate_size(stack, 1);
            let parts: Vec<P> = names.iter().map(|_| {
                let col = column(18);
                gtk_stack_add_child(stack, col);
                col
            }).collect();
            let (all, beside) = (parts.clone(), side.clone());
            let choice = water::Choice::new(names, 0, move |_, i| Self::bring(stack, &all, &beside, i));
            let bar = gtk_scrolled_window_new();
            gtk_scrolled_window_set_policy(bar, 3, 2);
            gtk_scrolled_window_set_propagate_natural_width(bar, 1);
            gtk_scrolled_window_set_child(bar, choice.root);
            gtk_widget_set_halign(bar, START);
            Self { bar, stack, parts, choice, beside: side }
        }
    }

    pub fn now(&self) -> usize {
        self.choice.now()
    }

    /// What's chosen slides in from its side, or (chosen from beside it) comes up where the last one was.
    pub fn slide(&self, on: bool) {
        unsafe { gtk_stack_set_transition_type(self.stack, if on { 6 } else { 1 }) };
    }

    pub fn show(&self, i: usize) {
        self.choice.set(i);
        Self::bring(self.stack, &self.parts, &self.beside, i);
    }
}

/// `12,345`
pub fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `1 page`, `12 pages`
pub fn count(n: usize, what: &str) -> String {
    format!("{} {what}{}", thousands(n), if n == 1 { "" } else { "s" })
}

/// How long ago something was, roughly.
pub fn ago(at: u64) -> String {
    let mins = super::now().saturating_sub(at) / 60;
    match mins {
        _ if at == 0 => "never".into(),
        0 | 1 => "just now".into(),
        2..60 => format!("{mins} minutes ago"),
        60..120 => "an hour ago".into(),
        120..1440 => format!("{} hours ago", mins / 60),
        1440..2880 => "yesterday".into(),
        _ => format!("{} days ago", mins / 1440),
    }
}

/// What the blocker is up to, in a line.
pub fn blocker_status(b: &Browser) -> String {
    let (sh, s) = (&b.blocking.shield, &b.settings);
    if !s.ublock {
        return "Off. Everything loads.".into();
    }
    if !sh.status.is_empty() {
        return sh.status.clone();
    }
    let n = sh.counts();
    let mut line = format!("{} network rules · {} cosmetic filters · {} scriptlets · lists updated {}", thousands(n.network), thousands(n.cosmetic), thousands(n.scriptlets), ago(s.lists_updated));
    if !sh.ubo_version().is_empty() {
        line += &format!(" · uBlock Origin {}", sh.ubo_version());
    }
    if !sh.error.is_empty() {
        line += &format!(" · {}", sh.error);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_of_pages() {
        let name = |u| page_at(u).map(|p| p.0);
        assert_eq!(name("volant://settings#spaces"), Some("settings"));
        assert_eq!(name("volant://newtab/"), Some("newtab"));
        assert_eq!(name("volant://"), Some("newtab"));
        assert_eq!(name("volant://reader?https%3A"), None);
        assert_eq!(name("https://settings/"), None);
        assert_eq!((count(1, "page"), count(1200, "page")), ("1 page".into(), "1,200 pages".into()));
        assert_eq!((thousands(7), thousands(1234), thousands(239737)), ("7".into(), "1,234".into(), "239,737".into()));
    }
}
