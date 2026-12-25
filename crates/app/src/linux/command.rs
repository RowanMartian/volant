//! The command bar (Ctrl+L): one field for addresses, searches, history and
//! open tabs, over the page.

use super::ffi::*;
use super::gtk::{class, clamp, close_down, column, icon, label, on_press, open_up, row, set_class, set_icon, show, START, CENTER};
use super::water::{self, Ink, Paper, BANK};
use super::{actions, find, help, jet, keys, switcher, ui, Browser};
use crate::shared::{import, instant, spaces};
use crate::shared::suggest::{self, Sugg, MAX_ROWS};
use std::ffi::c_int;
use std::rc::Rc;
use volant_core::{omnibox, search};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Load in the tab in front.
    Current,
}

/// Something Volant can do, for whoever types what they want.
struct Deed {
    name: &'static str,
    /// What else it might be called.
    also: &'static [&'static str],
    icon: &'static str,
    key: &'static str,
    /// Only on a web page.
    page: bool,
    act: fn(&mut Browser),
}

const fn deed(name: &'static str, also: &'static [&'static str], icon: &'static str, key: &'static str, page: bool, act: fn(&mut Browser)) -> Deed {
    Deed { name, also, icon, key, page, act }
}

static DEEDS: [Deed; 16] = [
    deed("Bookmarks", &["show bookmarks"], "user-bookmarks", "Ctrl+Shift+O", false, |b| actions::open_or_switch(b, "volant://bookmarks")),
    deed("History", &["show history", "browsing history"], "document-open-recent", "Ctrl+H", false, |b| actions::open_or_switch(b, "volant://history")),
    deed("Passwords", &["saved passwords"], "dialog-password", "", false, |b| actions::open_or_switch(b, "volant://passwords")),
    deed("Settings", &["preferences", "options"], "applications-system", "Ctrl+,", false, |b| actions::open_or_switch(b, "volant://settings")),
    deed("Bookmark This Page", &["add bookmark"], "bookmark-new", "Ctrl+Shift+D", true, import::toggle),
    deed("Find on Page", &["search page"], "edit-find", "Ctrl+F", true, find::open),
    deed("Reader", &["show reader", "reading mode"], "view-dual", "Ctrl+Alt+R", true, actions::toggle_reader),
    deed("Print", &["save as pdf"], "document-print", "Ctrl+P", true, actions::print),
    deed("Zoom In", &["larger", "bigger"], "zoom-in", "Ctrl++", true, |b| actions::zoom(b, 1)),
    deed("Zoom Out", &["smaller"], "zoom-out", "Ctrl+−", true, |b| actions::zoom(b, -1)),
    deed("Normal Size", &["zoom normal", "reset zoom", "actual size"], "zoom-original", "Ctrl+0", true, |b| actions::zoom(b, 0)),
    deed("New Private Tab", &["private tab", "incognito"], "view-conceal", "Ctrl+Shift+N", false, spaces::private),
    deed("New Space", &["add space"], "list-add", "", false, |b| switcher::name(b, None)),
    deed("Reopen Closed Tab", &["restore tab", "undo close"], "edit-undo", "Ctrl+Shift+T", false, actions::reopen_closed),
    deed("Keyboard Shortcuts", &["shortcuts", "keys"], "input-keyboard", "Ctrl+?", false, help::shortcuts),
    deed("About Volant", &["version", "volant version"], "help-about", "", false, help::about),
];

/// The two that best fit what's typed: its first letters, and at least three of them.
fn deeds(b: &Browser, typed: &str) -> Vec<&'static Deed> {
    let web = b.tabs.active_tab().is_some_and(|t| t.url.starts_with("http"));
    matching(typed).filter(|d| web || !d.page).take(2).collect()
}

fn matching(typed: &str) -> impl Iterator<Item = &'static Deed> {
    let q = typed.trim().to_lowercase();
    DEEDS.iter().filter(move |d| q.len() >= 3 && (d.name.to_lowercase().starts_with(&q) || d.also.iter().any(|a| a.starts_with(&q))))
}

/// What a row offers.
#[derive(Clone)]
enum Offer {
    Sugg(Sugg),
    Do(&'static Deed),
}

struct Row {
    root: P,
    icon: ui::SiteIcon,
    glyph: P,
    title: P,
    sub: P,
}

pub struct CommandBar {
    /// Dims the window behind the panel; a click on it closes the bar.
    scrim: P,
    panel: P,
    paper: Rc<Paper>,
    entry: P,
    rows: Vec<Row>,
    suggs: Vec<Offer>,
    selected: usize,
    open: bool,
    /// What was actually typed, without the address completed after it.
    typed: String,
    /// The part of an address completed after it.
    rest: String,
    /// What the field was last made to show, to tell typing from that.
    shown: String,
}

impl CommandBar {
    pub fn build(root: P) -> Self {
        unsafe {
            let scrim = column(0);
            class(scrim, "scrim");
            on_press(scrim, 0, |b, _, _| close(b));
            // The marked row has a drop behind it, and it's all on a sheet as big as what's found.
            let inner = water::marked_column(0, Ink::Accent(0.25), 10.0).root;
            class(inner, "panel");
            let paper = Paper::new();
            gtk_box_append(paper.root, inner);
            paper.under(inner);
            let panel = clamp(paper.root, 640 + 2 * BANK as c_int);
            gtk_widget_set_valign(panel, START);
            gtk_widget_set_margin_top(panel, 106);
            let entry = gtk_entry_new();
            gtk_entry_set_placeholder_text(entry, c"Search or enter an address".as_ptr());
            on(entry, "changed", field_changed as *const (), 0);
            on(entry, "activate", entered as *const (), 0);
            gtk_box_append(inner, entry);
            let rows = (0..MAX_ROWS)
                .map(|i| {
                    let root = row(12);
                    class(root, "row big");
                    let site = ui::SiteIcon::new(24);
                    let glyph = icon("system-search", 16);
                    gtk_widget_set_size_request(glyph, 24, 24);
                    let words = column(1);
                    gtk_widget_set_valign(words, CENTER);
                    let (title, sub) = (label(""), label(""));
                    class(sub, "caption dim-label");
                    for w in [title, sub] {
                        gtk_box_append(words, w);
                    }
                    for w in [site.root, glyph, words] {
                        gtk_box_append(root, w);
                    }
                    on_press(root, 0, move |b, button, _| choose(b, i, button == 2));
                    gtk_box_append(inner, root);
                    Row { root, icon: site, glyph, title, sub }
                })
                .collect();
            for w in [scrim, panel] {
                show(w, false);
                gtk_overlay_add_overlay(root, w);
            }
            Self { scrim, panel, paper, entry, rows, suggs: Vec::new(), selected: 0, open: false, typed: String::new(), rest: String::new(), shown: String::new() }
        }
    }
}

unsafe extern "C" fn entered(_: P, _: P) {
    keys::soon(|b| enter(b, false));
}
unsafe extern "C" fn field_changed(_: P, _: P) {
    // GTK moves the cursor after this signal; the completed part is selected after that.
    keys::soon(changed);
}

pub fn is_open(b: &Browser) -> bool {
    b.command.open
}

pub fn open(b: &mut Browser, _mode: Mode, url: &str) {
    b.command.open = true;
    b.command.typed.clear();
    b.command.rest.clear();
    b.command.shown = url.to_string();
    unsafe {
        gtk_editable_set_text(b.command.entry, c(url).as_ptr());
        for w in [b.command.scrim, b.command.panel] {
            open_up(w);
        }
        b.command.paper.pour(0.5, 260.0, false);
        gtk_widget_grab_focus(b.command.entry);
        gtk_editable_select_region(b.command.entry, 0, -1);
    }
    b.command.selected = 0;
    rebuild(b);
}

pub fn close(b: &mut Browser) {
    if !std::mem::take(&mut b.command.open) {
        return;
    }
    for w in [b.command.scrim, b.command.panel] {
        close_down(b, w, is_open);
    }
    instant::field_closed(b);
    ui::focus_page(b);
}

/// Whether the bar offers to do this (for the smoke test).
pub fn offers(b: &Browser, name: &str) -> bool {
    b.command.suggs.iter().skip(1).any(|o| matches!(o, Offer::Do(d) if d.name == name))
}

/// Types `text` into the bar, as a person would (for the smoke test).
pub fn type_text(b: &Browser, text: &str) {
    unsafe { gtk_editable_set_text(b.command.entry, c(text).as_ptr()) };
}

/// The field changed: refresh suggestions and maybe complete the address.
fn changed(b: &mut Browser) {
    let text = unsafe { text(gtk_editable_get_text(b.command.entry)) };
    if !b.command.open || text == b.command.shown {
        return;
    }
    let meant = typed_over(&b.command.typed, &b.command.rest, &text);
    let grew = meant.len() > b.command.typed.len() && meant.starts_with(&b.command.typed);
    let rest = if grew && !meant.ends_with(' ') { suggest::completion(b, &meant) } else { None }.unwrap_or_default();
    b.command.shown = format!("{meant}{rest}");
    if b.command.shown != text {
        // Keep exactly what was typed and select the rest, so typing on replaces it.
        unsafe {
            gtk_editable_set_text(b.command.entry, c(&b.command.shown).as_ptr());
            gtk_editable_select_region(b.command.entry, meant.chars().count() as c_int, -1);
        }
    }
    let completed = !rest.is_empty();
    (b.command.typed, b.command.rest) = (meant, rest);
    b.command.selected = 0;
    rebuild(b);
    if !b.command.typed.is_empty() {
        let first = b.command.suggs.first().and_then(|o| if let Offer::Sugg(s) = o { Some(s) } else { None });
        suggest::look_ahead(b, first, completed);
        let (typed, shown) = (b.command.typed.clone(), b.command.shown.clone());
        instant::consider(b, &typed, &shown);
    }
}

/// What was meant, when the field said `typed` with `rest` selected after it
/// and now says `text`. On X11 the selection can be lost to the clipboard, and
/// then the key that should have replaced it leaves it there.
fn typed_over(typed: &str, rest: &str, text: &str) -> String {
    match text.strip_suffix(rest).filter(|_| !rest.is_empty()) {
        Some(more) if more.len() > typed.len() && more.starts_with(typed) => more.to_string(),
        // Backspace takes the completed part away.
        Some(less) if less.len() < typed.len() && typed.starts_with(less) => typed.to_string(),
        _ => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{matching, typed_over};

    #[test]
    fn what_volant_can_do_is_found_by_what_its_called() {
        let names = |q: &str| matching(q).map(|d| d.name).collect::<Vec<_>>();
        assert_eq!(names("prin"), ["Print"]);
        assert_eq!(names("Zoom"), ["Zoom In", "Zoom Out", "Normal Size"]);
        assert_eq!(names("incog"), ["New Private Tab"]);
        assert_eq!(names("history "), ["History"]);
        assert!(names("pr").is_empty() && names("printer ink").is_empty() && names("new york").is_empty());
    }

    #[test]
    fn typing_over_a_completed_address() {
        assert_eq!(typed_over("gi", "thub.com", "git"), "git", "the selection was replaced");
        assert_eq!(typed_over("gi", "thub.com", "gitthub.com"), "git", "the selection was lost");
        assert_eq!(typed_over("gi", "thub.com", "gi"), "gi", "it was deleted");
        assert_eq!(typed_over("gi", "thub.com", "gthub.com"), "gi", "it was lost, then deleted");
        assert_eq!(typed_over("gi", "thub.com", "github.com/"), "github.com/", "it was accepted");
        assert_eq!(typed_over("", "", "g"), "g");
    }
}

fn rebuild(b: &mut Browser) {
    // An address that's just being shown isn't a search for it.
    let full = if b.command.typed.is_empty() { "" } else { &b.command.shown };
    let mut all: Vec<Offer> = suggest::suggestions(b, &b.command.typed, full).into_iter().map(Offer::Sugg).collect();
    // After what Enter takes, so that nothing's done by surprise.
    let at = all.len().min(1);
    all.splice(at..at, deeds(b, &b.command.typed).into_iter().map(Offer::Do));
    all.truncate(MAX_ROWS);
    b.command.suggs = all;
    let engine = search::engine(&b.settings.engine).name;
    for (i, row) in b.command.rows.iter().enumerate() {
        let s = b.command.suggs.get(i);
        show(row.root, s.is_some());
        let Some(s) = s else { continue };
        let s = match s {
            Offer::Sugg(s) => s,
            Offer::Do(d) => {
                unsafe {
                    gtk_label_set_text(row.title, c(d.name).as_ptr());
                    gtk_label_set_text(row.sub, c(d.key).as_ptr());
                }
                set_icon(row.glyph, d.icon);
                show(row.sub, !d.key.is_empty());
                show(row.icon.root, false);
                show(row.glyph, true);
                continue;
            }
        };
        set_icon(row.glyph, "system-search");
        let (title, sub, url) = match s {
            Sugg::Go(u) => (omnibox::display(u), "Open website".to_string(), Some(u)),
            Sugg::Search(q) => (q.clone(), format!("Search {engine}"), None),
            Sugg::Page { url, title } if title.is_empty() => (omnibox::display(url), String::new(), Some(url)),
            Sugg::Page { url, title } => (title.clone(), omnibox::display(url), Some(url)),
            Sugg::Tab { url, title, .. } => (if title.is_empty() { omnibox::display(url) } else { title.clone() }, "Switch to tab".to_string(), Some(url)),
        };
        unsafe {
            gtk_label_set_text(row.title, c(&title).as_ptr());
            gtk_label_set_text(row.sub, c(&sub).as_ptr());
        }
        show(row.sub, !sub.is_empty());
        show(row.icon.root, url.is_some());
        show(row.glyph, url.is_none());
        if let Some(url) = url {
            row.icon.set(b, url);
        }
    }
    mark(b);
}

/// Marks the row that Enter would take. Nothing is marked before anything is typed.
fn mark(b: &Browser) {
    for (i, row) in b.command.rows.iter().enumerate() {
        let on = i == b.command.selected && !(b.command.typed.is_empty() && i == 0);
        set_class(row.root, "on", on);
    }
}

pub fn step(b: &mut Browser, by: isize) {
    let n = b.command.suggs.len() as isize;
    if n > 0 {
        b.command.selected = (b.command.selected as isize + by).rem_euclid(n) as usize;
        mark(b);
    }
}

/// Enter: the marked row, or what the field says.
pub fn enter(b: &mut Browser, new_tab: bool) {
    if b.command.selected > 0 {
        return choose(b, b.command.selected, new_tab);
    }
    let text = unsafe { text(gtk_editable_get_text(b.command.entry)) };
    if !text.trim().is_empty() {
        go(b, &omnibox::resolve(&text, &b.settings.engine), new_tab);
    }
}

fn go(b: &mut Browser, url: &str, new_tab: bool) {
    close(b);
    if new_tab {
        actions::open_tab(b, url, true);
    } else {
        jet::fly(b);
        actions::navigate(b, url);
    }
}

fn choose(b: &mut Browser, i: usize, new_tab: bool) {
    if !b.command.open {
        return;
    }
    match b.command.suggs.get(i).cloned() {
        Some(Offer::Do(d)) => {
            close(b);
            (d.act)(b);
        }
        Some(Offer::Sugg(Sugg::Go(url) | Sugg::Page { url, .. })) => go(b, &url, new_tab),
        Some(Offer::Sugg(Sugg::Search(q))) => go(b, &search::search_url(&b.settings.engine, &q), new_tab),
        Some(Offer::Sugg(Sugg::Tab { id, .. })) => {
            close(b);
            // A blank new tab you leave to switch elsewhere isn't worth keeping.
            let leave = b.tabs.active_tab().filter(|t| t.url == actions::NEWTAB).map(|t| t.id);
            actions::select(b, id);
            if let Some(blank) = leave {
                actions::close_tab(b, blank);
            }
        }
        None => {}
    }
}
