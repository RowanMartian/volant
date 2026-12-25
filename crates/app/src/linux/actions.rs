//! What the browser does: open, select, close, navigate. Called from clicks and
//! keyboard shortcuts alike.

use super::ffi::*;
use super::{command, find, pages, system, theme, ui, web, with, Browser};
use crate::shared::pages::{reader_page, stand_in};
use crate::shared::{flights, instant, sleep, spaces};
use volant_core::store::Session;
use volant_core::tabs::TabId;

pub const NEWTAB: &str = "volant://newtab";

pub fn current_url(b: &Browser) -> String {
    b.tabs.active_tab().map(|t| t.url.clone()).filter(|u| u != NEWTAB).unwrap_or_default()
}

fn active_web(b: &Browser) -> Option<&web::WebTab> {
    b.tabs.active.and_then(|id| b.webs.get(&id))
}

/// Opens Volant's tabs at launch: onboarding the first time, then the saved session.
pub fn restore(b: &mut Browser) {
    if !b.settings.onboarded {
        open_tab(b, "volant://welcome", true);
        return;
    }
    let session = Session::load(&b.paths.session);
    if b.settings.restore_session && !session.tabs.is_empty() {
        // Every tab but the one in front stays asleep until you visit it.
        if let Some(id) = b.tabs.restore(&session, &b.spaces, super::now()) {
            select(b, id);
        }
    } else {
        open_tab(b, NEWTAB, true);
    }
}

/// Opens `url` in a new tab, in front or behind the current one.
pub fn open_tab(b: &mut Browser, url: &str, front: bool) -> TabId {
    let id = b.tabs.open(url, "", false, true, super::now());
    if front || b.tabs.active.is_none() {
        select(b, id);
    } else {
        web::open_behind(b, id, url, &[]);
        ui::sync_tabs(b);
    }
    ui::scroll_to_active(b);
    id
}

/// Ctrl+T: a fresh tab, its search field ready to type in.
pub fn new_tab(b: &mut Browser) {
    command::close(b);
    match active_web(b).filter(|_| b.tabs.active_tab().is_some_and(|t| t.url == NEWTAB)) {
        // Already on a new tab: just put the cursor in its search field.
        Some(_) => ui::focus_page(b),
        None => {
            open_tab(b, NEWTAB, true);
        }
    }
}

pub fn open_or_switch(b: &mut Browser, url: &str) {
    if let Some(id) = b.tabs.showing(url) {
        select(b, id);
        if let Some((_, place)) = url.split_once('#') {
            pages::go_to(b, id, place);
        }
    } else {
        open_tab(b, url, true);
    }
}

/// Brings a tab to the front, waking it if it was asleep.
pub fn select(b: &mut Browser, id: TabId) {
    if b.tabs.get(id).is_none() {
        return;
    }
    let woken = if b.webs.contains_key(&id) { None } else { sleep::wake(b, id) };
    let changes = b.tabs.active != Some(id);
    if changes {
        find::close(b);
        super::jet::front_changed(b);
    }
    b.tabs.select(id, super::now());
    if changes {
        flights::front_changed(b);
    }
    theme::follow(b);
    pages::open(b, id);
    ui::bring(b);
    sleep::front_changed(b);
    if let Some(kept) = woken {
        sleep::cover(b, id, &kept);
    }
    if !command::is_open(b) {
        ui::focus_page(b);
    }
    ui::sync_tabs(b);
    ui::update_progress(b);
    ui::scroll_to_active(b);
}

pub fn close_tab(b: &mut Browser, id: TabId) {
    if b.tabs.get(id).is_none() {
        return;
    }
    let was_front = b.tabs.active == Some(id);
    sleep::closing(b, id);
    let next = b.tabs.close(id);
    match next {
        // Closing a background tab leaves the front one exactly as it is.
        Some(n) if was_front => select(b, n),
        Some(_) => {}
        None => {
            open_tab(b, NEWTAB, true);
        }
    }
    web::release(b, id);
    spaces::closed(b);
    ui::sync_tabs(b);
}

pub fn close_current(b: &mut Browser) {
    if let Some(id) = b.tabs.active {
        close_tab(b, id);
    }
}

pub fn reopen_closed(b: &mut Browser) {
    if let Some(id) = b.tabs.reopen(super::now()) {
        select(b, id);
    }
}

/// Brings back one of the closed tabs, by its number.
pub fn reopen(b: &mut Browser, i: usize) {
    if let Some(id) = b.tabs.reopen_at(i, super::now()) {
        select(b, id);
    }
}

/// WebKit wants a new window (target=_blank, window.open): give it a tab.
pub fn adopt_popup(b: &mut Browser, opener: P, url: &str, front: bool) -> P {
    let space = b.webs.iter().find(|(_, w)| w.view.ptr() == opener).and_then(|(id, _)| b.tabs.get(*id)).map_or(b.tabs.space(), |t| t.space);
    let id = b.tabs.open(url, "", false, true, super::now());
    if let Some(t) = b.tabs.get_mut(id) {
        t.space = space;
    }
    let front = front && space == b.tabs.space();
    let view = web::create(b, id, Some(opener));
    // WebKit loads it itself; it's shown once this answer has reached it.
    super::later(move || with(move |b| if front { select(b, id) } else { ui::sync_tabs(b) }));
    view
}

pub fn navigate(b: &mut Browser, url: &str) {
    let Some(id) = b.tabs.active else {
        open_tab(b, url, true);
        return;
    };
    if instant::take(b, url) {
        return;
    }
    if let Some(t) = b.tabs.get_mut(id) {
        t.url = url.to_string();
    }
    if !b.webs.contains_key(&id) {
        // Asleep: waking it loads the new address.
        return select(b, id);
    }
    web::load(b, id, url);
    pages::open(b, id);
    ui::focus_page(b);
    ui::update_row(b, id);
    ui::update_chrome(b);
    flights::look(b);
}

/// Is this tab showing Reader mode?
pub fn in_reader(b: &Browser, id: TabId) -> bool {
    b.webs.get(&id).is_some_and(|w| web::uri(w).starts_with("volant://reader"))
}

/// Shows the page's article in Reader, or goes back to the page.
///
/// The page as it is after its scripts ran is parsed by Volant's own HTML
/// parser on a thread, then shown in its place.
pub fn toggle_reader(b: &mut Browser) {
    let Some(id) = b.tabs.active else { return };
    let url = b.tabs.get(id).map(|t| t.url.clone()).unwrap_or_default();
    if in_reader(b, id) {
        return web::load(b, id, &url);
    }
    let Some(w) = b.webs.get(&id).filter(|_| url.starts_with("http")) else { return beep(b) };
    web::ask(w, "document.documentElement.outerHTML", move |html| {
        std::thread::spawn(move || {
            let article = html.and_then(|h| volant_core::reader::extract(&h, &url));
            super::on_main(move || {
                with(move |b| {
                    let Some(a) = article else { return beep(b) };
                    // Only if the person is still on that page.
                    if b.tabs.active == Some(id) && b.tabs.get(id).is_some_and(|t| t.url == url) {
                        let page = reader_page(b, &a, &url);
                        web::load_page(b, id, &page, &stand_in("reader", &url));
                    }
                })
            });
        });
    });
}

pub fn beep(b: &Browser) {
    unsafe { gtk_widget_error_bell(b.window) };
}

pub fn back(b: &mut Browser) {
    if let Some(w) = active_web(b) {
        unsafe { webkit_web_view_go_back(w.view.ptr()) };
    }
}

pub fn forward(b: &mut Browser) {
    if let Some(w) = active_web(b) {
        unsafe { webkit_web_view_go_forward(w.view.ptr()) };
    }
}

pub fn reload_or_stop(b: &mut Browser) {
    match active_web(b).filter(|w| unsafe { webkit_web_view_is_loading(w.view.ptr()) } != 0) {
        Some(w) => unsafe { webkit_web_view_stop_loading(w.view.ptr()) },
        None => reload(b, false),
    }
}

pub fn reload(b: &mut Browser, hard: bool) {
    let Some(id) = b.tabs.active else { return };
    let Some(w) = b.webs.get(&id) else { return };
    // An error page is tried again at the address it stands in for.
    if w.failed.is_some() {
        let url = b.tabs.get(id).map(|t| t.url.clone()).unwrap_or_default();
        return web::load(b, id, &url);
    }
    if w.page.is_some() {
        return pages::reopen(b, id);
    }
    unsafe { if hard { webkit_web_view_reload_bypass_cache(w.view.ptr()) } else { webkit_web_view_reload(w.view.ptr()) } }
}

pub fn zoom(b: &mut Browser, step: i32) {
    if let Some(w) = active_web(b) {
        unsafe {
            let z = if step == 0 { 1.0 } else { (webkit_web_view_get_zoom_level(w.view.ptr()) + 0.1 * step as f64).clamp(0.5, 3.0) };
            webkit_web_view_set_zoom_level(w.view.ptr(), (z * 10.0).round() / 10.0);
        }
    }
}

pub fn print(b: &mut Browser) {
    if active_web(b).is_some_and(|w| w.page.is_some()) {
        return beep(b);
    }
    if let Some(w) = active_web(b) {
        let (op, window) = (Obj::own(unsafe { webkit_print_operation_new(w.view.ptr()) }), b.window);
        // The dialog runs a loop of its own, so not while the state is in use.
        super::later(move || {
            unsafe { webkit_print_operation_run_dialog(op.ptr(), window) };
        });
    }
}

pub fn inspect(b: &mut Browser) {
    if active_web(b).is_some_and(|w| w.page.is_some()) {
        return beep(b);
    }
    if let Some(w) = active_web(b) {
        unsafe { webkit_web_inspector_show(webkit_web_view_get_inspector(w.view.ptr())) };
    }
}

pub fn toggle_sidebar(b: &mut Browser) {
    ui::toggle_sidebar(b);
}

pub fn toggle_pin(b: &mut Browser, id: TabId) {
    let pinned = b.tabs.get(id).is_some_and(|t| t.pinned);
    b.tabs.set_pinned(id, !pinned);
    ui::sync_tabs(b);
}

pub fn select_index(b: &mut Browser, i: usize) {
    // Ctrl+9 always means the last tab, like every other browser.
    let tab = if i >= 8 { b.tabs.here().last() } else { b.tabs.here().nth(i) };
    if let Some(id) = tab.map(|t| t.id) {
        select(b, id);
    }
}

pub fn cycle(b: &mut Browser, delta: isize) {
    if let Some(id) = b.tabs.neighbor(delta) {
        select(b, id);
    }
}

pub fn reveal_download(b: &mut Browser) {
    if let Some(dir) = b.downloads.iter().rev().find(|d| !d.failed).and_then(|d| d.path.parent()) {
        system::open_with_desktop(&format!("file://{}", dir.to_string_lossy()));
    }
}

pub fn save_session(b: &mut Browser) {
    if b.session_dirty {
        b.tabs.to_session().save(&b.paths.session);
        b.session_dirty = false;
    }
}
