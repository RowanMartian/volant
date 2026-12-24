//! The window: a sidebar with the address, tabs and buttons, and the page
//! beside it. The same layout as on the Mac, made of GTK widgets.

use super::command::{self, Mode};
use super::ffi::*;
use super::icons::{self, Icon};
use super::{actions, blocking, later, system, web, with, Browser};
use crate::shared::palette::{tile, TILE_COLORS};
use crate::shared::{logins, sleep, spaces};
use crate::shared::suggest::{self, tab_title, Mark};
use std::ffi::{c_double, c_int};
use volant_core::omnibox;
use volant_core::tabs::{Kept, TabId};

const SIDEBAR_W: i32 = 252;
const START: c_int = 1;

pub struct Row {
    id: TabId,
    root: P,
    icon: SiteIcon,
    title: P,
    pin: P,
}

pub struct Ui {
    window: P,
    /// Everything, with the command bar over it.
    pub root: P,
    sidebar: P,
    /// The row across the top while the sidebar is hidden.
    strip: P,
    /// The page's place, with the find bar and questions over it.
    pub stage: P,
    pub stack: P,
    /// A waking tab's picture, over its page until that's back.
    cover: P,
    progress: P,
    back: P,
    forward: P,
    reload: P,
    reload_icon: P,
    address: P,
    address_icon: P,
    address_text: P,
    /// Fills in a password the system has for this page.
    key: P,
    shield: P,
    shield_icon: P,
    reader: P,
    /// Which space is in front, and the way to the others.
    space: P,
    space_icon: P,
    space_name: P,
    scroll: P,
    list: P,
    rows: Vec<Row>,
    downloads: P,
    downloads_text: P,
    question: P,
    question_text: P,
    answers: Vec<P>,
    /// Questions waiting for an answer, the one shown first.
    asked: Vec<Question>,
    /// A page (a video, say) has the whole window.
    page_full: bool,
}

struct Question {
    text: String,
    words: Vec<&'static str>,
    then: Box<dyn FnOnce(&mut Browser, usize)>,
}

/// What a button in the window does.
#[derive(Clone, Copy)]
#[repr(u8)]
enum Do {
    Back,
    Forward,
    Reload,
    Address,
    Shield,
    Reader,
    NewTab,
    Space,
    Settings,
    Sidebar,
    Downloads,
    Key,
}
const DOS: [Do; 12] =
    [Do::Back, Do::Forward, Do::Reload, Do::Address, Do::Shield, Do::Reader, Do::NewTab, Do::Space, Do::Settings, Do::Sidebar, Do::Downloads, Do::Key];

unsafe extern "C" fn clicked(_: P, data: P) {
    let what = DOS[data as usize];
    with(move |b| match what {
        Do::Back => actions::back(b),
        Do::Forward => actions::forward(b),
        Do::Reload => actions::reload_or_stop(b),
        Do::Address => {
            let url = actions::current_url(b);
            command::open(b, Mode::Current, &url);
        }
        Do::Shield if b.settings.ublock => blocking::toggle_site(b),
        Do::Shield => actions::open_or_switch(b, "volant://blocker"),
        Do::Reader => actions::toggle_reader(b),
        Do::NewTab => actions::new_tab(b),
        Do::Space => {
            let items = spaces::menu(b);
            let items: Vec<(&str, u64)> = items.iter().map(|(s, n)| (s.as_str(), *n)).collect();
            menu(b.ui.space, &items, space_chosen, 0);
        }
        Do::Settings => actions::open_or_switch(b, "volant://settings"),
        Do::Sidebar => actions::toggle_sidebar(b),
        Do::Downloads => actions::reveal_download(b),
        Do::Key => {
            let all = logins::choices(b);
            if all.len() == 1 {
                return logins::fill(b, 0);
            }
            let words: Vec<String> = all.iter().map(logins::words).collect();
            let items: Vec<(&str, u64)> = words.iter().enumerate().map(|(i, w)| (w.as_str(), i as u64)).collect();
            menu(b.ui.key, &items, login_chosen, 0);
        }
    });
}

pub fn class(w: P, name: &str) {
    unsafe { gtk_widget_add_css_class(w, c(name).as_ptr()) };
}

fn set_class(w: P, name: &str, on: bool) {
    unsafe { if on { gtk_widget_add_css_class(w, c(name).as_ptr()) } else { gtk_widget_remove_css_class(w, c(name).as_ptr()) } }
}

pub fn show(w: P, on: bool) {
    unsafe { gtk_widget_set_visible(w, on as c_int) };
}

/// A button holding `child`. It doesn't take the focus from the page when clicked.
fn button(child: P, tip: &str) -> P {
    unsafe {
        let b = gtk_button_new();
        gtk_button_set_child(b, child);
        gtk_widget_set_focus_on_click(b, 0);
        gtk_widget_set_valign(b, icons::CENTER);
        if !tip.is_empty() {
            gtk_widget_set_tooltip_text(b, c(tip).as_ptr());
        }
        b
    }
}

pub fn icon_button(icon: P, tip: &str) -> P {
    let b = button(icon, tip);
    class(b, "icon");
    b
}

/// A line of text that ends in … where it doesn't fit.
pub fn label(t: &str) -> P {
    unsafe {
        let l = gtk_label_new(c(t).as_ptr());
        gtk_label_set_ellipsize(l, 3);
        gtk_label_set_xalign(l, 0.0);
        gtk_widget_set_hexpand(l, 1);
        l
    }
}

/// A site's icon, or a coloured tile with its first letter.
pub struct SiteIcon {
    pub root: P,
    image: P,
    letter: P,
}

impl SiteIcon {
    pub fn new(px: i32) -> Self {
        unsafe {
            let root = gtk_overlay_new();
            gtk_widget_set_valign(root, icons::CENTER);
            let image = gtk_image_new();
            gtk_image_set_pixel_size(image, px);
            let letter = gtk_label_new(c"".as_ptr());
            class(letter, "letter");
            gtk_overlay_set_child(root, image);
            gtk_overlay_add_overlay(root, letter);
            Self { root, image, letter }
        }
    }

    pub fn set(&self, b: &Browser, url: &str) {
        let host = omnibox::host(url);
        let icon = if omnibox::is_internal(url) { app_icon() } else { b.icons.get(host).map(|i| i.0) };
        unsafe {
            gtk_image_set_from_paintable(self.image, icon.unwrap_or(NULL));
            show(self.letter, icon.is_none());
            if icon.is_none() {
                let ch = host.chars().find(|c| c.is_alphanumeric()).map_or("•".into(), |c| c.to_uppercase().to_string());
                gtk_label_set_text(self.letter, c(&ch).as_ptr());
                // One class per tile colour (see `tile_css`).
                for i in 0..8 {
                    set_class(self.letter, &format!("tile{i}"), i == tile(host));
                }
            }
        }
    }
}

/// The colours of the letter tiles, which are the same in light and dark.
fn tile_css() -> String {
    TILE_COLORS.iter().enumerate().map(|(i, c)| format!("window.volant .letter.tile{i} {{ background-color: #{c:06x}; }}\n")).collect()
}

fn app_icon() -> Option<P> {
    thread_local!(static ICON: Option<Obj> = unsafe {
        let png = include_bytes!("../../../../assets/icon-64.png");
        let bytes = g_bytes_new(png.as_ptr(), png.len());
        let t = gdk_texture_new_from_bytes(bytes, std::ptr::null_mut());
        g_bytes_unref(bytes);
        Obj::take(t)
    });
    ICON.with(|i| i.as_ref().map(|i| i.0))
}

/// The window's own buttons, wherever the desktop puts them.
fn window_controls(row: P) {
    unsafe {
        gtk_box_append(row, gtk_window_controls_new(0));
        gtk_box_append(row, gtk_window_controls_new(1));
    }
}

impl Ui {
    pub fn build(window: P) -> Self {
        unsafe {
            let p = gtk_css_provider_new();
            gtk_css_provider_load_from_data(p, c(&tile_css()).as_ptr(), -1);
            gtk_style_context_add_provider_for_display(gdk_display_get_default(), p, 701);
            class(window, "volant");
            gtk_window_set_title(window, c"Volant".as_ptr());
            gtk_window_set_icon_name(window, c(super::APP_ID).as_ptr());
            gtk_window_set_default_size(window, 1320, 860);
            // No title bar: the sidebar's top row does its work.
            let none = gtk_box_new(0, 0);
            show(none, false);
            gtk_window_set_titlebar(window, none);
            let hook = |w: P, what: Do| {
                on(w, "clicked", clicked as *const (), what as u64);
                w
            };

            let root = gtk_overlay_new();
            let across = gtk_box_new(0, 0);
            gtk_overlay_set_child(root, across);
            gtk_window_set_child(window, root);

            let sidebar = gtk_box_new(1, 0);
            class(sidebar, "side");
            // As wide as it is, whatever the labels in it would like.
            gtk_widget_set_hexpand(sidebar, 0);
            gtk_widget_set_size_request(sidebar, SIDEBAR_W, -1);
            gtk_box_append(across, sidebar);

            // The top row moves the window, like a title bar.
            let handle = gtk_window_handle_new();
            let top = gtk_box_new(0, 2);
            class(top, "toprow");
            window_controls(top);
            let gap = gtk_box_new(0, 0);
            gtk_widget_set_hexpand(gap, 1);
            gtk_box_append(top, gap);
            let back = hook(icon_button(icons::new(Icon::Back, 16), "Back (Alt+Left)"), Do::Back);
            let forward = hook(icon_button(icons::new(Icon::Forward, 16), "Forward (Alt+Right)"), Do::Forward);
            let reload_icon = icons::new(Icon::Reload, 15);
            let reload = hook(icon_button(reload_icon, "Reload (Ctrl+R)"), Do::Reload);
            for w in [back, forward, reload] {
                gtk_box_append(top, w);
            }
            gtk_window_handle_set_child(handle, top);
            gtk_box_append(sidebar, handle);

            let pill = gtk_box_new(0, 0);
            class(pill, "address");
            let inner = gtk_box_new(0, 8);
            let address_icon = icons::new(Icon::Search, 14);
            let address_text = label("");
            // It takes the room there is, and asks for none: the sidebar keeps its width.
            gtk_label_set_max_width_chars(address_text, 1);
            gtk_box_append(inner, address_icon);
            gtk_box_append(inner, address_text);
            let address = hook(button(inner, "Search or enter an address (Ctrl+L)"), Do::Address);
            class(address, "go");
            gtk_widget_set_hexpand(address, 1);
            let shield_icon = icons::new(Icon::ShieldOn, 16);
            let shield = hook(icon_button(shield_icon, ""), Do::Shield);
            on_right_click(shield, 0, shield_pressed);
            let reader = hook(icon_button(icons::new(Icon::Reader, 14), "Show Reader (Ctrl+Alt+R)"), Do::Reader);
            let key = hook(icon_button(icons::new(Icon::Key, 16), "Fill in your password"), Do::Key);
            for w in [address, key, shield, reader] {
                gtk_box_append(pill, w);
            }
            gtk_box_append(sidebar, pill);

            let row = gtk_box_new(0, 9);
            gtk_box_append(row, icons::new(Icon::Plus, 15));
            gtk_box_append(row, label("New Tab"));
            let new_tab = hook(button(row, "New Tab (Ctrl+T)"), Do::NewTab);
            class(new_tab, "newtab");
            gtk_widget_set_hexpand(new_tab, 1);
            let inner = gtk_box_new(0, 0);
            let (space_icon, space_name) = (icons::new(Icon::Spaces, 15), label(""));
            gtk_label_set_max_width_chars(space_name, 14);
            gtk_widget_set_hexpand(space_name, 0);
            gtk_box_append(inner, space_icon);
            gtk_box_append(inner, space_name);
            let space = hook(button(inner, "Spaces and private tabs"), Do::Space);
            class(space, "space");
            let line = gtk_box_new(0, 0);
            gtk_box_append(line, new_tab);
            gtk_box_append(line, space);
            gtk_box_append(sidebar, line);

            let scroll = gtk_scrolled_window_new();
            gtk_scrolled_window_set_policy(scroll, 2, 1);
            gtk_widget_set_vexpand(scroll, 1);
            let view = gtk_viewport_new(NULL, NULL);
            let list = gtk_box_new(1, 0);
            gtk_viewport_set_child(view, list);
            gtk_viewport_set_scroll_to_focus(view, 0);
            gtk_scrolled_window_set_child(scroll, view);
            gtk_box_append(sidebar, scroll);

            let footer = gtk_box_new(0, 4);
            class(footer, "footer");
            gtk_box_append(footer, hook(icon_button(icons::new(Icon::Gear, 16), "Settings (Ctrl+,)"), Do::Settings));
            let downloads_text = label("");
            let downloads = hook(button(downloads_text, "Show in folder"), Do::Downloads);
            class(downloads, "downloads");
            let middle = gtk_box_new(0, 0);
            gtk_widget_set_hexpand(middle, 1);
            gtk_box_append(middle, downloads);
            gtk_widget_set_hexpand(downloads, 1);
            show(downloads, false);
            gtk_box_append(footer, middle);
            gtk_box_append(footer, hook(icon_button(icons::new(Icon::Sidebar, 16), "Hide Sidebar (Ctrl+S)"), Do::Sidebar));
            gtk_box_append(sidebar, footer);

            let right = gtk_box_new(1, 0);
            gtk_widget_set_hexpand(right, 1);
            gtk_box_append(across, right);
            let strip = gtk_window_handle_new();
            let bar = gtk_box_new(0, 4);
            class(bar, "toprow");
            gtk_widget_set_valign(bar, icons::CENTER);
            gtk_box_append(bar, hook(icon_button(icons::new(Icon::Sidebar, 16), "Show Sidebar (Ctrl+S)"), Do::Sidebar));
            let gap = gtk_box_new(0, 0);
            gtk_widget_set_hexpand(gap, 1);
            gtk_box_append(bar, gap);
            window_controls(bar);
            gtk_window_handle_set_child(strip, bar);
            class(strip, "strip");
            gtk_box_append(right, strip);

            let stage = gtk_overlay_new();
            class(stage, "stage");
            gtk_widget_set_overflow(stage, 1);
            gtk_widget_set_vexpand(stage, 1);
            gtk_box_append(right, stage);
            let stack = gtk_stack_new();
            gtk_overlay_set_child(stage, stack);
            let cover = gtk_picture_new();
            gtk_picture_set_can_shrink(cover, 1);
            gtk_picture_set_content_fit(cover, 0);
            // Whatever's done to it is meant for the page: that's shown then.
            let click = gtk_gesture_click_new();
            gtk_gesture_single_set_button(click, 0);
            on(click, "pressed", cover_pressed as *const (), 0);
            gtk_widget_add_controller(cover, click);
            let wheel = gtk_event_controller_scroll_new(3);
            on(wheel, "scroll", cover_scrolled as *const (), 0);
            gtk_widget_add_controller(cover, wheel);
            show(cover, false);
            gtk_overlay_add_overlay(stage, cover);
            let progress = gtk_box_new(0, 0);
            class(progress, "loadbar");
            gtk_widget_set_halign(progress, START);
            gtk_widget_set_valign(progress, START);
            gtk_widget_set_can_target(progress, 0);
            show(progress, false);
            gtk_overlay_add_overlay(stage, progress);

            let question = gtk_box_new(0, 0);
            class(question, "bar");
            gtk_widget_set_halign(question, icons::CENTER);
            gtk_widget_set_valign(question, START);
            let question_text = label("");
            class(question_text, "ask");
            gtk_box_append(question, question_text);
            show(question, false);
            gtk_overlay_add_overlay(stage, question);

            Self {
                window,
                root,
                sidebar,
                strip,
                stage,
                stack,
                cover,
                progress,
                back,
                forward,
                reload,
                reload_icon,
                address,
                address_icon,
                address_text,
                key,
                shield,
                shield_icon,
                reader,
                space,
                space_icon,
                space_name,
                scroll,
                list,
                rows: Vec::new(),
                downloads,
                downloads_text,
                question,
                question_text,
                answers: Vec::new(),
                asked: Vec::new(),
                page_full: false,
            }
        }
    }
}

/// Shows what should be showing: the sidebar, or the strip in its place, or just the page.
pub fn layout(b: &mut Browser) {
    let (full, side) = (b.ui.page_full, b.settings.sidebar);
    show(b.ui.sidebar, side && !full);
    show(b.ui.strip, !side && !full);
    set_class(b.ui.stage, "alone", !side);
    set_class(b.ui.stage, "full", full);
}

pub fn set_fullscreen_page(b: &mut Browser, on: bool) {
    b.ui.page_full = on;
    layout(b);
}

pub fn toggle_fullscreen(b: &Browser) {
    unsafe { if gtk_window_is_fullscreen(b.window) != 0 { gtk_window_unfullscreen(b.window) } else { gtk_window_fullscreen(b.window) } }
}

pub fn focus_page(b: &Browser) {
    if let Some(w) = b.tabs.active.and_then(|id| b.webs.get(&id)) {
        unsafe { gtk_widget_grab_focus(w.view.0) };
    }
}

// ---------------------------------------------------------------- tabs

fn make_row(id: TabId) -> Row {
    unsafe {
        let root = gtk_box_new(0, 8);
        class(root, "tab");
        let icon = SiteIcon::new(16);
        let title = label("");
        let pin = icons::new(Icon::Pin, 12);
        class(pin, "pin");
        let close = button(icons::new(Icon::Close, 11), "Close Tab (Ctrl+W)");
        on(close, "clicked", row_closed as *const (), id);
        for w in [icon.root, title, pin, close] {
            gtk_box_append(root, w);
        }
        let click = gtk_gesture_click_new();
        gtk_gesture_single_set_button(click, 0);
        on(click, "pressed", row_pressed as *const (), id);
        gtk_widget_add_controller(root, click);
        Row { id, root, icon, title, pin }
    }
}

unsafe extern "C" fn row_closed(_: P, data: P) {
    let id = data as usize as TabId;
    // Not while the button being clicked is still in use.
    later(move || with(move |b| actions::close_tab(b, id)));
}

unsafe extern "C" fn row_pressed(gesture: P, _n: c_int, x: c_double, _y: c_double, data: P) {
    let id = data as usize as TabId;
    let button = gtk_gesture_single_get_current_button(gesture);
    later(move || {
        with(move |b| match button {
            // The close button at the end is a click of its own.
            1 if b.tabs.get(id).is_some_and(|t| t.pinned) || x < (SIDEBAR_W - 20 - 30) as f64 => actions::select(b, id),
            2 => actions::close_tab(b, id),
            3 => tab_menu(b, id),
            _ => {}
        })
    });
}

fn fill_row(b: &Browser, r: &Row) {
    let Some(tab) = b.tabs.get(r.id) else { return };
    let title = tab_title(tab);
    unsafe {
        gtk_label_set_text(r.title, c(&title).as_ptr());
        gtk_widget_set_tooltip_text(r.root, c(&format!("{title}\n{}", omnibox::display(&tab.url))).as_ptr());
    }
    r.icon.set(b, &tab.url);
    show(r.pin, tab.pinned);
    set_class(r.root, "pinned", tab.pinned);
    set_class(r.root, "asleep", tab.asleep);
    set_class(r.root, "front", b.tabs.active == Some(r.id));
}

/// Rebuilds the tab list when tabs were added, removed or moved; otherwise just refreshes it.
pub fn sync_tabs(b: &mut Browser) {
    let same = b.ui.rows.len() == b.tabs.here().count() && b.ui.rows.iter().zip(b.tabs.here()).all(|(r, t)| r.id == t.id);
    if !same {
        unsafe {
            for r in &b.ui.rows {
                gtk_box_remove(b.ui.list, r.root);
            }
            b.ui.rows = b.tabs.here().map(|t| make_row(t.id)).collect();
            for r in &b.ui.rows {
                gtk_box_append(b.ui.list, r.root);
            }
        }
    }
    let pinned = b.tabs.here().filter(|t| t.pinned).count();
    for (i, r) in b.ui.rows.iter().enumerate() {
        set_class(r.root, "last-pin", i + 1 == pinned && pinned < b.ui.rows.len());
        fill_row(b, r);
    }
    update_chrome(b);
    super::mark_dirty(b);
}

/// Refreshes one tab's row (title, icon) without touching the rest.
pub fn update_row(b: &Browser, id: TabId) {
    if let Some(r) = b.ui.rows.iter().find(|r| r.id == id) {
        fill_row(b, r);
    }
}

/// Scrolls the tab list so the one in front shows, once it has been laid out.
pub fn scroll_to_active(_: &Browser) {
    later(|| {
        with(|b| {
            let Some(i) = b.ui.rows.iter().position(|r| Some(r.id) == b.tabs.active) else { return };
            unsafe {
                let a = gtk_scrolled_window_get_vadjustment(b.ui.scroll);
                let (top, page) = (gtk_adjustment_get_value(a), gtk_adjustment_get_page_size(a));
                let (y, h) = (i as f64 * 36.0, 36.0);
                if y < top {
                    gtk_adjustment_set_value(a, y);
                } else if y + h > top + page {
                    gtk_adjustment_set_value(a, y + h - page);
                }
            }
        })
    });
}

// ---------------------------------------------------------------- menus

type Pressed = unsafe extern "C" fn(P, c_int, c_double, c_double, P);

fn on_right_click(w: P, data: u64, f: Pressed) {
    unsafe {
        let click = gtk_gesture_click_new();
        gtk_gesture_single_set_button(click, 3);
        on(click, "pressed", f as *const (), data);
        gtk_widget_add_controller(w, click);
    }
}

/// A menu of words under `parent`. `f` gets the item's number and `data`.
fn menu(parent: P, items: &[(&str, u64)], f: unsafe extern "C" fn(P, P), data: u64) {
    unsafe extern "C" fn closed(menu: P, _: P) {
        let menu = Obj(g_object_ref(menu));
        // Once the click that closed it has been dealt with.
        super::after(0.1, move || gtk_widget_unparent(menu.0));
    }
    unsafe extern "C" fn chosen(button: P, _: P) {
        let mut w = button;
        while !w.is_null() && text(g_type_name_from_instance(w)) != "GtkPopover" {
            w = gtk_widget_get_parent(w);
        }
        if !w.is_null() {
            gtk_popover_popdown(w);
        }
    }
    unsafe {
        let pop = gtk_popover_new();
        class(pop, "menu");
        gtk_popover_set_has_arrow(pop, 0);
        gtk_popover_set_position(pop, 3);
        let col = gtk_box_new(1, 0);
        for (word, n) in items {
            let item = button(label(word), "");
            on(item, "clicked", f as *const (), data * 8 + n);
            on(item, "clicked", chosen as *const (), 0);
            gtk_box_append(col, item);
        }
        gtk_popover_set_child(pop, col);
        gtk_widget_set_parent(pop, parent);
        on(pop, "closed", closed as *const (), 0);
        gtk_popover_popup(pop);
    }
}

fn tab_menu(b: &Browser, id: TabId) {
    let (Some(r), Some(t)) = (b.ui.rows.iter().find(|r| r.id == id), b.tabs.get(id)) else { return };
    let pin = if t.pinned { "Unpin Tab" } else { "Pin Tab" };
    menu(r.root, &[(pin, 0), ("Duplicate Tab", 1), ("Copy Link", 4), ("Bookmarks", 5), ("Close Tab", 2), ("Close Other Tabs", 3)], tab_chosen, id);
}

unsafe extern "C" fn tab_chosen(_: P, data: P) {
    let (id, op) = (data as usize as u64 / 8, data as usize % 8);
    super::after(0.15, move || {
        with(move |b| {
            let url = b.tabs.get(id).map(|t| t.url.clone()).unwrap_or_default();
            match op {
                0 => actions::toggle_pin(b, id),
                1 => sleep::duplicate(b, id),
                2 => actions::close_tab(b, id),
                3 => {
                    let others: Vec<TabId> = b.tabs.here().filter(|t| t.id != id && !t.pinned).map(|t| t.id).collect();
                    others.into_iter().for_each(|o| actions::close_tab(b, o));
                }
                5 => actions::open_or_switch(b, "volant://bookmarks"),
                _ => system::copy_text(b, &url),
            }
        })
    });
}

unsafe extern "C" fn login_chosen(_: P, data: P) {
    let i = data as usize;
    super::after(0.15, move || with(move |b| logins::fill(b, i)));
}

unsafe extern "C" fn space_chosen(_: P, data: P) {
    let n = data as usize as u64;
    super::after(0.15, move || with(move |b| spaces::chosen(b, n)));
}

unsafe extern "C" fn shield_pressed(_: P, _: c_int, _: c_double, _: c_double, _: P) {
    later(|| with(|b| menu(b.ui.shield, &[("Block Element…", 0), ("Blocker Settings…", 1)], shield_chosen, 0)));
}

unsafe extern "C" fn shield_chosen(_: P, data: P) {
    let op = data as usize;
    super::after(0.15, move || with(move |b| if op == 0 { blocking::pick_element(b) } else { actions::open_or_switch(b, "volant://blocker") }));
}

// ---------------------------------------------------------------- the address and buttons

/// The address pill and back/forward/reload state for the tab in front.
pub fn update_chrome(b: &Browser) {
    let ui = &b.ui;
    let a = suggest::address(b);
    let w = b.tabs.active.and_then(|id| b.webs.get(&id));
    unsafe {
        gtk_label_set_text(ui.address_text, c(&a.text).as_ptr());
        icons::set(ui.address_icon, match a.mark {
            Mark::Search => Icon::Search,
            Mark::Secure => Icon::Lock,
            Mark::NotSecure => Icon::Warning,
            Mark::Page => Icon::Page,
        });
        set_class(ui.address, "dim", a.dim);
        let reading = b.tabs.active.is_some_and(|id| actions::in_reader(b, id));
        show(ui.reader, reading || a.web);
        set_class(ui.reader, "on", reading);
        show(ui.key, !logins::choices(b).is_empty());
        show(ui.shield, a.web && !reading);
        let on = w.is_some_and(|w| blocking::site_on(b, &w.host));
        icons::set(ui.shield_icon, if on { Icon::ShieldOn } else { Icon::ShieldOff });
        set_class(ui.shield, "off", !on);
        let tip = if !b.settings.ublock { "Blocking is off. Click for its settings." } else if on { "Blocking is on for this site. Click to turn it off here." } else { "Blocking is off for this site. Click to turn it on." };
        gtk_widget_set_tooltip_text(ui.shield, c(tip).as_ptr());
        let can = |f: unsafe extern "C" fn(P) -> c_int| w.map_or(0, |w| f(w.view.0));
        gtk_widget_set_sensitive(ui.back, can(webkit_web_view_can_go_back));
        gtk_widget_set_sensitive(ui.forward, can(webkit_web_view_can_go_forward));
        let loading = can(webkit_web_view_is_loading) != 0;
        icons::set(ui.reload_icon, if loading { Icon::Stop } else { Icon::Reload });
        gtk_widget_set_tooltip_text(ui.reload, if loading { c"Stop".as_ptr() } else { c"Reload (Ctrl+R)".as_ptr() });
        let space = spaces::label(b);
        show(ui.space_icon, space.is_none());
        show(ui.space_name, space.is_some());
        set_class(ui.space, "named", space.is_some());
        gtk_label_set_text(ui.space_name, c(&space.unwrap_or_default()).as_ptr());
        let title = b.tabs.active_tab().map_or("Volant".into(), tab_title);
        gtk_window_set_title(ui.window, c(&title).as_ptr());
    }
}

/// Shows a tab's picture over the page, if the page is still that size.
pub fn cover(b: &Browser, kept: &Kept) -> bool {
    unsafe {
        let size = (gtk_widget_get_width(b.ui.stage).max(0) as u32, gtk_widget_get_height(b.ui.stage).max(0) as u32);
        if size != kept.size {
            return false;
        }
        let bytes = g_bytes_new(kept.picture.as_ptr(), kept.picture.len());
        let mut err = std::ptr::null_mut();
        let picture = Obj::take(gdk_texture_new_from_bytes(bytes, &mut err));
        g_bytes_unref(bytes);
        let Some(picture) = picture else {
            take_error(err);
            return false;
        };
        gtk_picture_set_paintable(b.ui.cover, picture.0);
        show(b.ui.cover, true);
        true
    }
}

pub fn uncover(b: &Browser) {
    show(b.ui.cover, false);
    unsafe { gtk_picture_set_paintable(b.ui.cover, NULL) };
}

unsafe extern "C" fn cover_pressed(_: P, _: c_int, _: c_double, _: c_double, _: P) {
    super::later(|| super::with(sleep::uncover));
}
unsafe extern "C" fn cover_scrolled(_: P, _: c_double, _: c_double, _: P) -> c_int {
    super::later(|| super::with(sleep::uncover));
    0
}

pub fn update_progress(b: &Browser) {
    let w = b.tabs.active.and_then(|id| b.webs.get(&id));
    let at = w.filter(|w| unsafe { webkit_web_view_is_loading(w.view.0) } != 0 && !web::uri(w).starts_with("volant:"));
    unsafe {
        if let Some(w) = at {
            let whole = gtk_widget_get_width(b.ui.stage) as f64;
            gtk_widget_set_size_request(b.ui.progress, (whole * webkit_web_view_get_estimated_load_progress(w.view.0)) as c_int, 3);
        }
        show(b.ui.progress, at.is_some());
    }
}

/// The footer's line about the newest download. It goes a little after it's done.
pub fn update_downloads(b: &mut Browser) {
    let now = super::now();
    let shown = b.downloads.iter().rev().find(|d| !d.path.as_os_str().is_empty() && (!(d.done || d.failed) || now.saturating_sub(d.finished_at) < 8));
    show(b.ui.downloads, shown.is_some());
    if let Some(d) = shown {
        let how = match (d.done, d.failed) {
            (true, _) => "Done".to_string(),
            (_, true) => "Failed".to_string(),
            _ => format!("{:.0}%", unsafe { webkit_download_get_estimated_progress(d.obj.0) } * 100.0),
        };
        unsafe { gtk_label_set_text(b.ui.downloads_text, c(&format!("{how} · {}", d.name)).as_ptr()) };
    }
}

// ---------------------------------------------------------------- questions from pages

/// Asks the person something in a line over the page. `then` gets the number
/// of the word that was pressed; the last one is the likely answer.
pub fn question(b: &mut Browser, text: &str, words: &[&'static str], then: impl FnOnce(&mut Browser, usize) + 'static) {
    b.ui.asked.push(Question { text: text.to_string(), words: words.to_vec(), then: Box::new(then) });
    if b.ui.asked.len() == 1 {
        show_question(b);
    }
}

fn show_question(b: &mut Browser) {
    unsafe {
        for w in b.ui.answers.drain(..) {
            gtk_box_remove(b.ui.question, w);
        }
        show(b.ui.question, !b.ui.asked.is_empty());
        let Some(q) = b.ui.asked.first() else { return };
        gtk_label_set_text(b.ui.question_text, c(&q.text).as_ptr());
        for (i, word) in q.words.iter().enumerate() {
            let w = button(gtk_label_new(c(word).as_ptr()), "");
            on(w, "clicked", answered as *const (), i as u64);
            class(w, "word");
            set_class(w, "yes", i + 1 == q.words.len());
            gtk_box_append(b.ui.question, w);
            b.ui.answers.push(w);
        }
    }
}

unsafe extern "C" fn answered(_: P, data: P) {
    let i = data as usize;
    // Not while the button being clicked is still in use.
    later(move || {
        with(move |b| {
            if !b.ui.asked.is_empty() {
                let q = b.ui.asked.remove(0);
                (q.then)(b, i);
                show_question(b);
            }
        })
    });
}
