//! GTK and libadwaita, a little handier: signals that call closures, menus,
//! dialogs, and the rows Volant's pages are made of.

use super::ffi::*;
use super::{later, with, Browser};
use std::ffi::{c_int, c_uint};
use std::rc::Rc;

pub const START: c_int = 1;
pub const END: c_int = 2;
pub const CENTER: c_int = 3;

pub type Act = Rc<dyn Fn(&mut Browser)>;

unsafe extern "C" fn run0(_: P, act: P) {
    let act = (*(act as *const Act)).clone();
    with(move |b| act(b));
}
unsafe extern "C" fn run1(_: P, _: P, act: P) {
    run0(NULL, act);
}
unsafe extern "C" fn drop_act(act: P, _closure: P) {
    drop(Box::from_raw(act as *mut Act));
}

fn connect(o: P, signal: &str, f: *const (), act: Act) {
    let data = Box::into_raw(Box::new(act)) as P;
    unsafe { g_signal_connect_data(o, c(signal).as_ptr(), f, data, drop_act as *const () as P, 0) };
}

/// Calls `f` when `signal` fires on `o` ("clicked", "changed": signals that say no more than that).
pub fn when(o: P, signal: &str, f: impl Fn(&mut Browser) + 'static) {
    connect(o, signal, run0 as *const (), Rc::new(f));
}

/// [`when`], for a property that changed.
pub fn when_changed(o: P, property: &str, f: impl Fn(&mut Browser) + 'static) {
    connect(o, &format!("notify::{property}"), run1 as *const (), Rc::new(f));
}

/// [`when`], for a click that may take the widget away: `f` runs once GTK is done with it.
pub fn when_clicked(o: P, f: impl Fn(&mut Browser) + 'static) {
    let f: Act = Rc::new(f);
    when(o, "clicked", move |_| {
        let f = f.clone();
        later(move || with(move |b| f(b)));
    });
}

// ---------------------------------------------------------------- widgets

pub fn class(w: P, names: &str) {
    for name in names.split(' ') {
        unsafe { gtk_widget_add_css_class(w, c(name).as_ptr()) };
    }
}

pub fn set_class(w: P, name: &str, on: bool) {
    unsafe { if on { gtk_widget_add_css_class(w, c(name).as_ptr()) } else { gtk_widget_remove_css_class(w, c(name).as_ptr()) } }
}

pub fn show(w: P, on: bool) {
    unsafe { gtk_widget_set_visible(w, on as c_int) };
}

/// Shows `w` coming into place.
pub fn open_up(w: P) {
    set_class(w, "goes", false);
    set_class(w, "opens", true);
    show(w, true);
}

/// Hides `w` once it has faded, unless it `is_back` by then.
pub fn close_down(b: &Browser, w: P, is_back: fn(&Browser) -> bool) {
    set_class(w, "opens", false);
    if !super::theme::lively(b) {
        return show(w, false);
    }
    set_class(w, "goes", true);
    super::after(0.13, move || {
        super::with(move |b| {
            if !is_back(b) {
                show(w, false);
                set_class(w, "goes", false);
            }
        })
    });
}

pub fn tip(w: P, text: &str) {
    unsafe { gtk_widget_set_tooltip_text(w, c(text).as_ptr()) };
}

pub fn row(spacing: c_int) -> P {
    unsafe { gtk_box_new(0, spacing) }
}

pub fn column(spacing: c_int) -> P {
    unsafe { gtk_box_new(1, spacing) }
}

pub fn add(to: P, all: &[P]) {
    for w in all {
        unsafe { gtk_box_append(to, *w) };
    }
}

/// Takes the room that's left.
pub fn spring() -> P {
    let w = row(0);
    unsafe { gtk_widget_set_hexpand(w, 1) };
    w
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

/// Text that wraps.
pub fn words(t: &str, names: &str) -> P {
    unsafe {
        let l = gtk_label_new(c(t).as_ptr());
        gtk_label_set_wrap(l, 1);
        gtk_label_set_xalign(l, 0.0);
        if !names.is_empty() {
            class(l, names);
        }
        l
    }
}

pub fn set_text(l: P, t: &str) {
    unsafe { gtk_label_set_text(l, c(t).as_ptr()) };
}

/// One of the desktop's symbolic icons.
pub fn icon(name: &str, px: c_int) -> P {
    unsafe {
        let i = gtk_image_new_from_icon_name(c(&format!("{name}-symbolic")).as_ptr());
        gtk_image_set_pixel_size(i, px);
        i
    }
}

/// An icon of Volant's own: lines on a square of 16, in the colour words have there.
pub fn drawn(svg: &str, px: c_int) -> P {
    unsafe extern "C" fn draw(area: P, cr: P, w: c_int, _: c_int, path: P) {
        let mut ink = Color::default();
        gtk_widget_get_color(area, &mut ink);
        let k = w as f64 / 16.0;
        cairo_scale(cr, k, k);
        cairo_set_source_rgba(cr, ink.r as f64, ink.g as f64, ink.b as f64, ink.a as f64);
        cairo_set_line_width(cr, 1.5);
        cairo_set_line_cap(cr, 1);
        cairo_set_line_join(cr, 1);
        gsk_path_to_cairo(path, cr);
        cairo_stroke(cr);
    }
    unsafe {
        let area = gtk_drawing_area_new();
        gtk_widget_set_size_request(area, px, px);
        gtk_widget_set_halign(area, CENTER);
        gtk_widget_set_valign(area, CENTER);
        gtk_drawing_area_set_draw_func(area, draw, gsk_path_parse(c(svg).as_ptr()), Some(gsk_path_unref));
        area
    }
}

pub fn is_shown(w: P) -> bool {
    unsafe { gtk_widget_get_visible(w) != 0 }
}

pub fn set_icon(i: P, name: &str) {
    unsafe { gtk_image_set_from_icon_name(i, c(&format!("{name}-symbolic")).as_ptr()) };
}

/// A button holding `child`. It doesn't take the focus from the page when clicked.
pub fn button(child: P, hint: &str) -> P {
    unsafe {
        let b = gtk_button_new();
        gtk_button_set_child(b, child);
        gtk_widget_set_focus_on_click(b, 0);
        gtk_widget_set_valign(b, CENTER);
        if !hint.is_empty() {
            tip(b, hint);
        }
        b
    }
}

/// A flat button with an icon.
pub fn icon_button(image: P, hint: &str) -> P {
    let b = button(image, hint);
    class(b, "flat image-button");
    b
}

/// A button with a word on it. `look`: classes such as "suggested-action".
pub fn word_button(word: &str, look: &str, f: impl Fn(&mut Browser) + 'static) -> P {
    let b = unsafe { gtk_button_new_with_label(c(word).as_ptr()) };
    unsafe { gtk_widget_set_valign(b, CENTER) };
    if !look.is_empty() {
        class(b, look);
    }
    when_clicked(b, f);
    b
}

/// Calls `f` when `button` (0: any) is pressed on `w`, with which it was and what was held down.
pub fn on_press(w: P, button: c_uint, f: impl Fn(&mut Browser, u32, u32) + 'static) {
    type Press = Rc<dyn Fn(&mut Browser, u32, u32)>;
    unsafe extern "C" fn pressed(gesture: P, _: c_int, _: f64, _: f64, data: P) {
        let f = (*(data as *const Press)).clone();
        let (button, held) = (gtk_gesture_single_get_current_button(gesture), gtk_event_controller_get_current_event_state(gesture));
        later(move || with(move |b| f(b, button, held)));
    }
    unsafe extern "C" fn gone(data: P, _: P) {
        drop(Box::from_raw(data as *mut Press));
    }
    let f: Press = Rc::new(f);
    unsafe {
        let click = gtk_gesture_click_new();
        gtk_gesture_single_set_button(click, button);
        g_signal_connect_data(click, c"pressed".as_ptr(), pressed as *const (), Box::into_raw(Box::new(f)) as P, gone as *const () as P, 0);
        gtk_widget_add_controller(w, click);
    }
}

pub fn entry_text(e: P) -> String {
    unsafe { text(gtk_editable_get_text(e)) }
}

pub fn set_entry(e: P, t: &str) {
    unsafe { gtk_editable_set_text(e, c(t).as_ptr()) };
}

/// Keeps `child` in the middle, no wider than `most`.
pub fn clamp(child: P, most: c_int) -> P {
    unsafe {
        let w = adw_clamp_new();
        adw_clamp_set_maximum_size(w, most);
        adw_clamp_set_tightening_threshold(w, most);
        adw_clamp_set_child(w, child);
        w
    }
}

/// A model of words, for lists to choose from.
pub fn strings<'a>(all: impl IntoIterator<Item = &'a str>) -> P {
    let all: Vec<_> = all.into_iter().map(c).collect();
    let mut ptrs: Vec<Str> = all.iter().map(|s| s.as_ptr()).collect();
    ptrs.push(NONE);
    unsafe { gtk_string_list_new(ptrs.as_ptr()) }
}

// ---------------------------------------------------------------- rows of settings

pub fn group(title: &str) -> P {
    unsafe {
        let g = adw_preferences_group_new();
        if !title.is_empty() {
            adw_preferences_group_set_title(g, c(&escape(title)).as_ptr());
        }
        g
    }
}

pub fn add_rows(group: P, rows: &[P]) {
    for r in rows {
        unsafe { adw_preferences_group_add(group, *r) };
    }
}

/// (Group titles are always markup.)
fn escape(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;")
}

fn titled(r: P, title: &str, sub: &str) -> P {
    unsafe {
        // Names of sites and people go in these: they're text, whatever's in them.
        adw_preferences_row_set_use_markup(r, 0);
        adw_preferences_row_set_title(r, c(title).as_ptr());
        if !sub.is_empty() {
            adw_action_row_set_subtitle(r, c(sub).as_ptr());
        }
    }
    r
}

pub fn set_subtitle(r: P, sub: &str) {
    unsafe { adw_action_row_set_subtitle(r, c(sub).as_ptr()) };
}

/// A row that says something, with `more` at its end.
pub fn action_row(title: &str, sub: &str, more: &[P]) -> P {
    let r = titled(unsafe { adw_action_row_new() }, title, sub);
    for w in more {
        unsafe { adw_action_row_add_suffix(r, *w) };
    }
    r
}

pub fn switch_row(title: &str, sub: &str, on: bool, f: impl Fn(&mut Browser, bool) + 'static) -> P {
    let r = titled(unsafe { adw_switch_row_new() }, title, sub);
    unsafe { adw_switch_row_set_active(r, on as c_int) };
    when_changed(r, "active", move |b| f(b, unsafe { adw_switch_row_get_active(r) } != 0));
    r
}

/// A row to choose one of `all` in. `f` gets its place among them.
pub fn choice_row(title: &str, sub: &str, all: &[&str], now: usize, f: impl Fn(&mut Browser, usize) + 'static) -> P {
    let r = titled(unsafe { adw_combo_row_new() }, title, sub);
    unsafe {
        let model = Obj::own(strings(all.iter().copied()));
        adw_combo_row_set_model(r, model.ptr());
        adw_combo_row_set_selected(r, now as c_uint);
    }
    when_changed(r, "selected", move |b| f(b, unsafe { adw_combo_row_get_selected(r) } as usize));
    r
}

pub fn entry_row(title: &str, text: &str) -> P {
    unsafe {
        let r = adw_entry_row_new();
        adw_preferences_row_set_title(r, c(&escape(title)).as_ptr());
        gtk_editable_set_text(r, c(text).as_ptr());
        r
    }
}

/// Adds a small word after a row's title, saying whose work it is.
pub fn tag(r: P, title: &str, word: &str) {
    unsafe {
        adw_preferences_row_set_use_markup(r, 1);
        adw_preferences_row_set_title(r, c(&format!("{}  <span size=\"small\" weight=\"bold\" alpha=\"50%\">{word}</span>", escape(title))).as_ptr());
    }
}

// ---------------------------------------------------------------- menus

pub struct Item {
    pub words: String,
    /// It's one of a few to choose from, and whether it's the one.
    pub ticked: Option<bool>,
    pub act: Act,
}

pub fn item(words: impl Into<String>, act: impl Fn(&mut Browser) + 'static) -> Item {
    Item { words: words.into(), ticked: None, act: Rc::new(act) }
}

/// Opens a menu under `parent`, or at a point in it.
pub fn menu(parent: P, sections: Vec<Vec<Item>>) {
    unsafe extern "C" fn closed(menu: P, _: P) {
        let menu = Obj::own(g_object_ref(menu));
        // What was chosen happens after it closes; then it can go.
        super::after(0.3, move || gtk_widget_unparent(menu.ptr()));
    }
    unsafe {
        let (model, group) = (Obj::own(g_menu_new()), Obj::own(g_simple_action_group_new()));
        let mut n = 0;
        for items in sections {
            let section = Obj::own(g_menu_new());
            for i in items {
                let name = c(&format!("i{n}"));
                let action = Obj::own(match i.ticked {
                    Some(on) => g_simple_action_new_stateful(name.as_ptr(), NULL, g_variant_new_boolean(on as c_int)),
                    None => g_simple_action_new(name.as_ptr(), NULL),
                });
                let act = i.act;
                connect(action.ptr(), "activate", run1 as *const (), Rc::new(move |_| {
                    let act = act.clone();
                    // Once the menu has let go of the keyboard.
                    super::after(0.05, move || with(move |b| act(b)));
                }));
                g_action_map_add_action(group.ptr(), action.ptr());
                let item = Obj::own(g_menu_item_new(c(&i.words.replace('_', "__")).as_ptr(), c(&format!("menu.i{n}")).as_ptr()));
                g_menu_append_item(section.ptr(), item.ptr());
                n += 1;
            }
            g_menu_append_section(model.ptr(), NONE, section.ptr());
        }
        let pop = gtk_popover_menu_new_from_model(model.ptr());
        gtk_widget_insert_action_group(pop, c"menu".as_ptr(), group.ptr());
        gtk_popover_set_has_arrow(pop, 0);
        gtk_popover_set_position(pop, 3);
        gtk_widget_set_parent(pop, parent);
        on(pop, "closed", closed as *const (), 0);
        gtk_popover_popup(pop);
    }
}

/// Something the app can do, for its menu. Its name there is "app.NAME".
pub fn action(app: P, name: &str, act: impl Fn(&mut Browser) + 'static) {
    unsafe {
        let a = Obj::own(g_simple_action_new(c(name).as_ptr(), NULL));
        let act: Act = Rc::new(act);
        connect(a.ptr(), "activate", run1 as *const (), Rc::new(move |_| {
            let act = act.clone();
            super::after(0.05, move || with(move |b| act(b)));
        }));
        g_action_map_add_action(app, a.ptr());
    }
}

/// A menu's model: sections of (words, action, the key for it).
pub fn menu_model(sections: &[&[(&str, &str, &str)]]) -> P {
    unsafe {
        let model = g_menu_new();
        for items in sections {
            let section = Obj::own(g_menu_new());
            for (words, action, key) in *items {
                let item = Obj::own(g_menu_item_new(c(words).as_ptr(), c(action).as_ptr()));
                if !key.is_empty() {
                    g_menu_item_set_attribute_value(item.ptr(), c"accel".as_ptr(), g_variant_new_string(c(key).as_ptr()));
                }
                g_menu_append_item(section.ptr(), item.ptr());
            }
            g_menu_append_section(model, NONE, section.ptr());
        }
        model
    }
}

// ---------------------------------------------------------------- dialogs

/// Asks before something that can't be undone. `f` runs if the answer is `word`.
pub fn confirm(b: &Browser, heading: &str, body: &str, word: &str, f: impl Fn(&mut Browser) + 'static) {
    unsafe extern "C" fn answered(_: P, answer: Str, act: P) {
        if text(answer) == "yes" {
            run0(NULL, act);
        }
    }
    unsafe {
        let d = adw_alert_dialog_new(c(heading).as_ptr(), c(body).as_ptr());
        adw_alert_dialog_add_response(d, c"no".as_ptr(), c"Cancel".as_ptr());
        adw_alert_dialog_add_response(d, c"yes".as_ptr(), c(word).as_ptr());
        adw_alert_dialog_set_response_appearance(d, c"yes".as_ptr(), 2);
        adw_alert_dialog_set_default_response(d, c"no".as_ptr());
        adw_alert_dialog_set_close_response(d, c"no".as_ptr());
        connect(d, "response", answered as *const (), Rc::new(f));
        let window = b.window;
        // Presenting it moves the focus, which calls back into Volant.
        later(move || adw_dialog_present(d, window));
    }
}

/// Says something at the foot of the window for a moment.
pub fn toast(b: &Browser, what: &str) {
    unsafe {
        let t = adw_toast_new(c(what).as_ptr());
        adw_toast_set_use_markup(t, 0);
        adw_toast_set_timeout(t, 2);
        adw_toast_overlay_add_toast(b.ui.toasts, t);
    }
}

/// Has the person choose a text file, and hands on what's in it.
pub fn choose_file(b: &Browser, title: &str, kind: &str, endings: &[&str], f: impl FnOnce(&mut Browser, String) + 'static) {
    type Chosen = Box<dyn FnOnce(&mut Browser, String)>;
    unsafe extern "C" fn chosen(d: P, res: P, data: P) {
        let f = Box::from_raw(data as *mut Chosen);
        let mut err = std::ptr::null_mut();
        let Some(file) = Obj::take(gtk_file_dialog_open_finish(d, res, &mut err)) else {
            take_error(err); // Changed their mind.
            return;
        };
        let path = take_text(g_file_get_path(file.ptr()));
        match std::fs::read(&path) {
            Ok(bytes) => with(move |b| f(b, String::from_utf8_lossy(&bytes).into_owned())),
            Err(e) => with(move |b| toast(b, &format!("That file couldn’t be read: {e}"))),
        }
    }
    let f: Chosen = Box::new(f);
    unsafe {
        let d = Obj::own(gtk_file_dialog_new());
        gtk_file_dialog_set_title(d.ptr(), c(title).as_ptr());
        let filter = Obj::own(gtk_file_filter_new());
        gtk_file_filter_set_name(filter.ptr(), c(kind).as_ptr());
        for e in endings {
            gtk_file_filter_add_suffix(filter.ptr(), c(e).as_ptr());
        }
        let filters = Obj::own(g_list_store_new(gtk_file_filter_get_type()));
        g_list_store_append(filters.ptr(), filter.ptr());
        gtk_file_dialog_set_filters(d.ptr(), filters.ptr());
        gtk_file_dialog_open(d.ptr(), b.window, NULL, chosen, Box::into_raw(Box::new(f)) as P);
    }
}
