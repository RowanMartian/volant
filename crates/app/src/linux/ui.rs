//! The window: a sidebar with the address, tabs and buttons, and the page
//! beside it. The same layout as on the Mac, made of GNOME's own widgets.

use super::command::{self, Mode};
use super::ffi::*;
use super::gtk::{self, add, class, icon, icon_button, label, on_press, row, set_class, set_icon, show, tip, when, when_changed, when_clicked, CENTER, START};
use super::switcher::{self, Switcher};
use super::{actions, blocking, find, help, later, system, theme, web, with, Browser};
use crate::shared::suggest::{self, tab_title, Mark};
use crate::shared::places::{self, PLACES};
use crate::shared::{import, logins, palette::tile, sleep, spaces};
use std::cell::Cell;
use std::ffi::{c_double, c_int};
use std::time::Instant;
use volant_core::omnibox;
use volant_core::tabs::{Kept, SpaceId, TabId};

pub const SIDEBAR_W: c_double = 260.0;

struct Row {
    id: TabId,
    root: P,
    /// It opens to make room, and closes to give it back.
    fold: P,
    icon: SiteIcon,
    title: P,
    pin: P,
}

pub struct Ui {
    window: P,
    /// What's said for a moment shows over everything.
    pub toasts: P,
    /// Everything else, with the command bar over it.
    pub root: P,
    /// The sidebar beside the page, or over it in a narrow window.
    split: P,
    /// The bar across the top while the sidebar is hidden.
    strip: P,
    /// Its button that brings the sidebar back.
    unhide: P,
    /// The window's buttons in the sidebar. (In a narrow window the strip has them.)
    controls: [P; 2],
    /// The page's place, with the find bar and questions over it.
    pub stage: P,
    pub stack: P,
    /// A waking tab's picture, over its page until that's back.
    cover: P,
    progress: P,
    line: Line,
    /// Where the jet flies: over the page, once it has.
    pub sky: Option<std::rc::Rc<super::jet::Sky>>,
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
    pub switcher: Switcher,
    /// The space the tabs that are listed belong to.
    listed: Cell<SpaceId>,
    new_tab_text: P,
    close_private: P,
    scroll: P,
    list: P,
    rows: Vec<Row>,
    new_tab: P,
    settings: P,
    /// Mail, Notes and the Vault, in a holder of their own.
    holder: P,
    places: [P; 3],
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

/// The loading line, which gets to where it's going a little later than it's told.
#[derive(Default)]
struct Line {
    /// Whose loading it shows.
    tab: Cell<Option<TabId>>,
    now: Cell<f64>,
    to: Cell<f64>,
    last: Cell<Option<Instant>>,
}

struct Question {
    text: String,
    words: Vec<&'static str>,
    then: Box<dyn FnOnce(&mut Browser, usize)>,
}

/// A site's icon, or a coloured tile with its first letter.
pub struct SiteIcon {
    pub root: P,
    image: P,
    letter: P,
}

impl SiteIcon {
    pub fn new(px: c_int) -> Self {
        unsafe {
            let root = gtk_overlay_new();
            gtk_widget_set_valign(root, CENTER);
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
        let icon = if omnibox::is_internal(url) { app_icon() } else { b.icons.get(host).map(|i| i.ptr()) };
        if icon.is_none() {
            web::look_for_icon(b, url);
        }
        self.put(host, icon);
    }

    /// Shows `picture`, or a letter if there's none.
    pub fn put(&self, host: &str, picture: Option<P>) {
        unsafe { gtk_image_set_from_paintable(self.image, picture.unwrap_or(NULL)) };
        show(self.letter, picture.is_none());
        if picture.is_none() {
            let ch = host.chars().find(|c| c.is_alphanumeric()).map_or("•".into(), |c| c.to_uppercase().to_string());
            gtk::set_text(self.letter, &ch);
            // One class per tile colour (see `theme`).
            for i in 0..8 {
                set_class(self.letter, &format!("tile{i}"), i == tile(host));
            }
        }
    }

    pub fn size(&self, px: c_int) {
        unsafe { gtk_image_set_pixel_size(self.image, px) };
    }
}

/// A picture out of a file's bytes.
pub fn picture(png: &[u8]) -> Option<Obj> {
    unsafe {
        let mut err = std::ptr::null_mut();
        let bytes = g_bytes_new(png.as_ptr(), png.len());
        let t = Obj::take(gdk_texture_new_from_bytes(bytes, &mut err));
        g_bytes_unref(bytes);
        if t.is_none() {
            take_error(err);
        }
        t
    }
}

fn app_icon() -> Option<P> {
    thread_local!(static ICON: Option<Obj> = picture(include_bytes!("../../../../assets/icon-64.png")));
    ICON.with(|i| i.as_ref().map(|i| i.ptr()))
}

impl Ui {
    pub fn build(window: P) -> Self {
        unsafe {
            class(window, "volant");
            gtk_window_set_title(window, c"Volant".as_ptr());
            gtk_window_set_icon_name(window, c(super::APP_ID).as_ptr());
            gtk_window_set_default_size(window, 1320, 860);
            gtk_widget_set_size_request(window, 360, 300);
            let hook = |w: P, f: fn(&mut Browser)| {
                when(w, "clicked", f);
                w
            };

            let toasts = adw_toast_overlay_new();
            adw_application_window_set_content(window, toasts);
            let root = gtk_overlay_new();
            adw_toast_overlay_set_child(toasts, root);
            let split = adw_overlay_split_view_new();
            adw_overlay_split_view_set_min_sidebar_width(split, SIDEBAR_W);
            adw_overlay_split_view_set_max_sidebar_width(split, SIDEBAR_W);
            adw_overlay_split_view_set_pin_sidebar(split, 1);
            gtk_overlay_set_child(root, split);
            // In a narrow window the sidebar slides over the page.
            let narrow = adw_breakpoint_new(adw_breakpoint_condition_parse(c"max-width: 800sp".as_ptr()));
            when(narrow, "apply", |b| narrowed(b, true));
            when(narrow, "unapply", |b| narrowed(b, false));
            adw_application_window_add_breakpoint(window, narrow);
            when_changed(split, "show-sidebar", sidebar_moved);

            // ---- the sidebar
            let side = adw_toolbar_view_new();
            adw_overlay_split_view_set_sidebar(split, side);
            let head = adw_header_bar_new();
            adw_header_bar_set_show_title(head, 0);
            // The window's own buttons, whichever side the desktop likes them on.
            adw_header_bar_set_show_start_title_buttons(head, 0);
            adw_header_bar_set_show_end_title_buttons(head, 0);
            let controls = [0, 1].map(|side| gtk_window_controls_new(side));
            for w in controls {
                adw_header_bar_pack_start(head, w);
            }
            let back = hook(icon_button(icon("go-previous", 16), "Back (Alt+Left)"), actions::back);
            let forward = hook(icon_button(icon("go-next", 16), "Forward (Alt+Right)"), actions::forward);
            let reload_icon = icon("view-refresh", 16);
            let reload = hook(icon_button(reload_icon, "Reload (Ctrl+R)"), actions::reload_or_stop);
            class(back, "back");
            class(forward, "forward");
            class(reload, "reload");
            for w in [reload, forward, back] {
                adw_header_bar_pack_end(head, w);
            }
            adw_toolbar_view_add_top_bar(side, head);

            let pill = row(0);
            class(pill, "address");
            let inner = row(9);
            let address_icon = icon("system-search", 16);
            let address_text = label("");
            // It takes the room there is, and asks for none: the sidebar keeps its width.
            gtk_label_set_max_width_chars(address_text, 1);
            add(inner, &[address_icon, address_text]);
            let address = hook(gtk::button(inner, "Search or enter an address (Ctrl+L)\nRight-click to print, zoom and more"), |b| {
                let url = actions::current_url(b);
                command::open(b, Mode::Current, &url);
            });
            class(address, "flat go");
            on_press(address, 3, |b, _, _| page_menu(b));
            gtk_widget_set_hexpand(address, 1);
            let shield_icon = icon("security-high", 16);
            let shield = hook(icon_button(shield_icon, ""), |b| if b.settings.ublock { blocking::toggle_site(b) } else { actions::open_or_switch(b, "volant://blocker") });
            on_press(shield, 3, |b, _, _| shield_menu(b));
            let reader = hook(icon_button(icon("view-dual", 16), "Show Reader (Ctrl+Alt+R)"), actions::toggle_reader);
            let key = hook(icon_button(icon("dialog-password", 16), "Fill in your password"), key_pressed);
            for w in [key, shield, reader] {
                class(w, "dips");
            }
            add(pill, &[address, key, shield, reader]);

            let switcher = Switcher::new();
            switcher::listen(side);
            let inner = row(9);
            let new_tab_text = label("New Tab");
            add(inner, &[icon("list-add", 16), new_tab_text]);
            let new_tab = hook(gtk::button(inner, "New Tab (Ctrl+T)"), actions::new_tab);
            class(new_tab, "flat plus");
            on_press(new_tab, 3, |b, _, _| new_tab_menu(b));
            gtk_widget_set_hexpand(new_tab, 1);
            let close_private = gtk::word_button("Close All", "flat named", spaces::close_private);
            tip(close_private, "Close every private tab");
            show(close_private, false);
            let line = row(4);
            class(line, "newtabline");
            add(line, &[new_tab, close_private]);

            let scroll = gtk_scrolled_window_new();
            gtk_scrolled_window_set_policy(scroll, 2, 1);
            gtk_widget_set_vexpand(scroll, 1);
            let view = gtk_viewport_new(NULL, NULL);
            let list = gtk_list_box_new();
            class(list, "navigation-sidebar tabs");
            gtk_list_box_set_selection_mode(list, 1);
            on(list, "row-activated", row_activated as *const (), 0);
            gtk_viewport_set_child(view, list);
            gtk_viewport_set_scroll_to_focus(view, 0);
            gtk_scrolled_window_set_child(scroll, view);
            let col = gtk::column(0);
            add(col, &[pill, switcher.root, line, scroll]);
            adw_toolbar_view_set_content(side, col);

            let footer = gtk_center_box_new();
            class(footer, "footer");
            let downloads_text = label("");
            let downloads = hook(gtk::button(downloads_text, "Show in folder"), actions::reveal_download);
            class(downloads, "flat downloads");
            gtk_widget_set_hexpand(downloads, 1);
            show(downloads, false);
            let holder = row(2);
            class(holder, "holder");
            let places = ["mail-unread", "document-edit", "system-lock-screen"].map(|i| icon_button(icon(i, 16), ""));
            for (i, w) in places.into_iter().enumerate() {
                when(w, "clicked", move |b| actions::open_or_switch(b, PLACES[i].url));
                on_press(w, 3, move |_, _, _| gtk::menu(w, vec![vec![gtk::item(format!("Remove {} From Here", PLACES[i].name), move |b| places::take_out(b, i))]]));
                add(holder, &[w]);
            }
            let settings = hook(icon_button(icon("applications-system", 16), "Settings (Ctrl+,)\nRight-click for bookmarks, history and more"), |b| actions::open_or_switch(b, "volant://settings"));
            class(settings, "gear");
            let hide = hook(icon_button(icon("sidebar-show", 16), "Hide Sidebar (Ctrl+S)"), actions::toggle_sidebar);
            on_press(settings, 3, |b, _, _| settings_menu(b));
            gtk_center_box_set_start_widget(footer, settings);
            gtk_center_box_set_center_widget(footer, holder);
            gtk_center_box_set_end_widget(footer, hide);
            let foot = gtk::column(0);
            add(foot, &[downloads, footer]);
            adw_toolbar_view_add_bottom_bar(side, foot);

            // ---- the page
            let main = adw_toolbar_view_new();
            adw_overlay_split_view_set_content(split, main);
            let strip = adw_header_bar_new();
            let unhide = hook(icon_button(icon("sidebar-show", 16), "Show Sidebar (Ctrl+S)"), actions::toggle_sidebar);
            on_press(unhide, 3, |b, _, _| settings_menu(b));
            adw_header_bar_pack_start(strip, unhide);
            show(strip, false);
            adw_toolbar_view_add_top_bar(main, strip);

            let stage = gtk_overlay_new();
            class(stage, "stage");
            gtk_widget_set_overflow(stage, 1);
            gtk_widget_set_vexpand(stage, 1);
            gtk_widget_set_hexpand(stage, 1);
            adw_toolbar_view_set_content(main, stage);
            let stack = gtk_stack_new();
            // A tab in the back has no say in how narrow the window can be.
            gtk_stack_set_hhomogeneous(stack, 0);
            gtk_stack_set_vhomogeneous(stack, 0);
            gtk_overlay_set_child(stage, stack);
            let cover = gtk_picture_new();
            gtk_picture_set_can_shrink(cover, 1);
            gtk_picture_set_content_fit(cover, 0);
            // Whatever's done to it is meant for the page: that's shown then.
            on_press(cover, 0, |b, _, _| sleep::uncover(b));
            let wheel = gtk_event_controller_scroll_new(3);
            on(wheel, "scroll", cover_scrolled as *const (), 0);
            gtk_widget_add_controller(cover, wheel);
            show(cover, false);
            gtk_overlay_add_overlay(stage, cover);
            let progress = row(0);
            class(progress, "loadbar");
            gtk_widget_set_halign(progress, START);
            gtk_widget_set_valign(progress, START);
            gtk_widget_set_can_target(progress, 0);
            show(progress, false);
            gtk_overlay_add_overlay(stage, progress);

            let question = row(6);
            class(question, "bar");
            gtk_widget_set_halign(question, CENTER);
            gtk_widget_set_valign(question, START);
            let question_text = label("");
            add(question, &[question_text]);
            show(question, false);
            gtk_overlay_add_overlay(stage, question);

            Self {
                window,
                toasts,
                root,
                split,
                strip,
                unhide,
                controls,
                stage,
                stack,
                cover,
                progress,
                line: Line::default(),
                sky: None,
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
                switcher,
                listed: Cell::new(0),
                new_tab_text,
                close_private,
                scroll,
                list,
                rows: Vec::new(),
                new_tab,
                settings,
                holder,
                places,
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

// ---------------------------------------------------------------- the sidebar

pub fn is_narrow(b: &Browser) -> bool {
    unsafe { adw_overlay_split_view_get_collapsed(b.ui.split) != 0 }
}

/// Shows what should be showing: the sidebar, or the strip in its place, or just the page.
pub fn layout(b: &mut Browser) {
    let (full, side, narrow) = (b.ui.page_full, b.settings.sidebar, is_narrow(b));
    unsafe { adw_overlay_split_view_set_show_sidebar(b.ui.split, (side && !full && !narrow) as c_int) };
    let strip = (narrow || !side) && !full;
    show(b.ui.strip, strip);
    b.ui.controls.iter().for_each(|w| show(*w, !narrow));
    set_class(b.ui.stage, "alone", strip);
    set_class(b.ui.stage, "full", full);
}

fn narrowed(b: &mut Browser, narrow: bool) {
    unsafe { adw_overlay_split_view_set_collapsed(b.ui.split, narrow as c_int) };
    b.webs.values().filter_map(|w| w.page.as_ref()).for_each(|p| p.narrow(narrow));
    layout(b);
}

/// Shows or hides the sidebar. In a narrow window that's for now, not for good.
pub fn toggle_sidebar(b: &mut Browser) {
    if is_narrow(b) {
        unsafe { adw_overlay_split_view_set_show_sidebar(b.ui.split, (adw_overlay_split_view_get_show_sidebar(b.ui.split) == 0) as c_int) };
        return;
    }
    b.settings.sidebar = !b.settings.sidebar;
    b.settings.save(&b.paths.settings);
    layout(b);
}

/// Has it there, for something in it.
pub fn show_sidebar(b: &mut Browser) {
    if unsafe { adw_overlay_split_view_get_show_sidebar(b.ui.split) == 0 } {
        toggle_sidebar(b);
    }
}

/// It was swiped in or out.
fn sidebar_moved(b: &mut Browser) {
    let shown = unsafe { adw_overlay_split_view_get_show_sidebar(b.ui.split) != 0 };
    if !is_narrow(b) && !b.ui.page_full && shown != b.settings.sidebar {
        toggle_sidebar(b);
    }
}

pub fn set_fullscreen_page(b: &mut Browser, on: bool) {
    b.ui.page_full = on;
    layout(b);
}

pub fn toggle_fullscreen(b: &Browser) {
    unsafe { if gtk_window_is_fullscreen(b.window) != 0 { gtk_window_unfullscreen(b.window) } else { gtk_window_fullscreen(b.window) } }
}

/// Puts the tab in front on the stage: its web view, or the page of Volant's it's on.
pub fn bring(b: &Browser) {
    if let Some(w) = b.tabs.active.and_then(|id| b.webs.get(&id)) {
        unsafe { gtk_stack_set_visible_child(b.ui.stack, w.page.as_ref().map_or(w.view.ptr(), |p| p.root())) };
    }
}

pub fn focus_page(b: &Browser) {
    let Some(w) = b.tabs.active.and_then(|id| b.webs.get(&id)) else { return };
    match &w.page {
        Some(p) => p.focus(),
        None => unsafe {
            gtk_widget_grab_focus(w.view.ptr());
        },
    }
}

/// Says something for a moment.
pub fn say(b: &Browser, what: &str) {
    gtk::toast(b, what);
}

// ---------------------------------------------------------------- tabs

fn make_row(id: TabId) -> Row {
    unsafe {
        let root = gtk_list_box_row_new();
        let line = row(9);
        let fold = gtk_revealer_new();
        gtk_revealer_set_transition_duration(fold, 160);
        gtk_revealer_set_child(fold, line);
        gtk_list_box_row_set_child(root, fold);
        let icon = SiteIcon::new(16);
        let title = label("");
        class(title, "title");
        let pin = gtk::icon("view-pin", 14);
        class(pin, "pin");
        let close = icon_button(gtk::icon("window-close", 16), "Close Tab (Ctrl+W)");
        class(close, "circular");
        when_clicked(close, move |b| actions::close_tab(b, id));
        add(line, &[icon.root, title, pin, close]);
        on_press(root, 2, move |b, _, _| actions::close_tab(b, id));
        on_press(root, 3, move |b, _, _| tab_menu(b, id));
        Row { id, root, fold, icon, title, pin }
    }
}

unsafe extern "C" fn row_activated(_: P, row: P, _: P) {
    let row = row as usize;
    later(move || {
        with(move |b| {
            let Some(id) = b.ui.rows.iter().find(|r| r.root as usize == row).map(|r| r.id) else { return };
            actions::select(b, id);
            if is_narrow(b) {
                unsafe { adw_overlay_split_view_set_show_sidebar(b.ui.split, 0) };
            }
        })
    });
}

fn fill_row(b: &Browser, r: &Row) {
    let Some(tab) = b.tabs.get(r.id) else { return };
    let title = tab_title(tab);
    gtk::set_text(r.title, &title);
    tip(r.root, &format!("{title}\n{}", omnibox::display(&tab.url)));
    r.icon.set(b, &tab.url);
    show(r.pin, tab.pinned);
    set_class(r.root, "pinned", tab.pinned);
    set_class(r.root, "asleep", tab.asleep);
    if b.tabs.active == Some(r.id) {
        unsafe { gtk_list_box_select_row(b.ui.list, r.root) };
    }
}

/// Brings the tab list up to date. Rows of tabs that stay, stay: new ones make
/// room for themselves, and those of closed tabs give it back.
pub fn sync_tabs(b: &mut Browser) {
    let same = b.ui.rows.len() == b.tabs.here().count() && b.ui.rows.iter().zip(b.tabs.here()).all(|(r, t)| r.id == t.id);
    if !same {
        let ids: Vec<TabId> = b.tabs.here().map(|t| t.id).collect();
        let kept: Vec<TabId> = b.ui.rows.iter().map(|r| r.id).filter(|id| ids.contains(id)).collect();
        // Moved around, or another space's tabs: they're all put in again.
        let again = kept.is_empty() || !ids.iter().filter(|id| kept.contains(id)).eq(kept.iter());
        // To the right of the last one, or to the left: that's where they come from.
        let space = b.tabs.space();
        let before = b.ui.listed.replace(space);
        let come = if before == space { "new" } else if spaces::is_after(b, space, before) { "from-right" } else { "from-left" };
        let (mut old, mut rows) = (std::mem::take(&mut b.ui.rows), Vec::<Row>::with_capacity(ids.len()));
        for r in if again { std::mem::take(&mut old) } else { Vec::new() } {
            unsafe { gtk_list_box_remove(b.ui.list, r.root) };
        }
        for &id in &ids {
            let r = match old.iter().position(|r| r.id == id) {
                Some(i) => old.remove(i),
                None => {
                    let r = make_row(id);
                    unsafe {
                        // (Rows that are closing are still among them.)
                        let at = rows.last().map_or(0, |last| gtk_list_box_row_get_index(last.root) + 1);
                        if again {
                            gtk_revealer_set_reveal_child(r.fold, 1);
                        }
                        gtk_list_box_insert(b.ui.list, r.root, at);
                        gtk_revealer_set_reveal_child(r.fold, 1);
                    }
                    set_class(r.root, come, !kept.contains(&id));
                    r
                }
            };
            rows.push(r);
        }
        b.ui.rows = rows;
        for r in old {
            let root = r.root;
            unsafe {
                gtk_widget_set_can_target(root, 0);
                gtk_revealer_set_reveal_child(r.fold, 0);
            }
            set_class(root, "goes", true);
            if theme::lively(b) {
                super::after(0.18, move || with(move |b| unsafe { gtk_list_box_remove(b.ui.list, root) }));
            } else {
                unsafe { gtk_list_box_remove(b.ui.list, root) };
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

/// Whether the list shows each tab once, in order, and nothing else (for the smoke test).
pub fn rows_match(b: &Browser) -> bool {
    let mut shown = Vec::new();
    unsafe {
        let mut row = gtk_widget_get_first_child(b.ui.list);
        while !row.is_null() {
            shown.push(row);
            row = gtk_widget_get_next_sibling(row);
        }
    }
    shown.len() == b.tabs.here().count() && shown.iter().zip(&b.ui.rows).zip(b.tabs.here()).all(|((at, r), t)| *at == r.root && r.id == t.id)
}

/// Refreshes one tab's row (title, icon) without touching the rest.
pub fn update_row(b: &Browser, id: TabId) {
    if let Some(r) = b.ui.rows.iter().find(|r| r.id == id) {
        fill_row(b, r);
    }
}

/// Scrolls the tab list so the one in front shows, once it has been laid out.
pub fn scroll_to_active(_: &Browser) {
    super::after(0.05, || {
        with(|b| {
            let Some(r) = b.ui.rows.iter().find(|r| Some(r.id) == b.tabs.active) else { return };
            unsafe {
                let a = gtk_scrolled_window_get_vadjustment(b.ui.scroll);
                let (top, page) = (gtk_adjustment_get_value(a), gtk_adjustment_get_page_size(a));
                let mut at = [0f32; 4];
                if gtk_widget_compute_bounds(r.root, b.ui.list, &mut at) == 0 {
                    return;
                }
                let (y, h) = (at[1] as f64, at[3] as f64);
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

fn tab_menu(b: &mut Browser, id: TabId) {
    let (Some(r), Some(t)) = (b.ui.rows.iter().find(|r| r.id == id), b.tabs.get(id)) else { return };
    let pin = if t.pinned { "Unpin Tab" } else { "Pin Tab" };
    gtk::menu(
        r.root,
        vec![
            vec![
                gtk::item(pin, move |b| actions::toggle_pin(b, id)),
                gtk::item("Duplicate Tab", move |b| sleep::duplicate(b, id)),
                gtk::item("Copy Link", move |b| {
                    let url = b.tabs.get(id).map(|t| t.url.clone()).unwrap_or_default();
                    system::copy_text(b, &url);
                }),
                gtk::item("Bookmarks", |b| actions::open_or_switch(b, "volant://bookmarks")),
            ],
            vec![
                gtk::item("Close Tab", move |b| actions::close_tab(b, id)),
                gtk::item("Close Other Tabs", move |b| {
                    let others: Vec<TabId> = b.tabs.here().filter(|t| t.id != id && !t.pinned).map(|t| t.id).collect();
                    others.into_iter().for_each(|o| actions::close_tab(b, o));
                }),
            ],
            spaces::elsewhere(b, id).into_iter().map(|(to, words)| gtk::item(words, move |b| spaces::send(b, id, to))).collect(),
        ],
    );
}

/// The address's menu: what can be done with the page.
pub fn page_menu(b: &mut Browser) {
    let Some((id, url)) = b.tabs.active_tab().map(|t| (t.id, t.url.clone())) else { return };
    if !url.starts_with("http") {
        return gtk::menu(b.ui.address, vec![vec![gtk::keyed("Copy Address", "<Control><Shift>c", move |b| system::copy_text(b, &url)), zoom_back(b)]]);
    }
    let marked = if b.bookmarks.has(&url) { "Remove Bookmark" } else { "Bookmark This Page" };
    let reader = if actions::in_reader(b, id) { "Leave Reader" } else { "Show Reader" };
    gtk::menu(
        b.ui.address,
        vec![
            vec![gtk::keyed(marked, "<Control><Shift>d", import::toggle), gtk::keyed("Copy Address", "<Control><Shift>c", move |b| system::copy_text(b, &url))],
            vec![gtk::keyed("Find on Page…", "<Control>f", find::open), gtk::keyed(reader, "<Control><Alt>r", actions::toggle_reader), gtk::keyed("Print…", "<Control>p", actions::print)],
            vec![gtk::keyed("Zoom In", "<Control>plus", |b| actions::zoom(b, 1)), gtk::keyed("Zoom Out", "<Control>minus", |b| actions::zoom(b, -1)), zoom_back(b)],
        ],
    );
}

fn zoom_back(b: &Browser) -> gtk::Item {
    let now = b.tabs.active.and_then(|id| b.webs.get(&id)).map_or(1.0, |w| unsafe { webkit_web_view_get_zoom_level(w.view.ptr()) });
    let words = if (now - 1.0).abs() < 0.01 { "Normal Size".into() } else { format!("Normal Size (Now {:.0}%)", now * 100.0) };
    gtk::keyed(words, "<Control>0", |b| actions::zoom(b, 0))
}

/// New Tab's menu: the other ways to begin.
pub fn new_tab_menu(b: &mut Browser) {
    let mut all = vec![gtk::keyed("New Private Tab", "<Control><Shift>n", spaces::private)];
    if spaces::can_add(b) {
        all.push(gtk::item("New Space…", |b| switcher::name(b, None)));
    }
    if b.tabs.can_reopen() {
        all.push(gtk::keyed("Reopen Closed Tab", "<Control><Shift>t", actions::reopen_closed));
    }
    gtk::menu(b.ui.new_tab, vec![all]);
}

/// Settings' menu (F10 too): the rest of what's Volant's own.
pub fn settings_menu(b: &mut Browser) {
    // From the strip, while the sidebar's away.
    let at = if unsafe { adw_overlay_split_view_get_show_sidebar(b.ui.split) != 0 } { b.ui.settings } else { b.ui.unhide };
    if b.ui.page_full {
        return;
    }
    gtk::menu(
        at,
        vec![
            vec![
                gtk::keyed("Bookmarks", "<Control><Shift>o", |b| actions::open_or_switch(b, "volant://bookmarks")),
                gtk::keyed("History", "<Control>h", |b| actions::open_or_switch(b, "volant://history")),
                gtk::item("Passwords", |b| actions::open_or_switch(b, "volant://passwords")),
            ],
            vec![gtk::keyed("Keyboard Shortcuts", "<Control>question", help::shortcuts), gtk::item("About Volant", help::about)],
        ],
    );
}

/// The key beside the address: the one password there is, or a choice of them.
fn key_pressed(b: &mut Browser) {
    let all = logins::choices(b);
    if all.len() == 1 {
        return logins::fill(b, 0);
    }
    gtk::menu(b.ui.key, vec![all.iter().enumerate().map(|(i, l)| gtk::item(logins::words(l), move |b| logins::fill(b, i))).collect()]);
}

fn shield_menu(b: &mut Browser) {
    gtk::menu(b.ui.shield, vec![vec![gtk::item("Block Element…", |b| blocking::pick_element(b)), gtk::item("Blocker Settings…", |b| actions::open_or_switch(b, "volant://blocker"))]]);
}

// ---------------------------------------------------------------- the address and buttons

/// The address pill and back/forward/reload state for the tab in front.
pub fn update_chrome(b: &Browser) {
    let ui = &b.ui;
    let a = suggest::address(b);
    let w = b.tabs.active.and_then(|id| b.webs.get(&id));
    unsafe {
        if text(gtk_label_get_text(ui.address_text)) != a.text {
            gtk_label_set_text(ui.address_text, c(&a.text).as_ptr());
            // (The other of two names for the same fade: that starts it again.)
            let one = gtk_widget_has_css_class(ui.address, c"one".as_ptr()) != 0;
            set_class(ui.address, "one", !one);
            set_class(ui.address, "two", one);
        }
        set_icon(ui.address_icon, match a.mark {
            Mark::Search => "system-search",
            Mark::Secure => "channel-secure",
            Mark::NotSecure => "dialog-warning",
            Mark::Page => "text-x-generic",
        });
        set_class(ui.address, "dim", a.dim);
        let reading = b.tabs.active.is_some_and(|id| actions::in_reader(b, id));
        show(ui.reader, reading || a.web);
        set_class(ui.reader, "on", reading);
        show(ui.key, !logins::choices(b).is_empty());
        show(ui.shield, a.web && !reading);
        let on = w.is_some_and(|w| blocking::site_on(b, &w.host));
        set_icon(ui.shield_icon, if on { "security-high" } else { "security-low" });
        set_class(ui.shield, "off", !on);
        let tip = if !b.settings.ublock { "Blocking is off. Click for its settings." } else if on { "Blocking is on for this site. Click to turn it off here." } else { "Blocking is off for this site. Click to turn it on." };
        gtk_widget_set_tooltip_text(ui.shield, c(tip).as_ptr());
        let can = |f: unsafe extern "C" fn(P) -> c_int| w.map_or(0, |w| f(w.view.ptr()));
        gtk_widget_set_sensitive(ui.back, can(webkit_web_view_can_go_back));
        gtk_widget_set_sensitive(ui.forward, can(webkit_web_view_can_go_forward));
        let loading = can(webkit_web_view_is_loading) != 0;
        set_icon(ui.reload_icon, if loading { "process-stop" } else { "view-refresh" });
        set_class(ui.reload, "stops", loading);
        gtk_widget_set_tooltip_text(ui.reload, if loading { c"Stop".as_ptr() } else { c"Reload (Ctrl+R)".as_ptr() });
        let private = b.tabs.is_private();
        show(ui.close_private, private);
        gtk::set_text(ui.new_tab_text, if private { "New Private Tab" } else { "New Tab" });
        switcher::update(b);
        update_bar(b);
        let title = b.tabs.active_tab().map_or("Volant".into(), tab_title);
        gtk_window_set_title(ui.window, c(&title).as_ptr());
    }
}

/// The holder in the middle of the bottom bar: what's in it, which one is in front, and whether there's mail.
pub fn update_bar(b: &Browser) {
    let (shown, front) = (places::shown(b), places::front(b));
    show(b.ui.holder, shown.contains(&true));
    for (i, w) in b.ui.places.into_iter().enumerate() {
        show(w, shown[i]);
        set_class(w, "on", front == Some(i));
        set_class(w, "news", places::has_news(b, i));
        tip(w, &places::tip(b, i));
    }
}

/// Says something for a moment.
pub fn notice(b: &Browser, what: &str) {
    gtk::toast(b, what);
}

/// Shows a tab's picture over the page, if the page is still that size.
pub fn cover(b: &Browser, kept: &Kept) -> bool {
    unsafe {
        let size = (gtk_widget_get_width(b.ui.stage).max(0) as u32, gtk_widget_get_height(b.ui.stage).max(0) as u32);
        if size != kept.size {
            return false;
        }
        let Some(picture) = picture(&kept.picture) else { return false };
        gtk_picture_set_paintable(b.ui.cover, picture.ptr());
        set_class(b.ui.cover, "goes", false);
        gtk_widget_set_can_target(b.ui.cover, 1);
        show(b.ui.cover, true);
        true
    }
}

pub fn uncover(b: &Browser) {
    unsafe { gtk_widget_set_can_target(b.ui.cover, 0) };
    gtk::close_down(b, b.ui.cover, sleep::is_covered);
    if !theme::lively(b) {
        return unsafe { gtk_picture_set_paintable(b.ui.cover, NULL) };
    }
    super::after(0.2, || {
        with(|b| {
            if !sleep::is_covered(b) {
                unsafe { gtk_picture_set_paintable(b.ui.cover, NULL) }
            }
        })
    });
}

unsafe extern "C" fn cover_scrolled(_: P, _: c_double, _: c_double, _: P) -> c_int {
    super::later(|| super::with(sleep::uncover));
    0
}

pub fn update_progress(b: &Browser) {
    let w = b.tabs.active.and_then(|id| b.webs.get(&id));
    let at = w.filter(|w| unsafe { webkit_web_view_is_loading(w.view.ptr()) } != 0 && !web::uri(w).starts_with("volant:"));
    let (line, front) = (&b.ui.line, b.tabs.active);
    let whole = unsafe { gtk_widget_get_width(b.ui.stage) } as f64;
    let ended = line.tab.get();
    let Some(w) = at else {
        line.tab.set(None);
        if ended.is_some() && ended == front && theme::lively(b) {
            // It gets there, and goes.
            line_to(b, whole);
            gtk::close_down(b, b.ui.progress, |b| b.ui.line.tab.get().is_some());
        } else if ended.is_some() {
            show(b.ui.progress, false);
        }
        return;
    };
    if line.tab.replace(front) != front {
        // It starts over for another page.
        line.now.set(0.0);
        set_class(b.ui.progress, "goes", false);
        show(b.ui.progress, true);
    }
    line_to(b, whole * unsafe { webkit_web_view_get_estimated_load_progress(w.view.ptr()) });
}

fn line_to(b: &Browser, to: f64) {
    let line = &b.ui.line;
    line.to.set(to);
    if !theme::lively(b) {
        line.now.set(to);
        unsafe { gtk_widget_set_size_request(b.ui.progress, to as c_int, 3) };
    } else if line.last.get().is_none() {
        line.last.set(Some(Instant::now()));
        unsafe { gtk_widget_add_tick_callback(b.ui.progress, line_moved, NULL, None) };
    }
}

/// The next frame, as long as the line isn't where it's going.
unsafe extern "C" fn line_moved(w: P, _: P, _: P) -> c_int {
    super::try_with(|b| {
        let line = &b.ui.line;
        let now = Instant::now();
        let dt = line.last.replace(Some(now)).map_or(0.0, |l| now.duration_since(l).as_secs_f64());
        let left = line.to.get() - line.now.get();
        let there = left.abs() < 1.0;
        line.now.set(if there { line.to.get() } else { line.to.get() - left * (-14.0 * dt).exp() });
        gtk_widget_set_size_request(w, line.now.get() as c_int, 3);
        if there {
            line.last.set(None);
        }
        !there as c_int
    })
    .unwrap_or(1)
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
            _ => format!("{:.0}%", unsafe { webkit_download_get_estimated_progress(d.obj.ptr()) } * 100.0),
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
            let likely = i + 1 == q.words.len();
            let w = gtk::word_button(word, if likely { "suggested-action" } else { "" }, move |b| answered(b, i));
            gtk_box_append(b.ui.question, w);
            b.ui.answers.push(w);
        }
    }
}

fn answered(b: &mut Browser, i: usize) {
    if !b.ui.asked.is_empty() {
        let q = b.ui.asked.remove(0);
        (q.then)(b, i);
        show_question(b);
    }
}
