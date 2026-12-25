//! Keyboard shortcuts. They're seen before the page sees them; what isn't one
//! of these goes on to it.

use super::command::{self, Mode};
use super::ffi::*;
use super::{actions, blocking, find, help, switcher, system, ui, with, Browser};
use crate::shared::{import, spaces};
use std::ffi::{c_int, c_uint};

const SHIFT: u32 = 1;
const CTRL: u32 = 4;
const ALT: u32 = 8;

const TAB: u32 = 0xff09;
const LEFT_TAB: u32 = 0xfe20;
const RETURN: u32 = 0xff0d;
const ESCAPE: u32 = 0xff1b;
const HOME: u32 = 0xff50;
const LEFT: u32 = 0xff51;
const UP: u32 = 0xff52;
const RIGHT: u32 = 0xff53;
const DOWN: u32 = 0xff54;
const PAGE_UP: u32 = 0xff55;
const PAGE_DOWN: u32 = 0xff56;
const F1: u32 = 0xffbe;

const fn f(n: u32) -> u32 {
    F1 + n - 1
}

pub fn install(b: &Browser) {
    unsafe {
        let k = gtk_event_controller_key_new();
        gtk_event_controller_set_propagation_phase(k, 1);
        on(k, "key-pressed", pressed as *const (), 0);
        gtk_widget_add_controller(b.window, k);
    }
}

unsafe extern "C" fn pressed(_c: P, key: c_uint, _code: c_uint, state: c_uint, _: P) -> c_int {
    let key = gdk_keyval_to_lower(key);
    let mods = state & (SHIFT | CTRL | ALT);
    if super::menu::takes(key, mods) {
        return 1;
    }
    super::try_with(|b| act(b, key, mods)).unwrap_or(false) as c_int
}

/// Does what a key press means. False if it's the page's (or a field's) to handle.
pub fn act(b: &mut Browser, key: u32, mods: u32) -> bool {
    const CS: u32 = CTRL | SHIFT;
    const CA: u32 = CTRL | ALT;
    let ch = char::from_u32(key).filter(char::is_ascii).unwrap_or('\0');
    // A question comes first.
    if unsafe { !adw_application_window_get_visible_dialog(b.window).is_null() } {
        return false;
    }
    if command::is_open(b) {
        match (mods, key) {
            (_, ESCAPE) => command::close(b),
            (0, UP) => command::step(b, -1),
            (0, DOWN) => command::step(b, 1),
            (CTRL, RETURN) => command::enter(b, true),
            (0, TAB) => command::step(b, 1),
            (SHIFT, LEFT_TAB) => command::step(b, -1),
            _ if mods & CTRL != 0 && ch == 'l' => command::close(b),
            _ => return false,
        }
        return true;
    }
    if switcher::is_naming(b) && key == ESCAPE {
        switcher::named(b);
        return true;
    }
    if find::is_open(b) && find::has_focus(b) {
        match (mods, key) {
            (_, ESCAPE) => find::close(b),
            (SHIFT, RETURN) => find::step(b, true),
            _ if mods & CTRL == 0 => return false,
            _ => {}
        }
        if key == ESCAPE || key == RETURN {
            return true;
        }
    }
    let page = b.tabs.active.and_then(|id| b.webs.get(&id)).and_then(|w| w.page.as_ref()).map(|p| p.held());
    if page.is_some_and(|p| p.key(b, mods, key)) {
        return true;
    }
    match (mods, ch) {
        (CTRL, 't' | 'n') => actions::new_tab(b),
        (CS, 'n') => spaces::private(b),
        (CTRL, 'l') | (ALT, 'd') => {
            let url = actions::current_url(b);
            command::open(b, Mode::Current, &url);
        }
        (CTRL, 'w') => actions::close_current(b),
        (CS, 't') => actions::reopen_closed(b),
        (CTRL, 'r') => actions::reload(b, false),
        (CS, 'r') => actions::reload(b, true),
        (CA, 'r') => actions::toggle_reader(b),
        (CA, 'b') => blocking::pick_element(b),
        (CTRL, 'f') => find::open(b),
        (CTRL, 'g') => find::step(b, false),
        (CS, 'g') => find::step(b, true),
        (CTRL, 's') => actions::toggle_sidebar(b),
        (CTRL, 'd') => {
            if let Some(id) = b.tabs.active {
                actions::toggle_pin(b, id);
            }
        }
        (CS, 'd') => import::toggle(b),
        (CS, 'o') => actions::open_or_switch(b, "volant://bookmarks"),
        (CTRL, 'p') => actions::print(b),
        (CTRL, 'h') => actions::open_or_switch(b, "volant://history"),
        (CTRL, ',') => actions::open_or_switch(b, "volant://settings"),
        (CTRL, '[') => actions::back(b),
        (CTRL, ']') => actions::forward(b),
        (CTRL | CS, '+' | '=') => actions::zoom(b, 1),
        (CTRL, '-') => actions::zoom(b, -1),
        (CTRL, '0') => actions::zoom(b, 0),
        (CS, 'i') => actions::inspect(b),
        (CS, 'c') => {
            let url = actions::current_url(b);
            system::copy_text(b, &url);
        }
        (CTRL | CS, '?' | '/') => help::shortcuts(b),
        (CTRL, 'q') => super::quit(),
        (CTRL | ALT, '1'..='9') => actions::select_index(b, ch as usize - '1' as usize),
        _ => match (mods, key) {
            (CS, PAGE_DOWN) => spaces::step(b, 1),
            (CS, PAGE_UP) => spaces::step(b, -1),
            (CTRL, TAB | PAGE_DOWN) => actions::cycle(b, 1),
            (CS, TAB | LEFT_TAB) | (CTRL, PAGE_UP) => actions::cycle(b, -1),
            (ALT, LEFT) => actions::back(b),
            (ALT, RIGHT) => actions::forward(b),
            (ALT, HOME) => actions::navigate(b, actions::NEWTAB),
            (0, k) if k == f(3) => find::step(b, false),
            (SHIFT, k) if k == f(3) => find::step(b, true),
            (0, k) if k == f(5) => actions::reload(b, false),
            (0, k) if k == f(9) => actions::toggle_sidebar(b),
            (0, k) if k == f(10) => {
                ui::settings_menu(b);
                super::after(0.05, super::menu::mark_first);
            }
            (0, k) if k == f(11) => ui::toggle_fullscreen(b),
            (0, k) if k == f(12) => actions::inspect(b),
            (0, ESCAPE) if find::is_open(b) => find::close(b),
            _ => return false,
        },
    }
    true
}

/// Runs `f` once GTK has dealt with the key it's in the middle of.
pub fn soon(f: impl FnOnce(&mut Browser) + 'static) {
    super::later(move || with(f));
}
