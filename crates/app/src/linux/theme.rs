//! The palette as a GTK style sheet, following the desktop's light or dark setting.

use super::ffi::*;
use super::{web, with, Browser};
pub use crate::shared::palette::{Rgba, Theme, DARK, LIGHT, PRIVATE};
use std::cell::Cell;
use std::ffi::c_int;
use volant_core::store::Appearance;

thread_local! {
    static CURRENT: Cell<Theme> = const { Cell::new(LIGHT) };
    static PROVIDER: Cell<P> = const { Cell::new(NULL) };
    /// Whether the desktop prefers dark.
    static DESKTOP_DARK: Cell<bool> = const { Cell::new(false) };
}

pub fn current() -> Theme {
    CURRENT.with(|c| c.get())
}

/// Sets up the style sheet, then asks the desktop which look it prefers.
pub fn start(b: &mut Browser) {
    unsafe {
        let p = gtk_css_provider_new();
        // Above the desktop theme and its own overrides (user is 800).
        gtk_style_context_add_provider_for_display(gdk_display_get_default(), p, 700);
        PROVIDER.with(|c| c.set(p));
        refresh(b);
        g_bus_get(2, NULL, got_bus, NULL);
    }
}

const PORTAL: &std::ffi::CStr = c"org.freedesktop.portal.Desktop";
const PATH: &std::ffi::CStr = c"/org/freedesktop/portal/desktop";
const SETTINGS: &std::ffi::CStr = c"org.freedesktop.portal.Settings";

/// Every desktop answers this the same way, through its portal.
unsafe extern "C" fn got_bus(_: P, res: P, _: P) {
    let mut err = std::ptr::null_mut();
    let bus = g_bus_get_finish(res, &mut err);
    if bus.is_null() {
        take_error(err);
        return; // No session bus: stay light.
    }
    let args = [g_variant_new_string(c"org.freedesktop.appearance".as_ptr()), g_variant_new_string(c"color-scheme".as_ptr())];
    let args = g_variant_new_tuple(args.as_ptr(), 2);
    g_dbus_connection_call(bus, PORTAL.as_ptr(), PATH.as_ptr(), SETTINGS.as_ptr(), c"Read".as_ptr(), args, NULL, 0, 5000, NULL, got_scheme, NULL);
    // The connection lives as long as Volant does.
    g_dbus_connection_signal_subscribe(bus, PORTAL.as_ptr(), SETTINGS.as_ptr(), c"SettingChanged".as_ptr(), PATH.as_ptr(), c"org.freedesktop.appearance".as_ptr(), 0, scheme_changed, NULL, NULL);
}

/// Reads the number inside however many variants it's wrapped in: 1 is dark.
unsafe fn scheme(v: P) {
    let v = if g_variant_is_of_type(v, c"v".as_ptr()) != 0 { return scheme(g_variant_get_variant(v)) } else { v };
    if g_variant_is_of_type(v, c"u".as_ptr()) != 0 {
        let dark = g_variant_get_uint32(v) == 1;
        if DESKTOP_DARK.with(|d| d.replace(dark)) != dark {
            with(refresh);
        }
    }
}

unsafe extern "C" fn got_scheme(bus: P, res: P, _: P) {
    let mut err = std::ptr::null_mut();
    let r = g_dbus_connection_call_finish(bus, res, &mut err);
    if r.is_null() {
        take_error(err);
    } else {
        scheme(g_variant_get_child_value(r, 0));
        g_variant_unref(r);
    }
}

unsafe extern "C" fn scheme_changed(_: P, _: Str, _: Str, _: Str, _: Str, args: P, _: P) {
    let key = text(g_variant_get_string(g_variant_get_child_value(args, 1), std::ptr::null_mut()));
    if key == "color-scheme" {
        scheme(g_variant_get_child_value(args, 2));
    }
}

/// The person chose an appearance in Settings.
pub fn apply(b: &mut Browser, _: Appearance) {
    refresh(b);
}

/// Private tabs look different: the space in front may have changed.
pub fn follow(b: &mut Browser) {
    if (current() == PRIVATE) != b.tabs.is_private() {
        refresh(b);
    }
}

/// Works out the look and repaints everything in it.
pub fn refresh(b: &mut Browser) {
    let dark = match b.settings.appearance {
        Appearance::System => DESKTOP_DARK.with(|d| d.get()),
        Appearance::Light => false,
        Appearance::Dark => true,
    };
    let dark = dark || b.tabs.is_private();
    let t = if b.tabs.is_private() { PRIVATE } else if dark { DARK } else { LIGHT };
    CURRENT.with(|c| c.set(t));
    unsafe {
        // Pages follow this too (prefers-color-scheme).
        g_object_set(gtk_settings_get_default(), c"gtk-application-prefer-dark-theme".as_ptr(), dark as c_int, NONE);
        gtk_css_provider_load_from_data(PROVIDER.with(|p| p.get()), c(&css(&t)).as_ptr(), -1);
    }
    for w in b.webs.values() {
        web::paint_background(w.view.0);
    }
}

fn hex(c: Rgba) -> String {
    format!("rgba({},{},{},{})", (c.0 * 255.0).round(), (c.1 * 255.0).round(), (c.2 * 255.0).round(), c.3)
}

fn css(t: &Theme) -> String {
    let v = [
        ("$side", t.side),
        ("$content", t.content),
        ("$panel", t.panel),
        ("$fill", t.fill),
        ("$hover", t.hover),
        ("$active", t.active),
        ("$text2", t.text2),
        ("$text3", t.text3),
        ("$text", t.text),
        ("$accentsoft", t.accent_soft),
        ("$accent", t.accent),
        ("$scrim", t.scrim),
    ];
    v.iter().fold(CSS.to_string(), |s, (k, c)| s.replace(k, &hex(*c)))
}

/// (GTK gives an overlay's children classes like "top" and "left": not names for ours.)
/// Everything starts flat, whatever the desktop's theme does.
const CSS: &str = "
window.volant, window.volant * { border: none; box-shadow: none; background-image: none; outline: none; text-shadow: none; }
window.volant { background-color: $side; color: $text; font-size: 13px; }
window.volant label { background: none; }
window.volant button { background-color: transparent; color: $text2; border-radius: 8px; padding: 0; min-width: 0; min-height: 0; }
window.volant button:hover { background-color: $hover; }
window.volant button:active { background-color: $active; }
window.volant button:focus-visible { background-color: $active; }
window.volant button:disabled { color: $text3; opacity: .55; background: none; }
window.volant button.icon { min-width: 28px; min-height: 28px; }
window.volant windowcontrols button { min-width: 24px; min-height: 24px; margin: 2px; color: $text2; }
window.volant windowcontrols button image { background: none; }
window.volant scrolledwindow, window.volant viewport { background: none; }
window.volant .side { padding: 8px 10px 10px 10px; }
window.volant .toprow { min-height: 38px; }
window.volant .address { background-color: $fill; border-radius: 10px; padding: 0 5px 0 0; margin: 4px 0 8px 0; min-height: 36px; color: $text; }
window.volant .address button.go { padding: 0 4px 0 11px; min-height: 36px; color: $text; border-radius: 10px; font-weight: 500; }
window.volant .address button.go:hover { background: none; }
window.volant .address button.go.dim { color: $text2; }
window.volant .address button.icon { min-width: 26px; min-height: 24px; border-radius: 7px; }
window.volant .address button.on { color: $accent; }
window.volant .address button.off { color: $text3; }
window.volant button.newtab { min-height: 32px; padding: 0 10px; margin-bottom: 6px; }
window.volant button.space { min-height: 24px; padding: 0 8px; margin: 0 0 6px 4px; border-radius: 7px; font-size: 11.5px; font-weight: 500; }
window.volant button.space.named { background-color: $fill; }
window.volant .tab { border-radius: 8px; min-height: 34px; padding: 0 5px 0 10px; margin-bottom: 2px; }
window.volant .tab:hover { background-color: $hover; }
window.volant .tab.front { background-color: $active; }
window.volant .tab.asleep > label { color: $text2; }
window.volant .tab.last-pin { margin-bottom: 14px; }
window.volant .tab button { min-width: 22px; min-height: 22px; border-radius: 6px; opacity: 0; }
window.volant .tab:hover button, window.volant .tab.front button { opacity: 1; }
window.volant .tab.pinned button { opacity: 0; }
window.volant .tab .pin { color: $text3; }
window.volant .letter { color: white; border-radius: 4px; font-size: 9px; font-weight: 700; min-width: 16px; min-height: 16px; }
window.volant .big .letter { border-radius: 6px; font-size: 13px; min-width: 24px; min-height: 24px; }
window.volant .footer { padding-top: 6px; }
window.volant button.downloads { padding: 0 8px; font-size: 11.5px; font-weight: 500; min-height: 28px; }
window.volant .stage { background-color: $content; border-radius: 10px; margin: 8px 8px 8px 0; }
window.volant .stage.alone { margin-left: 8px; margin-top: 0; }
window.volant .stage.full { margin: 0; border-radius: 0; }
window.volant .loadbar { background-color: $accent; border-radius: 0 2px 2px 0; }
window.volant .scrim { background-color: $scrim; }
window.volant .panel { background-color: $panel; border-radius: 14px; padding: 8px; color: $text; }
window.volant .panel entry { background: none; color: $text; min-height: 42px; font-size: 17px; padding: 0 8px; caret-color: $accent; }
window.volant .panel entry selection { background-color: $accentsoft; color: $text; }
window.volant .panel entry > text > placeholder { color: $text3; }
window.volant .row { border-radius: 9px; min-height: 44px; padding: 0 12px; }
window.volant .row.on { background-color: $accentsoft; }
window.volant .row .sub { color: $text2; font-size: 11.5px; }
window.volant .bar { background-color: $panel; border-radius: 11px; padding: 5px 6px; margin: 10px; color: $text; }
window.volant .bar entry { background-color: $fill; color: $text; border-radius: 7px; min-height: 28px; min-width: 190px; padding: 0 9px; caret-color: $accent; }
window.volant .bar entry selection { background-color: $accentsoft; color: $text; }
window.volant .bar .count { color: $text2; margin: 0 6px; }
window.volant .bar button.word { padding: 0 12px; min-height: 28px; font-weight: 500; background-color: $fill; color: $text; margin-left: 6px; }
window.volant .bar button.word.yes { background-color: $accent; color: white; }
popover.menu, popover.menu > contents { box-shadow: none; border: none; background-image: none; }
popover.menu > contents { background-color: $panel; color: $text; border-radius: 11px; padding: 5px; }
popover.menu button { background: none; border: none; box-shadow: none; color: $text; border-radius: 7px; padding: 0 12px; min-height: 30px; font-weight: 400; }
popover.menu button:hover { background-color: $hover; }
";
