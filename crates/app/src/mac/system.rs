//! Volant's place in macOS: the default browser, and website data.

use super::{ns, on_main, with, Browser};
use crate::shared::pages;
use block2::RcBlock;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSBundle, NSDate, NSError, NSURL};
use objc2_web_kit::WKWebsiteDataStore;

/// Volant's pages are written for the Mac: nothing to change.
pub const WORDS: &[(&str, &str)] = &[];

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
                    pages::notify(b, &format!("window.volantDefaultChanged && volantDefaultChanged({yes})"));
                })
            });
        });
        ws.setDefaultApplicationAtURL_toOpenURLsWithScheme_completionHandler(&me, &ns(scheme), Some(&done));
    }
}

pub fn clear_website_data(b: &Browser) {
    unsafe {
        let store = WKWebsiteDataStore::defaultDataStore(b.mtm);
        let types = WKWebsiteDataStore::allWebsiteDataTypes(b.mtm);
        let done = RcBlock::new(|| {});
        store.removeDataOfTypes_modifiedSince_completionHandler(&types, &NSDate::distantPast(), &done);
    }
}
