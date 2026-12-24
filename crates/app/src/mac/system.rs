//! Volant's place in macOS: the default browser, and website data.

use super::{ns, on_main, with, Browser};
use crate::shared::pages::{self, News};
use block2::RcBlock;
use objc2_app_kit::NSWorkspace;
use objc2::runtime::{NSObject, NSObjectProtocol, Sel};
use objc2::sel;
use objc2_foundation::{NSBundle, NSDate, NSError, NSProcessInfo, NSURL};
use objc2_web_kit::WKWebsiteDataStore;
use std::collections::HashMap;
use volant_core::tabs::TabId;

/// Is Volant the app that opens web links?
pub fn is_default() -> bool {
    let ws = NSWorkspace::sharedWorkspace();
    let Some(probe) = NSURL::URLWithString(&ns("https://example.com")) else { return false };
    let Some(app) = ws.URLForApplicationToOpenURL(&probe) else { return false };
    let me = NSBundle::mainBundle().bundleURL();
    app.path().map(|p| p.to_string()) == me.path().map(|p| p.to_string())
}

pub fn make_default() {
    let ws = NSWorkspace::sharedWorkspace();
    let me = NSBundle::mainBundle().bundleURL();
    for scheme in ["http", "https"] {
        let done = RcBlock::new(move |_err: *mut NSError| {
            on_main(|| {
                with(|b| {
                    let yes = is_default();
                    pages::tell(b, News::DefaultBrowser(yes));
                })
            });
        });
        ws.setDefaultApplicationAtURL_toOpenURLsWithScheme_completionHandler(&me, &ns(scheme), Some(&done));
    }
}

/// How much memory the computer has, in bytes.
pub fn ram() -> u64 {
    NSProcessInfo::processInfo().physicalMemory()
}

/// What a process takes, as Activity Monitor counts it.
fn footprint(pid: i32) -> Option<u64> {
    #[repr(C)]
    #[derive(Default)]
    struct Usage {
        uuid: [u8; 16],
        /// Times and counts, then resident size, and the footprint at 7.
        numbers: [u64; 10],
    }
    extern "C" {
        fn proc_pid_rusage(pid: i32, kind: i32, out: *mut Usage) -> i32;
    }
    let mut u = Usage::default();
    // SAFETY: kind 0 fills exactly the 96 bytes of `rusage_info_v0`.
    (pid > 0 && unsafe { proc_pid_rusage(pid, 0, &mut u) } == 0).then_some(u.numbers[7])
}

/// The number of one of WebKit's processes, where this WebKit says.
fn process(of: &NSObject, which: Sel) -> Option<i32> {
    if !of.respondsToSelector(which) {
        return None;
    }
    // SAFETY: these all take nothing and return a `pid_t`.
    let pid: i32 = unsafe { objc2::runtime::MessageReceiver::send_message(of, which, ()) };
    (pid > 0).then_some(pid)
}

/// A page's usual size, where WebKit won't say.
const TYPICAL: u64 = 150 << 20;

/// Measures what pages take: each tab's own process, and the ones they share.
pub fn measure(b: &Browser, done: impl FnOnce(&mut Browser, u64, HashMap<TabId, u64>) + Send + 'static) {
    let tabs: Vec<(TabId, Option<i32>)> = b.webs.iter().map(|(id, w)| (*id, process(&w.web, sel!(_webProcessIdentifier)))).collect();
    let mut shared: Vec<i32> = b.webs.values().next().and_then(|w| process(&w.web, sel!(_gpuProcessIdentifier))).into_iter().collect();
    shared.extend(process(unsafe { &WKWebsiteDataStore::defaultDataStore(b.mtm) }, sel!(_networkProcessIdentifier)));
    std::thread::spawn(move || {
        let mut sizes: HashMap<TabId, u64> = HashMap::new();
        let mut used: u64 = shared.iter().filter_map(|p| footprint(*p)).sum();
        let mut counted = std::collections::HashSet::new();
        for (id, pid) in &tabs {
            let size = pid.and_then(footprint);
            // Tabs can share a process: it counts once, and each gets its part.
            if pid.is_none_or(|p| counted.insert(p)) {
                used += size.unwrap_or(TYPICAL);
            }
            if let Some(size) = size {
                sizes.insert(*id, size / tabs.iter().filter(|t| t.1 == *pid).count().max(1) as u64);
            }
        }
        on_main(move || with(move |b| done(b, used, sizes)));
    });
}

/// What the store behind `vault` is called here.
pub const PASSWORD_STORE: &str = "Keychain";

pub fn copy_text(_: &Browser, s: &str) {
    let pb = objc2_app_kit::NSPasteboard::generalPasteboard();
    pb.clearContents();
    unsafe { pb.setString_forType(&super::ns(s), objc2_app_kit::NSPasteboardTypeString) };
}

pub fn clear_website_data(b: &mut Browser) {
    unsafe {
        let types = WKWebsiteDataStore::allWebsiteDataTypes(b.mtm);
        let done = RcBlock::new(|| {});
        for s in b.spaces.list.iter().map(|s| s.id).collect::<Vec<_>>() {
            super::web::store(b, s).removeDataOfTypes_modifiedSince_completionHandler(&types, &NSDate::distantPast(), &done);
        }
    }
}

/// Moves a file to the Trash.
pub fn trash(path: &std::path::Path) -> bool {
    let url = NSURL::fileURLWithPath(&ns(&path.to_string_lossy()));
    objc2_foundation::NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, None).is_ok()
}

/// Has the person choose files, or folders of them.
pub fn choose_files(b: &Browser, f: fn(&mut Browser, Vec<std::path::PathBuf>)) {
    let mtm = b.mtm;
    // (Its own loop runs until it's closed.)
    super::later(move || {
        let panel = objc2_app_kit::NSOpenPanel::openPanel(mtm);
        panel.setAllowsMultipleSelection(true);
        panel.setCanChooseDirectories(true);
        panel.setCanChooseFiles(true);
        panel.setPrompt(Some(&ns("Add")));
        if panel.runModal() == objc2_app_kit::NSModalResponseOK {
            let paths = panel.URLs().iter().filter_map(|u| Some(u.path()?.to_string().into())).collect();
            with(move |b| f(b, paths));
        }
    });
}
