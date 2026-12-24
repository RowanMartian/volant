//! Find on page (Ctrl+F): a small filled bar in the page's top-right corner.

use super::ffi::*;
use super::gtk::{add, class, icon, icon_button, row, show, when, END, START};
use super::{actions, keys, ui, with, Browser};
use std::ffi::{c_int, c_uint};

pub struct FindBar {
    bar: P,
    entry: P,
    count: P,
    open: bool,
}

impl FindBar {
    pub fn build(stage: P) -> Self {
        unsafe {
            let bar = row(4);
            class(bar, "bar");
            gtk_widget_set_halign(bar, END);
            gtk_widget_set_valign(bar, START);
            let entry = gtk_entry_new();
            gtk_entry_set_placeholder_text(entry, c"Find on page".as_ptr());
            gtk_entry_set_icon_from_icon_name(entry, 0, c"edit-find-symbolic".as_ptr());
            when(entry, "changed", search);
            on(entry, "activate", entered as *const (), 0);
            let count = gtk_label_new(c"".as_ptr());
            class(count, "dim-label numeric");
            add(bar, &[entry, count]);
            for (name, tip, act) in [("go-up", "Previous (Shift+Enter)", 0), ("go-down", "Next (Enter)", 1), ("window-close", "Close (Esc)", 2)] {
                let button = icon_button(icon(name, 16), tip);
                when(button, "clicked", move |b| if act == 2 { close(b) } else { step(b, act == 0) });
                add(bar, &[button]);
            }
            show(bar, false);
            gtk_overlay_add_overlay(stage, bar);
            Self { bar, entry, count, open: false }
        }
    }
}

unsafe extern "C" fn entered(_: P, _: P) {
    keys::soon(|b| step(b, false));
}
fn finder(b: &Browser) -> Option<P> {
    let w = b.tabs.active.and_then(|id| b.webs.get(&id))?;
    Some(unsafe { webkit_web_view_get_find_controller(w.view.ptr()) })
}

fn search(b: &mut Browser) {
    let Some(f) = finder(b) else { return };
    unsafe {
        let what = text(gtk_editable_get_text(b.find.entry));
        gtk_label_set_text(b.find.count, c"".as_ptr());
        if what.is_empty() {
            webkit_find_controller_search_finish(f);
        } else {
            // Any case, wrapping around.
            webkit_find_controller_search(f, c(&what).as_ptr(), 1 | 16, 1000);
        }
    }
}

pub fn is_open(b: &Browser) -> bool {
    b.find.open
}

pub fn has_focus(b: &Browser) -> bool {
    unsafe {
        let focus = gtk_window_get_focus(b.window);
        !focus.is_null() && (focus == b.find.entry || gtk_widget_is_ancestor(focus, b.find.entry) != 0)
    }
}

pub fn open(b: &mut Browser) {
    // Volant's own pages look for things their own way, where they do.
    if let Some(p) = b.tabs.active.and_then(|id| b.webs.get(&id)).and_then(|w| w.page.as_ref()) {
        return if !p.search() { actions::beep(b) };
    }
    b.find.open = true;
    unsafe {
        gtk_widget_set_visible(b.find.bar, 1);
        gtk_widget_grab_focus(b.find.entry);
        gtk_editable_select_region(b.find.entry, 0, -1);
    }
    search(b);
}

pub fn close(b: &mut Browser) {
    if !std::mem::take(&mut b.find.open) {
        return;
    }
    unsafe {
        gtk_widget_set_visible(b.find.bar, 0);
        if let Some(f) = finder(b) {
            webkit_find_controller_search_finish(f);
        }
    }
    ui::focus_page(b);
}

pub fn step(b: &mut Browser, back: bool) {
    if !b.find.open {
        return open(b);
    }
    if let Some(f) = finder(b) {
        unsafe { if back { webkit_find_controller_search_previous(f) } else { webkit_find_controller_search_next(f) } }
    }
}

pub unsafe extern "C" fn found(_: P, n: c_uint, _: P) {
    // Steps say 0 or 1; the first search counts them all.
    if n > 1 {
        with(move |b| gtk_label_set_text(b.find.count, c(&if n >= 1000 { "1000+".into() } else { n.to_string() }).as_ptr()));
    }
}

pub unsafe extern "C" fn not_found(_: P, _: P) -> c_int {
    with(|b| gtk_label_set_text(b.find.count, c"None".as_ptr()));
    0
}
