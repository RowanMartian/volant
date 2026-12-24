//! Volant's place on a Linux desktop: the default browser, folders, links other
//! apps open, and website data.

use super::ffi::*;
use super::{with, Browser, APP_ID};
use crate::shared::pages;
use std::path::{Path, PathBuf};

/// Volant's pages are written for the Mac. (Longer matches first.)
pub const WORDS: &[(&str, &str)] = &[
    ("⇧ ⌘ T", "Ctrl Shift T"),
    ("'⌘ ", "'Ctrl "),
    ("⇧⌘R", "Ctrl+Alt+R"),
    ("View → Block Element… (⌥⌘B)", "Right-click the shield → Block Element… (Ctrl+Alt+B)"),
    ("for your Mac", "for Linux"),
    ("macOS asks you to confirm. You can switch back in System Settings → Desktop &amp; Dock.", "You can switch back in your desktop’s settings, under default applications."),
];

/// The desktop's downloads folder.
pub fn downloads_dir(home: &Path) -> PathBuf {
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
    let dirs = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    let named = dirs.lines().find_map(|l| l.trim().strip_prefix("XDG_DOWNLOAD_DIR=")).map(|v| v.trim_matches('"').replace("$HOME", &home.to_string_lossy()));
    named.map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join("Downloads"))
}

fn desktop_file() -> String {
    format!("{APP_ID}.desktop")
}

/// Is Volant the app that opens web links?
pub fn is_default() -> bool {
    unsafe { Obj::take(g_app_info_get_default_for_uri_scheme(c"https".as_ptr())).is_some_and(|i| text(g_app_info_get_id(i.0)) == desktop_file()) }
}

pub fn make_default() {
    unsafe {
        // Without its .desktop file (run straight from a folder) there's nothing to point links at.
        if let Some(info) = Obj::take(g_desktop_app_info_new(c(&desktop_file()).as_ptr())) {
            for kind in ["x-scheme-handler/http", "x-scheme-handler/https", "text/html"] {
                g_app_info_set_as_default_for_type(info.0, c(kind).as_ptr(), std::ptr::null_mut());
            }
        }
    }
    with(|b| pages::notify(b, &format!("window.volantDefaultChanged && volantDefaultChanged({})", is_default())));
}

pub fn clear_website_data(b: &Browser) {
    // Everything (every kind's bit), from the beginning of time.
    unsafe { webkit_website_data_manager_clear(webkit_network_session_get_website_data_manager(b.engine.session.0), 0xfff, 0, NULL, None, NULL) };
}

/// Has the desktop open a link or a folder with the app for it.
pub fn open_with_desktop(uri: &str) {
    unsafe {
        let mut err = std::ptr::null_mut();
        if g_app_info_launch_default_for_uri(c(uri).as_ptr(), NULL, &mut err) == 0 {
            eprintln!("volant: {}", take_error(err).2);
        }
    }
}

pub fn copy_text(b: &Browser, s: &str) {
    unsafe { gdk_clipboard_set_text(gtk_widget_get_clipboard(b.window), c(s).as_ptr()) };
}
