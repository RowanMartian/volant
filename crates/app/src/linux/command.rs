//! The command bar (Ctrl+L): one field for addresses, searches, history and
//! open tabs, over the page.

use super::ffi::*;
use super::icons::{self, Icon};
use super::{actions, keys, ui, Browser};
use crate::shared::instant;
use crate::shared::suggest::{self, Sugg, MAX_ROWS};
use std::ffi::{c_double, c_int};
use volant_core::{omnibox, search};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Load in the tab in front.
    Current,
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
    entry: P,
    rows: Vec<Row>,
    suggs: Vec<Sugg>,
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
            let scrim = gtk_box_new(1, 0);
            ui::class(scrim, "scrim");
            let click = gtk_gesture_click_new();
            on(click, "pressed", outside as *const (), 0);
            gtk_widget_add_controller(scrim, click);
            let panel = gtk_box_new(1, 0);
            ui::class(panel, "panel");
            gtk_widget_set_size_request(panel, 640, -1);
            gtk_widget_set_halign(panel, icons::CENTER);
            gtk_widget_set_valign(panel, 1);
            g_object_set(panel, c"margin-top".as_ptr(), 120 as c_int, NONE);
            let entry = gtk_entry_new();
            gtk_entry_set_placeholder_text(entry, c"Search or enter an address".as_ptr());
            on(entry, "changed", field_changed as *const (), 0);
            on(entry, "activate", entered as *const (), 0);
            gtk_box_append(panel, entry);
            let rows = (0..MAX_ROWS)
                .map(|i| {
                    let root = gtk_box_new(0, 12);
                    ui::class(root, "row");
                    ui::class(root, "big");
                    let icon = ui::SiteIcon::new(24);
                    let glyph = icons::new(Icon::Search, 18);
                    let words = gtk_box_new(1, 1);
                    gtk_widget_set_valign(words, icons::CENTER);
                    let (title, sub) = (ui::label(""), ui::label(""));
                    ui::class(sub, "sub");
                    gtk_box_append(words, title);
                    gtk_box_append(words, sub);
                    for w in [icon.root, glyph, words] {
                        gtk_box_append(root, w);
                    }
                    let click = gtk_gesture_click_new();
                    gtk_gesture_single_set_button(click, 0);
                    on(click, "pressed", row_pressed as *const (), i as u64);
                    gtk_widget_add_controller(root, click);
                    gtk_box_append(panel, root);
                    Row { root, icon, glyph, title, sub }
                })
                .collect();
            for w in [scrim, panel] {
                gtk_widget_set_visible(w, 0);
                gtk_overlay_add_overlay(root, w);
            }
            Self { scrim, panel, entry, rows, suggs: Vec::new(), selected: 0, open: false, typed: String::new(), rest: String::new(), shown: String::new() }
        }
    }
}

unsafe extern "C" fn outside(_: P, _: c_int, _: c_double, _: c_double, _: P) {
    keys::soon(close);
}
unsafe extern "C" fn row_pressed(gesture: P, _: c_int, _: c_double, _: c_double, i: P) {
    let (i, new_tab) = (i as usize, gtk_gesture_single_get_current_button(gesture) == 2);
    keys::soon(move |b| choose(b, i, new_tab));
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
        gtk_widget_set_visible(b.command.scrim, 1);
        gtk_widget_set_visible(b.command.panel, 1);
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
    unsafe {
        gtk_widget_set_visible(b.command.scrim, 0);
        gtk_widget_set_visible(b.command.panel, 0);
    }
    instant::field_closed(b);
    ui::focus_page(b);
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
        suggest::look_ahead(b, b.command.suggs.first(), completed);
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
    use super::typed_over;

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
    b.command.suggs = suggest::suggestions(b, &b.command.typed, full);
    let engine = search::engine(&b.settings.engine).name;
    for (i, row) in b.command.rows.iter().enumerate() {
        let s = b.command.suggs.get(i);
        ui::show(row.root, s.is_some());
        let Some(s) = s else { continue };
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
        ui::show(row.sub, !sub.is_empty());
        ui::show(row.icon.root, url.is_some());
        ui::show(row.glyph, url.is_none());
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
        unsafe { if on { gtk_widget_add_css_class(row.root, c"on".as_ptr()) } else { gtk_widget_remove_css_class(row.root, c"on".as_ptr()) } }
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
        actions::navigate(b, url);
    }
}

fn choose(b: &mut Browser, i: usize, new_tab: bool) {
    match b.command.suggs.get(i).cloned() {
        Some(Sugg::Go(url) | Sugg::Page { url, .. }) => go(b, &url, new_tab),
        Some(Sugg::Search(q)) => go(b, &search::search_url(&b.settings.engine, &q), new_tab),
        Some(Sugg::Tab { id, .. }) => {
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
