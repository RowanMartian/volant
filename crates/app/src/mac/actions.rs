//! What the browser does: open, select, close, navigate. Called from clicks,
//! menus and keyboard shortcuts alike.

use super::command::{self, Mode};
use super::views::{Click, Kind};
use super::{anim, find, jet, ns, switcher, theme, ui, web, with, Browser};
use crate::shared::places::PLACES;
use crate::shared::{flights, instant, logins, sleep, spaces};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{sel, MainThreadOnly};
use objc2_app_kit::{NSMenu, NSMenuItem, NSWorkspace};
use objc2_foundation::{NSArray, NSError, NSURL};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration};
use volant_core::store::Session;
use volant_core::tabs::{SpaceId, TabId, PRIVATE};

pub const NEWTAB: &str = "volant://newtab";

/// A click on one of the sidebar's (or a panel's) clickable views.
pub fn hit(kind: Kind, data: u64, click: Click) {
    with(move |b| {
        // A name that isn't finished is dropped.
        if kind != Kind::Panel {
            switcher::named(b);
        }
        answer(b, kind, data);
        press(b, kind, data, click);
    });
}

/// The picture on a pressed button moves a little.
fn answer(b: &Browser, kind: Kind, data: u64) {
    use anim::Press;
    let ui = &b.ui;
    match kind {
        Kind::NewTab => anim::press(&ui.new_tab_icon, Press::Quarter),
        Kind::Settings => anim::press(&ui.settings.img, Press::Round),
        Kind::Shield => anim::press(&ui.shield.img, Press::Dip),
        Kind::Reader => anim::press(&ui.reader.img, Press::Dip),
        Kind::Key => anim::press(&ui.key.img, Press::Dip),
        Kind::Place => anim::press(&ui.places[(data as usize).min(2)].img, Press::Dip),
        _ => {}
    }
}

fn press(b: &mut Browser, kind: Kind, data: u64, click: Click) {
    match (kind, click) {
        (Kind::Tab, Click::Primary) => select(b, data),
        (Kind::Tab, Click::Middle) | (Kind::CloseTab, _) => close_tab(b, data),
        (Kind::NewTab, _) => new_tab(b),
        (Kind::Address, _) => {
            let url = current_url(b);
            command::open(b, Mode::Current, &url);
        }
        (Kind::Back, _) => back(b),
        (Kind::Forward, _) => forward(b),
        (Kind::Reload, _) => reload_or_stop(b),
        (Kind::Settings, _) => open_or_switch(b, "volant://settings"),
        (Kind::Sidebar, _) => toggle_sidebar(b),
        (Kind::Suggestion, _) => command::choose(b, data as usize, false),
        (Kind::Scrim, _) => command::close(b),
        (Kind::Downloads, _) => reveal_download(b),
        (Kind::Reader, _) => toggle_reader(b),
        (Kind::Update, _) => {
            if !b.update.installing {
                super::later(super::updater::offer);
            }
        }
        (Kind::ShowSidebar, _) => toggle_sidebar(b),
        (Kind::Shield, _) => {
            if b.settings.ublock {
                super::blocking::toggle_site(b);
            } else {
                open_or_switch(b, "volant://blocker");
            }
        }
        (Kind::Key, _) => super::later(use_key),
        (Kind::Space, Click::Primary) => spaces::go(b, data as SpaceId),
        (Kind::AddSpace, _) => switcher::name(b, None),
        (Kind::ClosePrivate, _) => spaces::close_private(b),
        (Kind::Place, _) => open_or_switch(b, PLACES[(data as usize).min(2)].url),
        (Kind::Cover, _) => sleep::uncover(b),
        (Kind::FindPrev, _) => find::step(b, true),
        (Kind::FindNext, _) => find::step(b, false),
        (Kind::FindClose, _) => find::close(b),
        _ => {}
    }
}

pub fn current_url(b: &Browser) -> String {
    b.tabs.active_tab().map(|t| t.url.clone()).filter(|u| u != NEWTAB).unwrap_or_default()
}

/// Tab context menu (right-click on a tab).
pub fn tab_menu(id: TabId) -> Option<Retained<NSMenu>> {
    super::try_with(|b| {
        let pinned = b.tabs.get(id)?.pinned;
        let menu = NSMenu::new(b.mtm);
        let items: [(&str, u64); 5] = [
            (if pinned { "Unpin Tab" } else { "Pin Tab" }, 0),
            ("Duplicate Tab", 1),
            ("Copy Link", 4),
            ("Close Tab", 2),
            ("Close Other Tabs", 3),
        ];
        for (title, op) in items {
            if op == 2 {
                menu.addItem(&NSMenuItem::separatorItem(b.mtm));
            }
            let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(b.mtm), &ns(title), Some(sel!(tabMenu:)), &ns("")) };
            unsafe { item.setTarget(Some(&b.delegate as &AnyObject)) };
            item.setTag((id * 32 + op) as isize);
            menu.addItem(&item);
        }
        menu.addItem(&NSMenuItem::separatorItem(b.mtm));
        for (i, (_, words)) in spaces::elsewhere(b, id).into_iter().enumerate() {
            let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(b.mtm), &ns(&words), Some(sel!(tabMenu:)), &ns("")) };
            unsafe { item.setTarget(Some(&b.delegate as &AnyObject)) };
            item.setTag((id * 32 + 8 + i as u64) as isize);
            menu.addItem(&item);
        }
        Some(menu)
    })
    .flatten()
}

/// Right-click on the shield.
pub fn shield_menu() -> Option<Retained<NSMenu>> {
    super::try_with(|b| {
        let menu = NSMenu::new(b.mtm);
        for (title, tag) in [("Block Element…", 1isize), ("Blocker Settings…", 2)] {
            let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(b.mtm), &ns(title), Some(sel!(shieldMenu:)), &ns("")) };
            unsafe { item.setTarget(Some(&b.delegate as &AnyObject)) };
            item.setTag(tag);
            menu.addItem(&item);
        }
        menu
    })
}

/// The key beside the address: fills in the password, or asks which.
fn use_key() {
    let made = super::try_with(|b| {
        let all = logins::choices(b);
        if all.len() < 2 {
            logins::fill(b, 0);
            return None;
        }
        let menu = NSMenu::new(b.mtm);
        for (i, l) in all.iter().enumerate() {
            let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(b.mtm), &ns(&logins::words(l)), Some(sel!(loginMenu:)), &ns("")) };
            unsafe { item.setTarget(Some(&b.delegate as &AnyObject)) };
            item.setTag(i as isize);
            menu.addItem(&item);
        }
        Some((menu, b.ui.key.hit.clone()))
    });
    if let Some((menu, under)) = made.flatten() {
        pop_up(&menu, &under);
    }
}

fn pop_up(menu: &NSMenu, under: &objc2_app_kit::NSView) {
    let at = objc2_foundation::NSPoint::new(0.0, under.bounds().size.height + 4.0);
    menu.popUpMenuPositioningItem_atLocation_inView(None, at, Some(under));
}

/// Right-click on Mail, Notes or the Vault.
pub fn place_menu(i: u64) -> Option<Retained<NSMenu>> {
    super::try_with(|b| {
        let menu = NSMenu::new(b.mtm);
        let words = format!("Remove {} From Here", PLACES[i as usize].name);
        let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(b.mtm), &ns(&words), Some(sel!(placeMenu:)), &ns("")) };
        unsafe { item.setTarget(Some(&b.delegate as &AnyObject)) };
        item.setTag(i as isize);
        menu.addItem(&item);
        menu
    })
}

/// Right-click on one of the switcher's places.
pub fn space_menu(space: u64) -> Option<Retained<NSMenu>> {
    super::try_with(|b| {
        let menu = NSMenu::new(b.mtm);
        let open = b.tabs.list.iter().any(|t| t.space == PRIVATE);
        let items: &[(&str, u64)] = match space as SpaceId {
            PRIVATE if open => &[("New Private Tab", 0), ("Close Private Tabs", 1)],
            PRIVATE => &[("New Private Tab", 0)],
            0 => &[("Rename…", 2)],
            _ => &[("Rename…", 2), ("Delete…", 3)],
        };
        for (title, op) in items {
            let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(b.mtm), &ns(title), Some(sel!(spaceMenu:)), &ns("")) };
            unsafe { item.setTarget(Some(&b.delegate as &AnyObject)) };
            item.setTag((space * 8 + op) as isize);
            menu.addItem(&item);
        }
        menu
    })
}

pub fn space_menu_action(b: &mut Browser, tag: isize) {
    let (id, op) = ((tag as u64 / 8) as SpaceId, tag as u64 % 8);
    match op {
        0 => spaces::private(b),
        1 => spaces::close_private(b),
        2 => switcher::name(b, Some(id)),
        _ => spaces::ask_remove(b, id),
    }
}

pub fn shield_menu_action(b: &mut Browser, tag: isize) {
    match tag {
        1 => super::blocking::pick_element(b),
        _ => open_or_switch(b, "volant://blocker"),
    }
}

pub fn tab_menu_action(b: &mut Browser, tag: isize) {
    let (id, op) = ((tag as u64) / 32, (tag as u64) % 32);
    match op {
        0 => toggle_pin(b, id),
        1 => sleep::duplicate(b, id),
        2 => close_tab(b, id),
        3 => {
            let others: Vec<TabId> = b.tabs.here().filter(|t| t.id != id && !t.pinned).map(|t| t.id).collect();
            for o in others {
                close_tab(b, o);
            }
        }
        4 => {
            if let Some(url) = b.tabs.get(id).map(|t| t.url.clone()) {
                super::system::copy_text(b, &url);
            }
        }
        i @ 8.. => {
            if let Some((to, _)) = spaces::elsewhere(b, id).get(i as usize - 8) {
                spaces::send(b, id, *to);
            }
        }
        _ => {}
    }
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
    }
    ui::sync_tabs(b);
    ui::scroll_to_active(b);
    id
}

/// ⌘T: a fresh tab, its search field ready to type in.
pub fn new_tab(b: &mut Browser) {
    command::close(b);
    let current = b.tabs.active_tab().filter(|t| t.url == NEWTAB).map(|t| t.id);
    match current.and_then(|id| b.webs.get(&id)) {
        // Already on a new tab: just put the cursor in its search field.
        Some(w) => {
            b.window.makeFirstResponder(Some(&w.web));
            unsafe { w.web.evaluateJavaScript_completionHandler(&ns("window.volantFocus && volantFocus()"), None) };
        }
        None => {
            open_tab(b, NEWTAB, true);
        }
    }
}

pub fn open_or_switch(b: &mut Browser, url: &str) {
    if let Some(id) = b.tabs.showing(url) {
        select(b, id);
        if url.contains('#') {
            web::load(b, id, url);
        }
    } else {
        open_tab(b, url, true);
    }
}

/// A link from another app.
pub fn open_external(b: &mut Browser, url: &str) {
    b.tabs.leave_private();
    open_tab(b, url, true);
    b.window.makeKeyAndOrderFront(None);
}

/// Brings a tab to the front, waking it if it was asleep.
pub fn select(b: &mut Browser, id: TabId) {
    if b.tabs.get(id).is_none() {
        return;
    }
    let changes = b.tabs.active != Some(id);
    if let Some(prev) = b.tabs.active.filter(|&p| p != id) {
        if let Some(w) = b.webs.get(&prev) {
            w.web.removeFromSuperview();
        }
        jet::front_changed(b);
    }
    let woken = if b.webs.contains_key(&id) { None } else { sleep::wake(b, id) };
    let Some(web) = b.webs.get(&id).map(|w| w.web.clone()) else { return };
    b.tabs.select(id, super::now());
    if changes {
        flights::front_changed(b);
    }
    theme::follow(b);
    web.setFrame(b.ui.content.bounds());
    b.ui.content.addSubview(&web);
    sleep::front_changed(b);
    if let Some(kept) = woken {
        sleep::cover(b, id, &kept);
    }
    find::page_changed(b);
    if !command::is_open(b) {
        b.window.makeFirstResponder(Some(&web));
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
    web::release(b, id);
    let next = b.tabs.close(id);
    match next {
        // Closing a background tab leaves the front one exactly as it is.
        Some(n) if was_front => select(b, n),
        Some(_) => {}
        None => {
            open_tab(b, NEWTAB, true);
        }
    }
    spaces::closed(b);
    ui::sync_tabs(b);
}

pub fn close_current(b: &mut Browser) {
    if command::is_open(b) {
        command::close(b);
        return;
    }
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
pub fn adopt_popup(b: &mut Browser, opener: Option<TabId>, config: &WKWebViewConfiguration, url: &str) -> Retained<WKWebView> {
    let space = opener.and_then(|id| b.tabs.get(id)).map_or(b.tabs.space(), |t| t.space);
    let id = b.tabs.open(url, "", false, true, super::now());
    if let Some(t) = b.tabs.get_mut(id) {
        t.space = space;
    }
    let web = web::create(b, id, Some(config));
    let b_ptr = id;
    if space == b.tabs.space() {
        super::later(move || with(move |b| select(b, b_ptr)));
    }
    ui::sync_tabs(b);
    web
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
    let Some(web) = b.webs.get(&id).map(|w| w.web.clone()) else {
        // Asleep: waking it loads the new address.
        select(b, id);
        return;
    };
    web::load(b, id, url);
    b.window.makeFirstResponder(Some(&web));
    ui::update_row(b, id);
    ui::update_chrome(b);
    flights::look(b);
}

/// Is this tab showing Reader mode?
pub fn in_reader(b: &Browser, id: TabId) -> bool {
    b.webs.get(&id).and_then(|w| unsafe { w.web.URL() }).and_then(|u| u.absoluteString()).map(|s| s.to_string().starts_with("volant://reader")).unwrap_or(false)
}

/// ⇧⌘R: shows the page's article in Reader, or goes back to the page.
///
/// The page's live DOM (after its scripts ran) is parsed by Volant's own HTML
/// parser on a background thread, then shown as a new history entry, so Back
/// returns to the original page.
pub fn toggle_reader(b: &mut Browser) {
    let Some(id) = b.tabs.active else { return };
    let Some(web) = b.webs.get(&id).map(|w| w.web.clone()) else { return };
    if in_reader(b, id) {
        unsafe { web.goBack() };
        return;
    }
    let url = b.tabs.get(id).map(|t| t.url.clone()).unwrap_or_default();
    if !url.starts_with("http") {
        beep();
        return;
    }
    let block = RcBlock::new(move |res: *mut AnyObject, _e: *mut NSError| {
        let Some(html) = unsafe { res.as_ref() }.and_then(|o| o.downcast_ref::<objc2_foundation::NSString>()).map(|s| s.to_string()) else {
            beep();
            return;
        };
        let url = url.clone();
        std::thread::spawn(move || {
            let article = volant_core::reader::extract(&html, &url);
            super::on_main(move || {
                with(move |b| {
                    let Some(a) = article else { return beep() };
                    // Only if the user is still on that page.
                    if b.tabs.active != Some(id) || b.tabs.get(id).map(|t| t.url != url).unwrap_or(true) {
                        return;
                    }
                    let page = crate::shared::pages::reader_page(b, &a, &url);
                    if let Some(w) = b.webs.get(&id) {
                        let base = NSURL::URLWithString(&ns(&crate::shared::pages::stand_in("reader", &url)));
                        unsafe { w.web.loadHTMLString_baseURL(&ns(&page), base.as_deref()) };
                    }
                });
            });
        });
    });
    unsafe { web.evaluateJavaScript_completionHandler(&ns("document.documentElement.outerHTML"), Some(&block)) };
}

fn beep() {
    objc2_app_kit::NSBeep();
}

fn active_web(b: &Browser) -> Option<Retained<WKWebView>> {
    b.tabs.active.and_then(|id| b.webs.get(&id)).map(|w| w.web.clone())
}

pub fn back(b: &mut Browser) {
    if let Some(w) = active_web(b) {
        unsafe { w.goBack() };
        anim::press(&b.ui.back.img, anim::Press::Left);
    }
}

pub fn forward(b: &mut Browser) {
    if let Some(w) = active_web(b) {
        unsafe { w.goForward() };
        anim::press(&b.ui.forward.img, anim::Press::Right);
    }
}

pub fn reload_or_stop(b: &mut Browser) {
    if let Some(w) = active_web(b) {
        unsafe {
            if w.isLoading() {
                w.stopLoading();
            } else {
                w.reload();
            }
        }
    }
}

pub fn reload(b: &mut Browser, hard: bool) {
    if let Some(w) = active_web(b) {
        unsafe {
            if hard {
                w.reloadFromOrigin();
            } else {
                w.reload();
            }
        }
    }
}

pub fn stop(b: &mut Browser) {
    if let Some(w) = active_web(b) {
        unsafe { w.stopLoading() };
    }
}

pub fn zoom(b: &mut Browser, step: i32) {
    if let Some(w) = active_web(b) {
        unsafe {
            let z = if step == 0 { 1.0 } else { (w.pageZoom() + 0.1 * step as f64).clamp(0.5, 3.0) };
            w.setPageZoom((z * 10.0).round() / 10.0);
        }
    }
}

pub fn toggle_sidebar(b: &mut Browser) {
    b.settings.sidebar = !b.settings.sidebar;
    b.settings.save(&b.paths.settings);
    ui::layout(b);
}

pub fn toggle_pin(b: &mut Browser, id: TabId) {
    let pinned = b.tabs.get(id).map(|t| t.pinned).unwrap_or(false);
    b.tabs.set_pinned(id, !pinned);
    ui::sync_tabs(b);
}

pub fn select_index(b: &mut Browser, i: usize) {
    // ⌘9 always means the last tab, like every other browser.
    let id = if i >= 8 { b.tabs.here().last() } else { b.tabs.here().nth(i) }.map(|t| t.id);
    if let Some(id) = id {
        select(b, id);
    }
}

pub fn cycle(b: &mut Browser, delta: isize) {
    if let Some(id) = b.tabs.neighbor(delta) {
        select(b, id);
    }
}

fn reveal_download(b: &mut Browser) {
    let Some(d) = b.downloads.iter().rev().find(|d| d.done || !d.failed) else { return };
    if d.path.as_os_str().is_empty() {
        return;
    }
    let url = NSURL::fileURLWithPath(&ns(&d.path.to_string_lossy()));
    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
}

pub fn save_session(b: &mut Browser) {
    if b.session_dirty {
        b.tabs.to_session().save(&b.paths.session);
        b.session_dirty = false;
    }
}
