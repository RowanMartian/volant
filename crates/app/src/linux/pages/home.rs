//! The new tab page: a search field, favourites, and the weather if it's wanted.

use super::{News, Page};
use crate::os::ffi::*;
use crate::os::gtk::{self, add, clamp, class, column, icon, icon_button, label, on_press, row, set_text, show, tip, when, word_button, words, CENTER, END, START};
use crate::os::{actions, after, menu, theme, ui, with, Browser};
use crate::shared::pages::handle;
use crate::shared::{favicons, spaces, weather};
use std::cell::{Cell, RefCell};
use std::ffi::{c_int, c_uint};
use std::rc::{Rc, Weak};
use std::time::Instant;
use volant_core::json::{self, Value};
use volant_core::omnibox;
use volant_core::search;
use volant_core::tabs::TabId;

/// Favourites side by side.
const ACROSS: usize = 5;
const TILE: c_int = 48;

struct Home {
    root: P,
    /// It shows less: nothing that says whose it is.
    private: bool,
    field: P,
    sites: P,
    /// The favourites as the editor lists them.
    list: P,
    listed: RefCell<Vec<P>>,
    add_url: P,
    add_name: P,
    add_error: P,
    weather: P,
    sky: P,
    degrees: P,
    outlook: P,
    place: P,
    city: P,
    unit: P,
    weather_error: P,
}

impl Page for Rc<Home> {
    fn root(&self) -> P {
        self.root
    }
    fn focus(&self) {
        unsafe {
            gtk_widget_grab_focus(self.field);
            gtk_editable_select_region(self.field, 0, -1);
        }
    }
    fn search(&self) -> bool {
        self.focus();
        true
    }
    fn hear(&self, b: &Browser, news: &News) {
        match news {
            News::Favorites(why) => {
                set_text(self.add_error, why);
                show(self.add_error, !why.is_empty());
                if why.is_empty() {
                    gtk::set_entry(self.add_url, "");
                    gtk::set_entry(self.add_name, "");
                    self.show_favorites(b);
                }
            }
            News::Icon(host) if b.favorites.list.iter().any(|f| omnibox::host(&f.url) == *host) => self.show_favorites(b),
            News::Weather(Ok(raw)) => {
                show(self.weather_error, false);
                self.show_weather(b, raw);
            }
            News::Weather(Err(why)) => self.say_weather(why),
            News::Place(raw) => {
                let raw = raw.to_string();
                let me = Rc::downgrade(self);
                crate::os::later(move || with(move |b| if let Some(me) = me.upgrade() { me.place_found(b, &raw) }));
            }
            _ => {}
        }
    }
}

impl Home {
    fn show_favorites(self: &Rc<Self>, b: &Browser) {
        unsafe {
            gtk_flow_box_remove_all(self.sites);
            gtk_flow_box_set_max_children_per_line(self.sites, b.favorites.list.len().clamp(1, ACROSS) as c_uint);
            for f in &b.favorites.list {
                // (The button in it is what gets the focus.)
                let place = gtk_flow_box_child_new();
                gtk_widget_set_focusable(place, 0);
                gtk_flow_box_child_set_child(place, favorite(b, &f.url, &f.title));
                gtk_flow_box_append(self.sites, place);
            }
        }
        for r in self.listed.borrow_mut().drain(..) {
            unsafe { adw_preferences_group_remove(self.list, r) };
        }
        let mut listed = Vec::new();
        for (i, f) in b.favorites.list.iter().enumerate() {
            let host = omnibox::host(&f.url).to_string();
            let url = f.url.clone();
            let remove = icon_button(icon("window-close", 16), "Remove");
            class(remove, "circular");
            let (me, gone) = (Rc::downgrade(self), url.clone());
            gtk::when_clicked(remove, move |b| {
                handle(b, None, "favRemove", &gone);
                if let Some(me) = me.upgrade() {
                    me.show_favorites(b);
                }
            });
            let r = gtk::action_row(if f.title.is_empty() { &host } else { &f.title }, &host, &[remove]);
            let small = ui::SiteIcon::new(24);
            class(small.root, "big");
            let found = big_icon(b, &url);
            small.put(&host, found.as_ref().map(|f| f.0 .ptr()));
            unsafe {
                adw_action_row_add_prefix(r, small.root);
                adw_action_row_add_prefix(r, icon("list-drag-handle", 16));
            }
            self.can_move(r, i);
            listed.push(r);
        }
        gtk::add_rows(self.list, &listed);
        *self.listed.borrow_mut() = listed;
    }

    /// Rows of the editor can be dragged into another order.
    fn can_move(self: &Rc<Self>, r: P, i: usize) {
        type Drop = (Weak<Home>, usize);
        unsafe extern "C" fn dropped(_: P, value: P, _: f64, _: f64, data: P) -> c_int {
            let (me, to) = &*(data as *const Drop);
            let (me, from, to) = (me.clone(), g_value_get_int(value), *to);
            crate::os::later(move || {
                with(move |b| {
                    handle(b, None, "favMove", &format!("{from}\t{to}"));
                    if let Some(me) = me.upgrade() {
                        me.show_favorites(b);
                    }
                })
            });
            1
        }
        unsafe extern "C" fn gone(data: P, _: P) {
            drop(Box::from_raw(data as *mut Drop));
        }
        const INT: usize = 6 << 2;
        const MOVE: c_uint = 2;
        unsafe {
            let drag = gtk_drag_source_new();
            g_object_set(drag, c"actions".as_ptr(), MOVE, NONE);
            let what = Obj::own(gdk_content_provider_new_typed(INT, i as c_int));
            gtk_drag_source_set_content(drag, what.ptr());
            gtk_widget_add_controller(r, drag);
            let drop = gtk_drop_target_new(INT, MOVE);
            let data: Box<Drop> = Box::new((Rc::downgrade(self), i));
            g_signal_connect_data(drop, c"drop".as_ptr(), dropped as *const (), Box::into_raw(data) as P, gone as *const () as P, 0);
            gtk_widget_add_controller(r, drop);
        }
    }

    fn say_weather(&self, why: &str) {
        set_text(self.weather_error, why);
        show(self.weather_error, !why.is_empty());
    }

    fn show_weather(&self, b: &Browser, raw: &str) {
        let s = &b.settings;
        let sky = Sky::read(raw).filter(|_| s.weather && !s.weather_place.is_empty() && !self.private);
        show(self.weather, sky.is_some());
        let Some(sky) = sky else { return };
        gtk::set_icon(self.sky, sky.icon);
        set_text(self.degrees, &format!("{}°", sky.now));
        let range = sky.range.map(|(high, low)| format!(" · H {high}° L {low}°")).unwrap_or_default();
        set_text(self.outlook, &format!("{}{range}", sky.words));
        set_text(self.place, &s.weather_place);
    }

    /// What was found for the city that was typed.
    fn place_found(&self, b: &mut Browser, raw: &str) {
        let found = json::parse(raw);
        let Some(g) = found.as_ref().and_then(|d| d.get("results")).and_then(|r| r.as_array().first()) else {
            return self.say_weather("Couldn’t find that city.");
        };
        let name = g.str_at("name").unwrap_or_default();
        let more = g.str_at("admin1").filter(|a| *a != name).or(g.str_at("country"));
        let place = more.map_or(name.to_string(), |m| format!("{name}, {m}"));
        let (Some(Value::Num(lat)), Some(Value::Num(lon))) = (g.get("latitude"), g.get("longitude")) else { return };
        gtk::set_entry(self.city, &place);
        self.say_weather("");
        handle(b, None, "set", &format!("weather_place={place}"));
        handle(b, None, "set", &format!("weather_at={lat},{lon}"));
        weather::refresh(b);
    }
}

/// The weather, out of Open-Meteo's answer.
#[derive(Debug, PartialEq)]
struct Sky {
    now: i64,
    range: Option<(i64, i64)>,
    words: &'static str,
    icon: &'static str,
}

impl Sky {
    fn read(raw: &str) -> Option<Self> {
        let d = json::parse(raw)?;
        let num = |v: Option<&Value>| match v {
            Some(Value::Num(n)) => Some(n.round() as i64),
            _ => None,
        };
        let now = d.get("current")?;
        let first = |k: &str| num(d.get("daily").and_then(|x| x.get(k)).and_then(|v| v.as_array().first()));
        let day = num(now.get("is_day")) != Some(0);
        // WMO weather codes.
        let (words, icon) = match num(now.get("weather_code")).unwrap_or(-1) {
            0 => ("Clear", if day { "weather-clear" } else { "weather-clear-night" }),
            1 => ("Mostly clear", if day { "weather-few-clouds" } else { "weather-few-clouds-night" }),
            2 => ("Partly cloudy", if day { "weather-few-clouds" } else { "weather-few-clouds-night" }),
            3 => ("Cloudy", "weather-overcast"),
            45 | 48 => ("Fog", "weather-fog"),
            51..=57 => ("Drizzle", "weather-showers-scattered"),
            61..=67 | 80..=82 => ("Rain", "weather-showers"),
            71..=77 | 85 | 86 => ("Snow", "weather-snow"),
            95.. => ("Thunderstorms", "weather-storm"),
            _ => ("", "weather-overcast"),
        };
        Some(Self { now: num(now.get("temperature_2m"))?, range: first("temperature_2m_max").zip(first("temperature_2m_min")), words, icon })
    }
}

/// A favourite's saved icon, and how big to show it on a tile.
fn big_icon(b: &Browser, url: &str) -> Option<(Obj, c_int)> {
    let host = omnibox::host(url);
    if let Some(t) = favicons::serve(b, &host.to_ascii_lowercase()).and_then(|(_, bytes)| ui::picture(&bytes)) {
        let px = if fills_tile(&t) { TILE } else { unsafe { gdk_texture_get_width(t.ptr()) }.clamp(16, 32) };
        return Some((t, px));
    }
    b.icons.get(host).map(|i| (i.clone(), 24))
}

/// A big icon with a background of its own (an apple-touch-icon) fills its tile;
/// anything else sits inside it. (A white one would vanish on a light page.)
fn fills_tile(t: &Obj) -> bool {
    unsafe {
        let (w, h) = (gdk_texture_get_width(t.ptr()), gdk_texture_get_height(t.ptr()));
        if !(100..=2048).contains(&w) || (w - h).abs() > 2 {
            return false;
        }
        let (w, h) = (w as usize, h as usize);
        let mut px = vec![0u8; w * h * 4];
        gdk_texture_download(t.ptr(), px.as_mut_ptr(), w * 4);
        let inset = w / 24;
        let at = |x: usize, y: usize| &px[(y * w + x) * 4..][..4];
        let corners = [at(inset, inset), at(w - 1 - inset, inset), at(inset, h - 1 - inset), at(w - 1 - inset, h - 1 - inset)];
        let solid = corners.iter().all(|c| c[3] > 250);
        solid && !corners.iter().all(|c| c[..3].iter().all(|v| *v > 235))
    }
}

/// A favourite on the page: its icon on a tile, and its name.
fn favorite(b: &Browser, url: &str, title: &str) -> P {
    let host = omnibox::host(url).to_string();
    let i = ui::SiteIcon::new(24);
    let found = big_icon(b, url);
    if let Some((_, px)) = &found {
        i.size(*px);
    }
    i.put(&host, found.as_ref().map(|f| f.0 .ptr()));
    class(i.root, "tile");
    let name = label(if title.is_empty() { &host } else { title });
    class(name, "caption");
    let col = column(8);
    unsafe {
        gtk_widget_set_halign(i.root, CENTER);
        gtk_widget_set_overflow(i.root, 1);
        gtk_label_set_xalign(name, 0.5);
        gtk_label_set_max_width_chars(name, 1);
    }
    add(col, &[i.root, name]);
    let w = gtk::button(col, &omnibox::display(url));
    class(w, "flat favourite");
    unsafe { gtk_widget_set_size_request(w, 100, -1) };
    let to = url.to_string();
    when(w, "clicked", move |b| actions::navigate(b, &to));
    let to = url.to_string();
    on_press(w, 2, move |b, _, _| {
        actions::open_tab(b, &to, false);
    });
    w
}

pub fn make(b: &mut Browser, id: TabId) -> Rc<dyn Page> {
    let private = spaces::is_private(b, id);
    unsafe {
        let root = gtk_overlay_new();
        class(root, "page home");
        let col = column(0);
        gtk_widget_set_valign(col, CENTER);
        gtk_widget_set_margin_bottom(col, 150);
        gtk_widget_set_margin_top(col, 40);
        gtk_widget_set_margin_start(col, 18);
        gtk_widget_set_margin_end(col, 18);
        let mark = wordmark(280, true);
        gtk_widget_set_halign(mark, CENTER);
        gtk_widget_set_margin_bottom(mark, 30);
        class(mark, "come");
        let field = gtk_entry_new();
        gtk_entry_set_placeholder_text(field, c(&format!("Search {} or enter an address", search::engine(&b.settings.engine).name)).as_ptr());
        gtk_entry_set_icon_from_icon_name(field, 0, c"system-search-symbolic".as_ptr());
        g_object_set(field, c"primary-icon-activatable".as_ptr(), 0 as c_int, NONE);
        when(field, "activate", move |b| {
            let typed = gtk::entry_text(field);
            crate::os::later(move || with(move |b| handle(b, None, "go", &typed)));
            let _ = b;
        });
        when(field, "changed", move |b| handle(b, None, "typing", gtk::entry_text(field).trim()));
        let sites = gtk_flow_box_new();
        gtk_flow_box_set_homogeneous(sites, 1);
        gtk_flow_box_set_selection_mode(sites, 0);
        gtk_flow_box_set_column_spacing(sites, 8);
        gtk_flow_box_set_row_spacing(sites, 8);
        gtk_widget_set_halign(sites, CENTER);
        gtk_widget_set_margin_top(sites, 36);
        let search = clamp(field, 560);
        class(search, "come second");
        class(sites, "come third");
        add(col, &[mark, search]);
        if private {
            let said = words("These tabs keep no history, and their cookies and site data go when the last one closes. Downloads and favourites stay. Your network and the sites you visit can still see you.", "dim-label");
            gtk_label_set_justify(said, 2);
            gtk_label_set_xalign(said, 0.5);
            gtk_widget_set_margin_top(said, 28);
            add(col, &[clamp(said, 460)]);
        }
        add(col, &[sites]);
        let scroll = gtk_scrolled_window_new();
        gtk_scrolled_window_set_policy(scroll, 2, 1);
        gtk_scrolled_window_set_child(scroll, col);
        gtk_overlay_set_child(root, scroll);

        // ---- the weather, in the corner
        let weather = row(14);
        class(weather, "weather");
        gtk_widget_set_halign(weather, END);
        gtk_widget_set_valign(weather, START);
        let sky = icon("weather-clear", 36);
        let (degrees, outlook, place) = (words("", "degrees numeric"), words("", "caption dim-label"), words("", "caption dim-label"));
        let col = column(2);
        add(col, &[degrees, outlook, place]);
        add(weather, &[sky, col]);
        show(weather, false);
        gtk_overlay_add_overlay(root, weather);

        // ---- the pencil, and what it opens
        let list = gtk::group("Favourites");
        adw_preferences_group_set_description(list, c"The sites you want one click away. Drag them into order.".as_ptr());
        let (add_url, add_name) = (gtk_entry_new(), gtk_entry_new());
        gtk_entry_set_placeholder_text(add_url, c"Site address".as_ptr());
        gtk_entry_set_placeholder_text(add_name, c"Name (optional)".as_ptr());
        let save = move |b: &mut Browser| {
            let url = gtk::entry_text(add_url).trim().to_string();
            if !url.is_empty() {
                handle(b, None, "favAdd", &format!("{url}\t{}", gtk::entry_text(add_name).trim()));
            }
        };
        let line = row(6);
        for e in [add_url, add_name] {
            gtk_widget_set_hexpand(e, 1);
            g_object_set(e, c"width-chars".as_ptr(), 10 as c_int, NONE);
            when(e, "activate", save);
        }
        add(line, &[add_url, add_name, word_button("Add", "suggested-action", save)]);
        let add_error = words("", "error caption");
        show(add_error, false);
        let adding = column(6);
        add(adding, &[line, add_error]);

        let widgets = gtk::group("Weather");
        adw_preferences_group_set_description(widgets, c"Forecasts from Open-Meteo. Only the city you choose is sent.".as_ptr());
        let city = gtk::entry_row("City", &b.settings.weather_place);
        adw_entry_row_set_show_apply_button(city, 1);
        let unit = gtk::choice_row("Temperature", "", &["Celsius", "Fahrenheit"], (b.settings.weather_unit == "f") as usize, |b, i| {
            handle(b, None, "set", &format!("weather_unit={}", ["c", "f"][i.min(1)]));
            weather::refresh(b);
        });
        let on = b.settings.weather;
        let me: Rc<RefCell<Weak<Home>>> = Rc::default();
        let m = me.clone();
        let switch = gtk::switch_row("Show the Weather", "", on, move |b, on| {
            handle(b, None, "set", &format!("weather={}", on as u8));
            let Some(me) = m.borrow().upgrade() else { return };
            show(me.city, on);
            show(me.unit, on);
            if on && !b.settings.weather_place.is_empty() {
                weather::refresh(b);
            } else {
                me.show_weather(b, "");
            }
        });
        show(city, on);
        show(unit, on);
        let m = me.clone();
        when(city, "apply", move |_| {
            let typed = gtk::entry_text(city);
            if let Some(me) = m.borrow().upgrade().filter(|_| !typed.trim().is_empty()) {
                me.say_weather("");
                weather::find_place(typed.trim());
            }
        });
        gtk::add_rows(widgets, &[switch, city, unit]);
        let weather_error = words("", "error caption");
        show(weather_error, false);
        let inside = column(18);
        for (side, n) in [(gtk_widget_set_margin_top as unsafe extern "C" fn(P, c_int), 12), (gtk_widget_set_margin_bottom, 12), (gtk_widget_set_margin_start, 12), (gtk_widget_set_margin_end, 12)] {
            side(inside, n);
        }
        gtk_widget_set_size_request(inside, 360, -1);
        add(inside, &[list, adding, widgets, weather_error]);
        let holder = gtk_scrolled_window_new();
        gtk_scrolled_window_set_policy(holder, 2, 1);
        gtk_scrolled_window_set_propagate_natural_height(holder, 1);
        gtk_scrolled_window_set_max_content_height(holder, 560);
        gtk_scrolled_window_set_child(holder, inside);
        let pop = gtk_popover_new();
        let paper = menu::dress(pop, holder, holder);
        class(pop, "up");
        // Its edge over the button's, not past the window's. (There's room round it.)
        gtk_widget_set_halign(pop, END);
        gtk_popover_set_offset(pop, super::super::water::BANK as i32, 8);
        when(pop, "map", move |_| paper.pour(1.0, 40.0, true));
        let edit = gtk_menu_button_new();
        gtk_menu_button_set_icon_name(edit, c"document-edit-symbolic".as_ptr());
        gtk_menu_button_set_direction(edit, 0);
        gtk_menu_button_set_popover(edit, pop);
        class(edit, "edit");
        tip(edit, "Edit your home page");
        gtk_widget_set_halign(edit, END);
        gtk_widget_set_valign(edit, END);
        gtk_overlay_add_overlay(root, edit);
        show(edit, !private);
        show(sites, !private);

        let home = Rc::new(Home { root, private, field, sites, list, listed: RefCell::default(), add_url, add_name, add_error, weather, sky, degrees, outlook, place, city, unit, weather_error });
        *me.borrow_mut() = Rc::downgrade(&home);
        // It lives as long as its widgets.
        let kept = home.clone();
        when(root, "destroy", move |_| {
            let _ = &kept;
        });
        if !private {
            favicons::ensure(b);
            home.show_favorites(b);
            if on {
                match weather::cached(b).map(str::to_string) {
                    Some(raw) => home.show_weather(b, &raw),
                    None => weather::refresh(b),
                }
            }
        }
        Rc::new(home)
    }
}

// ---------------------------------------------------------------- the wordmark

/// A point of light drifting through the letters.
struct Glint {
    at: (f64, f64),
    size: f64,
    bright: f64,
    drift: f64,
    secs: f64,
    ahead: f64,
}

struct Mark {
    /// The V, and the letters after it.
    v: P,
    letters: P,
    glints: RefCell<Vec<Glint>>,
    since: Cell<Instant>,
    moving: Cell<bool>,
}

/// The size it's drawn at in the artwork.
const MARK: (f64, f64) = (546.9, 120.0);

/// The outlines in an SVG file of ours, in order.
fn outlines(svg: &str) -> Vec<P> {
    svg.split(" d=\"").skip(1).filter_map(|s| s.split('"').next()).map(|d| unsafe { gsk_path_parse(c(d).as_ptr()) }).collect()
}

/// Volant's name, `wide` across. `alive`: with the light in it.
pub fn wordmark(wide: c_int, alive: bool) -> P {
    thread_local!(static PATHS: Vec<P> = outlines(include_str!("../../../../../assets/wordmark-light.svg")));
    unsafe extern "C" fn gone(p: P) {
        drop(Rc::from_raw(p as *const Mark));
    }
    unsafe {
        let area = gtk_drawing_area_new();
        gtk_widget_set_size_request(area, wide, (wide as f64 * MARK.1 / MARK.0).round() as c_int);
        let (v, letters) = PATHS.with(|p| (p[0], p[1]));
        let mark = Rc::new(Mark { v, letters, glints: RefCell::default(), since: Cell::new(Instant::now()), moving: Cell::new(false) });
        let weak = Rc::downgrade(&mark);
        gtk_drawing_area_set_draw_func(area, draw_mark, Rc::into_raw(mark) as P, Some(gone));
        if alive {
            when(area, "map", move |b| {
                if b.settings.motion && !theme::calm(b) && weak.upgrade().is_some_and(|m| !m.moving.replace(true)) {
                    if let Some(m) = weak.upgrade() {
                        m.since.set(Instant::now());
                    }
                    shine(area, weak.clone(), b.window);
                }
            });
        }
        area
    }
}

/// How long there's light in it, once it's there to see.
const SHINES: f64 = 40.0;

/// Moves the light on, a few times a second, while anyone could be looking, until it fades.
fn shine(area: P, mark: Weak<Mark>, window: P) {
    let seen = unsafe { gtk_window_is_active(window) != 0 };
    after(if seen { 0.08 } else { 1.0 }, move || {
        let Some(m) = mark.upgrade() else { return };
        unsafe {
            if gtk_widget_get_mapped(area) == 0 || m.since.get().elapsed().as_secs_f64() > SHINES {
                m.moving.set(false);
                return;
            }
            if seen {
                gtk_widget_queue_draw(area);
            }
        }
        shine(area, mark, window);
    });
}

unsafe extern "C" fn draw_mark(area: P, cr: P, w: c_int, _: c_int, data: P) {
    let mark = &*(data as *const Mark);
    let mut col = Color::default();
    gtk_widget_get_color(area, &mut col);
    let scale = w as f64 / MARK.0;
    cairo_scale(cr, scale, scale);
    cairo_set_fill_rule(cr, 1);
    gsk_path_to_cairo(mark.v, cr);
    cairo_set_source_rgba(cr, 0.0, 0x88 as f64 / 255.0, 0xfe as f64 / 255.0, 1.0);
    cairo_fill(cr);
    gsk_path_to_cairo(mark.letters, cr);
    if mark.glints.borrow().is_empty() {
        *mark.glints.borrow_mut() = place_glints(cr);
    }
    cairo_set_source_rgba(cr, col.r as f64, col.g as f64, col.b as f64, col.a as f64);
    cairo_fill(cr);
    if !mark.moving.get() {
        return;
    }
    gsk_path_to_cairo(mark.letters, cr);
    cairo_clip(cr);
    // Light on dark letters, and a blue one on white letters.
    let light = if col.r > 0.5 { (0.1, 0.55, 1.0) } else { (1.0, 1.0, 1.0) };
    let t = mark.since.get().elapsed().as_secs_f64();
    let left = ((SHINES - t) / 4.0).clamp(0.0, 1.0);
    for g in mark.glints.borrow().iter() {
        let at = ((t + g.ahead) / g.secs).fract();
        // There for the middle part of its time, brightest halfway.
        let up = ((at - 0.3) / 0.4).clamp(0.0, 1.0);
        let shows = (up * std::f64::consts::PI).sin() * left;
        if shows <= 0.01 {
            continue;
        }
        cairo_save(cr);
        cairo_translate(cr, g.at.0 + g.drift * (at - 0.5), g.at.1);
        let s = g.size * (0.4 + 0.6 * shows);
        cairo_scale(cr, s, s);
        star(cr);
        cairo_set_source_rgba(cr, light.0, light.1, light.2, g.bright * shows);
        cairo_fill(cr);
        cairo_restore(cr);
    }
}

/// A four-pointed star, one unit from its middle to its points.
unsafe fn star(cr: P) {
    thread_local!(static STAR: P = unsafe { gsk_path_parse(c"M0-1C.12-.12.12-.12 1 0 .12.12.12.12 0 1-.12.12-.12.12-1 0-.12-.12-.12-.12 0-1Z".as_ptr()) });
    cairo_new_path(cr);
    STAR.with(|s| gsk_path_to_cairo(*s, cr));
}

/// Finds places for them on the letters, whose outline is `cr`'s path. Always the same ones.
unsafe fn place_glints(cr: P) -> Vec<Glint> {
    let mut seed = 11u64;
    let mut any = move || {
        seed = seed * 16807 % 2147483647;
        seed as f64 / 2147483647.0
    };
    let mut all = Vec::new();
    for _ in 0..2000 {
        let at = (128.0 + any() * (MARK.0 - 128.0), 46.0 + any() * 62.0);
        if cairo_in_fill(cr, at.0, at.1) != 0 {
            all.push(Glint { at, size: 3.6 + any() * 4.0, bright: 0.5 + any() * 0.35, drift: 2.0 + any() * 5.0, secs: 5.5 + any() * 5.0, ahead: any() * 10.0 });
            if all.len() == 14 {
                break;
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::Sky;

    #[test]
    fn reads_a_forecast() {
        let raw = r#"{"current":{"temperature_2m":7.4,"weather_code":2,"is_day":0},"daily":{"temperature_2m_max":[9.6],"temperature_2m_min":[-2.3]}}"#;
        assert_eq!(Sky::read(raw), Some(Sky { now: 7, range: Some((10, -2)), words: "Partly cloudy", icon: "weather-few-clouds-night" }));
        assert_eq!(Sky::read("{}"), None);
        assert_eq!(Sky::read(""), None);
    }
}
