//! Volant's place on a Linux desktop: the default browser, folders, links other
//! apps open, and website data.

use super::ffi::*;
use super::{with, Browser, APP_ID};
use crate::shared::pages::{self, News};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use volant_core::tabs::TabId;

/// What the store behind `vault` is called here.
pub const PASSWORD_STORE: &str = "keyring";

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
    unsafe { Obj::take(g_app_info_get_default_for_uri_scheme(c"https".as_ptr())).is_some_and(|i| text(g_app_info_get_id(i.ptr())) == desktop_file()) }
}

pub fn make_default() {
    unsafe {
        // Without its .desktop file (run straight from a folder) there's nothing to point links at.
        if let Some(info) = Obj::take(g_desktop_app_info_new(c(&desktop_file()).as_ptr())) {
            for kind in ["x-scheme-handler/http", "x-scheme-handler/https", "text/html"] {
                g_app_info_set_as_default_for_type(info.ptr(), c(kind).as_ptr(), std::ptr::null_mut());
            }
        }
    }
    with(|b| pages::tell(b, News::DefaultBrowser(is_default())));
}

pub fn clear_website_data(b: &mut Browser) {
    // Everything (every kind's bit), from the beginning of time.
    for s in b.spaces.list.iter().map(|s| s.id).collect::<Vec<_>>() {
        let session = super::web::session(b, s);
        unsafe { webkit_website_data_manager_clear(webkit_network_session_get_website_data_manager(session), 0xfff, 0, NULL, None, NULL) };
    }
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

/// How much memory the computer has, in bytes.
pub fn ram() -> u64 {
    static RAM: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *RAM.get_or_init(|| {
        let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        kb(&info, "MemTotal:").unwrap_or(8 << 20) << 10
    })
}

/// The number after `name` in one of /proc's lists of sizes.
fn kb(text: &str, name: &str) -> Option<u64> {
    text.lines().find_map(|l| l.strip_prefix(name))?.split_whitespace().next()?.parse().ok()
}

/// Measures what pages take: every process under this one, together (memory
/// they share counts once). WebKitGTK doesn't say which is whose.
pub fn measure(_: &Browser, done: impl FnOnce(&mut Browser, u64, HashMap<TabId, u64>) + Send + 'static) {
    std::thread::spawn(move || {
        let used = pages_memory(std::process::id());
        super::on_main(move || with(move |b| done(b, used, HashMap::new())));
    });
}

fn pages_memory(root: u32) -> u64 {
    // Every process and its parent. (The name in brackets can hold anything.)
    let parents: Vec<(u32, u32)> = std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter_map(|pid| {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            Some((pid, stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()?))
        })
        .collect();
    let (mut found, mut at) = (vec![root], 0);
    while at < found.len() {
        let parent = found[at];
        found.extend(parents.iter().filter(|p| p.1 == parent && p.0 != root).map(|p| p.0));
        at += 1;
    }
    found[1..].iter().map(|pid| process_memory(*pid)).sum()
}

/// How big a page of memory is: 4 KB on most computers, 16 KB on Apple's.
fn page_size() -> u64 {
    extern "C" {
        fn sysconf(name: std::ffi::c_int) -> std::ffi::c_long;
    }
    // SAFETY: 30 is _SC_PAGESIZE on Linux; it only answers.
    unsafe { sysconf(30) }.max(4096) as u64
}

fn process_memory(pid: u32) -> u64 {
    let read = |f: &str| std::fs::read_to_string(format!("/proc/{pid}/{f}")).unwrap_or_default();
    kb(&read("smaps_rollup"), "Pss:").map(|kb| kb << 10).unwrap_or_else(|| {
        // Not ours to look into: what it has to itself (in pages of memory).
        let sizes: Vec<u64> = read("statm").split_whitespace().filter_map(|n| n.parse().ok()).collect();
        sizes.get(1).zip(sizes.get(2)).map_or(0, |(all, shared)| all.saturating_sub(*shared) * page_size())
    })
}

pub fn copy_text(b: &Browser, s: &str) {
    unsafe { gdk_clipboard_set_text(gtk_widget_get_clipboard(b.window), c(s).as_ptr()) };
}

/// Moves a file to the desktop's trash.
pub fn trash(path: &Path) -> bool {
    unsafe {
        let file = Obj::own(g_file_new_for_path(c(&path.to_string_lossy()).as_ptr()));
        let mut err = std::ptr::null_mut();
        let done = g_file_trash(file.ptr(), NULL, &mut err) != 0;
        if !done {
            take_error(err);
        }
        done
    }
}

/// Has the person choose files.
pub fn choose_files(b: &Browser, f: fn(&mut Browser, Vec<PathBuf>)) {
    unsafe extern "C" fn chosen(d: P, res: P, data: P) {
        // SAFETY: it's the `f` below.
        let f: fn(&mut Browser, Vec<PathBuf>) = std::mem::transmute(data);
        let mut err = std::ptr::null_mut();
        let Some(all) = Obj::take(gtk_file_dialog_open_multiple_finish(d, res, &mut err)) else {
            take_error(err); // Changed their mind.
            return;
        };
        let paths = paths_of(all.ptr());
        with(move |b| f(b, paths));
    }
    unsafe {
        let d = Obj::own(gtk_file_dialog_new());
        gtk_file_dialog_set_title(d.ptr(), c"Add to the Vault".as_ptr());
        gtk_file_dialog_open_multiple(d.ptr(), b.window, NULL, chosen, f as P);
    }
}

/// Where the files in one of GTK's lists are.
unsafe fn paths_of(all: P) -> Vec<PathBuf> {
    (0..g_list_model_get_n_items(all)).filter_map(|i| Obj::take(g_list_model_get_item(all, i))).map(|f| PathBuf::from(take_text(g_file_get_path(f.ptr())))).filter(|p| !p.as_os_str().is_empty()).collect()
}
