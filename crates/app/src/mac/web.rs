//! Web views and everything WebKit tells us about them.

use crate::shared::{files, instant, logins, pages, sleep, spaces};
use super::{actions, ns, rect, theme, ui, with, Browser, Download};
use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, sel, AnyThread, MainThreadMarker, MainThreadOnly, Message};
use objc2_foundation::NSCopying;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage, NSImageCompressionFactor};
use objc2_app_kit::{NSDragOperation, NSDraggingInfo};
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSAutoresizingMaskOptions, NSEventModifierFlags, NSModalResponseOK, NSOpenPanel, NSWorkspace};
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSObjectNSKeyValueObserverRegistration, NSDistributedNotificationCenter, NSError, NSHTTPURLResponse, NSKeyValueChangeKey, NSKeyValueObservingOptions,
    NSNumber, NSString, NSURL, NSURLResponse,
};
use objc2_web_kit::{
    WKContentWorld, WKMediaCaptureState, WKSnapshotConfiguration,
    WKDownload, WKDownloadDelegate, WKFrameInfo, WKNavigation, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate,
    WKNavigationResponse, WKNavigationResponsePolicy, WKNavigationType, WKOpenPanelParameters, WKScriptMessage, WKScriptMessageHandler,
    WKUIDelegate, WKURLSchemeHandler, WKURLSchemeTask, WKUserContentController, WKWebView, WKWebViewConfiguration, WKWebpagePreferences,
    WKPreferences, WKWebsiteDataStore, WKWindowFeatures,
};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::path::PathBuf;
use volant_core::tabs::{Kept, SpaceId, TabId, PRIVATE};

/// Properties we watch on every web view.
const OBSERVED: &[&str] = &["title", "URL", "estimatedProgress", "loading", "canGoBack", "canGoForward"];

/// Present ourselves as Safari so sites send what they'd send Safari.
const UA_SUFFIX: &str = "Version/18.4 Safari/605.1.15";

pub struct WebTab {
    pub web: Retained<WKWebView>,
    /// This tab's own content controller: its rule lists and page scripts change per site.
    pub ucc: Retained<WKUserContentController>,
    /// Last URL written to history for this tab.
    pub recorded: String,
    /// Session storage to put back when its page starts: whose, and what.
    pub storage: Option<(String, String)>,
    /// It was given a tab's earlier pages to put behind a new one: WebKit sets
    /// off for the last of them, which isn't wanted.
    stay: bool,
    /// It shares its process with the page that opened it, or one it opened.
    shares: bool,
}

/// What a page looked like.
pub struct Picture {
    pub jpeg: Vec<u8>,
    /// How big the page was then, in points.
    pub size: (u32, u32),
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; WebDelegate does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    pub struct WebDelegate;

    unsafe impl NSObjectProtocol for WebDelegate {}

    impl WebDelegate {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe(&self, key: Option<&NSString>, object: Option<&AnyObject>, _change: Option<&NSDictionary<NSKeyValueChangeKey, AnyObject>>, _ctx: *mut c_void) {
            let (Some(key), Some(obj)) = (key, object) else { return };
            let key = key.to_string();
            if key == super::glass::SLIDER {
                eprintln!("the slider was moved");
                return super::later(|| with(super::glass::follow));
            }
            let ptr = obj as *const AnyObject as usize;
            with(move |b| changed(b, ptr, &key));
        }
    }

    unsafe impl WKNavigationDelegate for WebDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:preferences:decisionHandler:))]
        fn decide_action(
            &self,
            web: &WKWebView,
            action: &WKNavigationAction,
            prefs: &WKWebpagePreferences,
            handler: &DynBlock<dyn Fn(WKNavigationActionPolicy, NonNull<WKWebpagePreferences>)>,
        ) {
            let (ptr, back) = (ptr_of(web), unsafe { action.navigationType() } == WKNavigationType::BackForward);
            let stay = back && super::try_with(|b| tab_of(b, ptr).and_then(|id| b.webs.get_mut(&id)).is_some_and(|w| std::mem::take(&mut w.stay))).unwrap_or(false);
            let policy = if stay { WKNavigationActionPolicy::Cancel } else { decide_navigation(web, action) };
            if policy == WKNavigationActionPolicy::Allow {
                prepare_page(web, action, prefs);
                if unsafe { action.targetFrame() }.is_some_and(|f| unsafe { f.isMainFrame() }) {
                    let own = unsafe { action.request() }.URL().and_then(|u| u.scheme()).is_some_and(|s| s.to_string() == "volant");
                    give_glass(web, own);
                }
            }
            handler.call((policy, NonNull::from(prefs)));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response(&self, web: &WKWebView, response: &WKNavigationResponse, handler: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>) {
            let mut policy = decide_response(response);
            let main = unsafe { response.isForMainFrame() };
            let failed = unsafe { response.response() }.downcast_ref::<NSHTTPURLResponse>().is_some_and(|r| r.statusCode() >= 400);
            // A page made ahead that turns out to be a file or an error: left for a real tab.
            if main && (failed || policy != WKNavigationResponsePolicy::Allow) && spoil(web) {
                policy = WKNavigationResponsePolicy::Cancel;
            }
            handler.call((policy,));
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn did_commit(&self, web: &WKWebView, _nav: Option<&WKNavigation>) {
            let ptr = ptr_of(web);
            with(move |b| {
                if let Some(w) = tab_of(b, ptr).and_then(|id| b.webs.get_mut(&id)) {
                    (w.storage, w.stay) = (None, false);
                }
                if let Some(id) = tab_of(b, ptr) {
                    logins::gone(b, id);
                }
            });
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, web: &WKWebView, _nav: Option<&WKNavigation>) {
            let ptr = ptr_of(web);
            with(move |b| {
                if let Some(id) = tab_of(b, ptr) {
                    fetch_icon(b, id);
                    ui::update_row(b, id);
                    ui::update_chrome(b);
                    sleep::look_soon(b);
                }
            });
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(&self, web: &WKWebView, _nav: Option<&WKNavigation>, error: &NSError) {
            load_failed(web, error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(&self, web: &WKWebView, _nav: Option<&WKNavigation>, error: &NSError) {
            let _ = (web, error); // A page that started showing keeps what it has.
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn process_died(&self, web: &WKWebView) {
            // The page's process crashed or was killed for memory: bring it back.
            unsafe { web.reload() };
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn action_download(&self, _web: &WKWebView, _action: &WKNavigationAction, download: &WKDownload) {
            self.adopt_download(download);
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn response_download(&self, _web: &WKWebView, _response: &WKNavigationResponse, download: &WKDownload) {
            self.adopt_download(download);
        }
    }

    unsafe impl WKUIDelegate for WebDelegate {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_web_view(&self, web: &WKWebView, config: &WKWebViewConfiguration, action: &WKNavigationAction, _f: &WKWindowFeatures) -> Option<Retained<WKWebView>> {
            // target=_blank links and window.open(): a new tab, in front.
            let url = unsafe { action.request().URL() }.and_then(|u| u.absoluteString()).map(|s| s.to_string()).unwrap_or_default();
            let opener = ptr_of(web);
            if spoil(web) {
                None
            } else {
                super::try_with(|b| {
                    let opener = tab_of(b, opener);
                    if let Some(w) = opener.and_then(|id| b.webs.get_mut(&id)) {
                        w.shares = true;
                    }
                    actions::adopt_popup(b, opener, config, &url)
                })
            }
        }

        #[unsafe(method(webViewDidClose:))]
        fn did_close(&self, web: &WKWebView) {
            let ptr = ptr_of(web);
            with(move |b| {
                if let Some(id) = tab_of(b, ptr) {
                    if !instant::spoil(b, id) {
                        actions::close_tab(b, id);
                    }
                }
            });
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn js_alert(&self, web: &WKWebView, message: &NSString, frame: &WKFrameInfo, done: &DynBlock<dyn Fn()>) {
            if spoil(web) {
                return done.call(());
            }
            alert(&frame_host(frame), &message.to_string(), &["OK"]);
            done.call(());
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn js_confirm(&self, web: &WKWebView, message: &NSString, frame: &WKFrameInfo, done: &DynBlock<dyn Fn(objc2::runtime::Bool)>) {
            let ok = !spoil(web) && alert(&frame_host(frame), &message.to_string(), &["OK", "Cancel"]) == 0;
            done.call((objc2::runtime::Bool::new(ok),));
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn js_prompt(&self, web: &WKWebView, prompt: &NSString, default: Option<&NSString>, frame: &WKFrameInfo, done: &DynBlock<dyn Fn(*mut NSString)>) {
            if spoil(web) {
                return done.call((std::ptr::null_mut(),));
            }
            let mtm = self.mtm();
            let a = NSAlert::new(mtm);
            a.setMessageText(&ns(&frame_host(frame)));
            a.setInformativeText(prompt);
            a.addButtonWithTitle(&ns("OK"));
            a.addButtonWithTitle(&ns("Cancel"));
            let field = objc2_app_kit::NSTextField::initWithFrame(objc2_app_kit::NSTextField::alloc(mtm), rect(0.0, 0.0, 280.0, 24.0));
            field.setStringValue(&ns(&default.map(|d| d.to_string()).unwrap_or_default()));
            a.setAccessoryView(Some(&field));
            a.window().setInitialFirstResponder(Some(&field));
            if a.runModal() == NSAlertFirstButtonReturn {
                let v = field.stringValue();
                done.call((Retained::as_ptr(&v) as *mut NSString,));
            } else {
                done.call((std::ptr::null_mut(),));
            }
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn open_panel(&self, _web: &WKWebView, params: &WKOpenPanelParameters, _frame: &WKFrameInfo, done: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>) {
            let panel = NSOpenPanel::openPanel(self.mtm());
            unsafe {
                panel.setAllowsMultipleSelection(params.allowsMultipleSelection());
                panel.setCanChooseDirectories(params.allowsDirectories());
            }
            panel.setCanChooseFiles(true);
            if panel.runModal() == NSModalResponseOK {
                let urls = panel.URLs();
                done.call((Retained::as_ptr(&urls) as *mut NSArray<NSURL>,));
            } else {
                done.call((std::ptr::null_mut(),));
            }
        }
    }

    unsafe impl WKDownloadDelegate for WebDelegate {
        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn download_destination(&self, download: &WKDownload, _response: &NSURLResponse, name: &NSString, done: &DynBlock<dyn Fn(*mut NSURL)>) {
            let name = files::safe_name(&name.to_string());
            let ptr = download as *const WKDownload as usize;
            let path = super::try_with(|b| {
                let path = files::unique_path(&b.paths.downloads, &name);
                if let Some(d) = b.downloads.iter_mut().find(|d| Retained::as_ptr(&d.obj) as usize == ptr) {
                    d.name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(name.clone());
                    d.path = path.clone();
                }
                ui::update_downloads(b);
                path
            });
            match path {
                Some(p) => {
                    let url = NSURL::fileURLWithPath(&ns(&p.to_string_lossy()));
                    done.call((Retained::as_ptr(&url) as *mut NSURL,));
                }
                None => done.call((std::ptr::null_mut(),)),
            }
        }

        #[unsafe(method(downloadDidFinish:))]
        fn download_finished(&self, download: &WKDownload) {
            let ptr = download as *const WKDownload as usize;
            with(move |b| {
                if let Some(d) = b.downloads.iter_mut().find(|d| Retained::as_ptr(&d.obj) as usize == ptr) {
                    d.done = true;
                    d.finished_at = super::now();
                    // Makes the Downloads stack in the Dock bounce, like Safari.
                    let center = NSDistributedNotificationCenter::defaultCenter();
                    let path = ns(&d.path.to_string_lossy());
                    unsafe { center.postNotificationName_object(&ns("com.apple.DownloadFileFinished"), Some(&path)) };
                }
                ui::update_downloads(b);
            });
        }

        #[unsafe(method(download:didFailWithError:resumeData:))]
        fn download_failed(&self, download: &WKDownload, _error: &NSError, _resume: Option<&NSData>) {
            let ptr = download as *const WKDownload as usize;
            with(move |b| {
                if let Some(d) = b.downloads.iter_mut().find(|d| Retained::as_ptr(&d.obj) as usize == ptr) {
                    d.failed = true;
                    d.finished_at = super::now();
                }
                ui::update_downloads(b);
            });
        }
    }

    unsafe impl WKScriptMessageHandler for WebDelegate {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn message(&self, _c: &WKUserContentController, msg: &WKScriptMessage) {
            // The hidden page that reads uBlock Origin's latest release.
            if unsafe { msg.name() }.to_string() == canard::ubo::HANDLER {
                let body = unsafe { msg.body() };
                let ptr = unsafe { msg.webView() }.map(|w| Retained::as_ptr(&w) as usize).unwrap_or(0);
                if let Some(text) = body.downcast_ref::<NSString>().map(|s| s.to_string()) {
                    with(move |b| super::blocking::release_answered(b, ptr, &text));
                }
                return;
            }
            // Sign-in forms, from Canard's own world: pages can't speak to this, or see it.
            if unsafe { msg.name() }.to_string() == canard::logins::HANDLER {
                let ptr = unsafe { msg.webView() }.map(|w| Retained::as_ptr(&w) as usize).unwrap_or(0);
                if let Some(text) = unsafe { msg.body() }.downcast_ref::<NSString>().map(|s| s.to_string()) {
                    with(move |b| {
                        if let Some(id) = tab_of(b, ptr) {
                            logins::said(b, id, &text);
                        }
                    });
                }
                return;
            }
            // The element picker runs inside web pages; its messages carry a one-time token.
            if unsafe { msg.name() }.to_string() == "volantPicker" {
                let body = unsafe { msg.body() };
                if let Some(text) = body.downcast_ref::<NSString>().map(|s| s.to_string()) {
                    with(move |b| super::blocking::picked(b, &text));
                }
                return;
            }
            // Only Volant's own pages may talk to the browser.
            let frame = unsafe { msg.frameInfo() };
            let origin = unsafe { frame.securityOrigin() };
            if unsafe { origin.protocol() }.to_string() != "volant" || !unsafe { frame.isMainFrame() } {
                return;
            }
            let body = unsafe { msg.body() };
            let Some(text) = body.downcast_ref::<NSString>().map(|s| s.to_string()) else { return };
            let (cmd, value) = text.split_once('\n').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((text.clone(), String::new()));
            let ptr = unsafe { msg.webView() }.map(|w| Retained::as_ptr(&w) as usize).unwrap_or(0);
            with(move |b| {
                let id = tab_of(b, ptr);
                pages::handle(b, id, &cmd, &value);
            });
        }
    }

    unsafe impl WKURLSchemeHandler for WebDelegate {
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start_task(&self, web: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            let request = unsafe { task.request() };
            let Some(url) = request.URL() else { return };
            let s = url.absoluteString().map(|s| s.to_string()).unwrap_or_default();
            // What's in the vault is for the vault's own page.
            if let Some((what, id)) = s.strip_prefix("volant://vault/").and_then(|p| p.split_once('/')) {
                let own = request.mainDocumentURL().and_then(|u| u.absoluteString()).is_some_and(|u| u.to_string().trim_end_matches('/') == "volant://vault");
                let range = request.valueForHTTPHeaderField(&ns("Range")).map(|r| r.to_string());
                return give(task.retain(), url, if own { Wanted::of(what, id, range.as_deref()) } else { None });
            }
            // Volant's pages are for Volant: a website can't show or probe them.
            let outsider = request.mainDocumentURL().and_then(|u| u.scheme()).is_some_and(|s| s.to_string() != "volant");
            let (mime, body) = if outsider { None } else { super::try_with(|b| {
                let private = tab_of(b, web as *const WKWebView as usize).is_some_and(|id| spaces::is_private(b, id));
                super::pages::serve(b, &s, private)
            }) }
                .unwrap_or_else(|| ("text/html", if outsider { Vec::new() } else { b"<meta http-equiv=refresh content=0>".to_vec() }));
            let response = {
                NSURLResponse::initWithURL_MIMEType_expectedContentLength_textEncodingName(NSURLResponse::alloc(), &url, Some(&ns(mime)), body.len() as isize, Some(&ns("utf-8")))
            };
            unsafe {
                task.didReceiveResponse(&response);
                task.didReceiveData(&NSData::with_bytes(&body));
                task.didFinish();
            }
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop_task(&self, _web: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            ASKED.with(|a| a.borrow_mut().retain(|(_, t)| !std::ptr::eq(&**t, task)));
        }
    }
);

impl WebDelegate {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }

    fn adopt_download(&self, download: &WKDownload) {
        unsafe { download.setDelegate(Some(ProtocolObject::from_ref(self))) };
        let obj: Retained<WKDownload> = unsafe { Retained::retain(download as *const WKDownload as *mut WKDownload) }.expect("download");
        with(move |b| {
            b.downloads.push(Download { obj, name: "file".into(), path: PathBuf::new(), done: false, failed: false, finished_at: 0 });
            ui::watch_downloads(b);
        });
    }
}

thread_local! {
    /// Files of the vault that are being read for a page. (WebKit mustn't be answered once it has stopped asking.)
    static ASKED: std::cell::RefCell<Vec<(u64, Retained<ProtocolObject<dyn WKURLSchemeTask>>)>> = const { std::cell::RefCell::new(Vec::new()) };
    static ASK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The most of a file that's given at once: a film is asked for a part at a time.
const PART: usize = 8 << 20;

/// `bytes=5-9`: from where, and how many at most.
fn range_of(r: &str) -> Option<(u64, usize)> {
    let (from, to) = r.trim().strip_prefix("bytes=")?.split_once('-')?;
    let from: u64 = from.parse().ok()?;
    let most = to.parse::<u64>().ok().map_or(PART as u64, |t| t.saturating_sub(from) + 1);
    Some((from, most.min(PART as u64) as usize))
}

/// What a page may ask the vault for.
enum Wanted {
    /// The small picture of a file.
    Small(u64),
    /// A file, or part of it: from where, and how much.
    File(u64, Option<(u64, usize)>),
    /// How big the pages of a PDF are.
    Pages(u64),
    /// One of them, drawn.
    Page(u64, usize),
}

impl Wanted {
    fn of(what: &str, id: &str, range: Option<&str>) -> Option<Self> {
        Some(match (what, id.split_once('.')) {
            ("thumb", None) => Self::Small(id.parse().ok()?),
            ("file", None) => Self::File(id.parse().ok()?, range.and_then(range_of)),
            ("page", None) => Self::Pages(id.parse().ok()?),
            ("page", Some((id, n))) => Self::Page(id.parse().ok()?, n.parse().ok()?),
            _ => return None,
        })
    }
}

/// Answers for something in the vault, once it's been read.
fn give(task: Retained<ProtocolObject<dyn WKURLSchemeTask>>, url: Retained<NSURL>, wanted: Option<Wanted>) {
    use super::images;
    use crate::shared::{locker, stash};
    let n = ASK.with(|a| a.replace(a.get() + 1));
    ASKED.with(|a| a.borrow_mut().push((n, task)));
    let answer = move |url: &NSURL, status: isize, mime: &str, more: Option<String>, body: &[u8]| {
        let Some(task) = ASKED.with(|a| {
            let mut a = a.borrow_mut();
            a.iter().position(|(i, _)| *i == n).map(|at| a.remove(at).1)
        }) else { return };
        let mut head = vec![("Content-Type", mime.to_string()), ("Content-Length", body.len().to_string()), ("Cache-Control", "no-store".into()), ("Accept-Ranges", "bytes".into())];
        head.extend(more.map(|r| ("Content-Range", r)));
        let (keys, values): (Vec<_>, Vec<_>) = head.iter().map(|(k, v)| (ns(k), ns(v))).unzip();
        let fields = NSDictionary::from_retained_objects(&keys.iter().map(|k| &**k).collect::<Vec<_>>(), &values);
        let response = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(NSHTTPURLResponse::alloc(), url, status, Some(&ns("HTTP/1.1")), Some(&fields));
        if let Some(r) = response {
            unsafe {
                task.didReceiveResponse(&r);
                task.didReceiveData(&NSData::with_bytes(body));
                task.didFinish();
            }
        }
    };
    let address = url.absoluteString().map(|s| s.to_string()).unwrap_or_default();
    // (Not from inside WebKit's own call.)
    super::later(move || with(move |b| {
        let to = NSURL::URLWithString(&ns(&address));
        let Some(to) = to else { return };
        let Some(wanted) = wanted.filter(|_| b.locker.store.is_some()) else { return answer(&to, 404, "text/plain", None, b"") };
        let mime = match wanted {
            Wanted::Small(_) | Wanted::Page(..) => "image/jpeg",
            Wanted::Pages(_) => "application/json",
            Wanted::File(id, _) => b.stash.shelf.get(id).map_or("text/plain", |i| volant_core::shelf::kind(&i.name).1),
        };
        locker::work(b, move |s| match wanted {
            Wanted::Small(id) => stash::thumb_of(s, id).map(|d| (d, None)),
            Wanted::File(id, None) => stash::bytes_of(s, id).map(|d| (d, None)),
            Wanted::File(id, Some((from, most))) => stash::part_of(s, id, from, most).map(|(d, all)| (d, Some((from, all)))),
            Wanted::Pages(id) => {
                let sizes = images::pages(&stash::bytes_of(s, id)?)?;
                let sizes = volant_core::json::array(sizes.into_iter().map(|(w, h)| format!("[{w:.0},{h:.0}]")));
                Some((sizes.into_bytes(), None))
            }
            Wanted::Page(id, n) => images::page(&stash::bytes_of(s, id)?, n, 1800.0).map(|d| (d, None)),
        }, move |_, got| {
            let Some(to) = NSURL::URLWithString(&ns(&address)) else { return };
            match got {
                Some((d, Some((from, all)))) if !d.is_empty() => {
                    let said = format!("bytes {from}-{}/{all}", from + d.len() as u64 - 1);
                    answer(&to, 206, mime, Some(said), &d)
                }
                Some((_, Some((_, all)))) => answer(&to, 416, mime, Some(format!("bytes */{all}")), b""),
                Some((d, None)) => answer(&to, 200, mime, None, &d),
                None => answer(&to, 404, "text/plain", None, b""),
            }
        });
    }));
}

define_class!(
    /// A page's view. The one that shows the Vault takes files that are let go of
    /// over it, as files: a page would only get what's in them.
    // SAFETY: WKWebView may be subclassed, and what's overridden here falls back
    // on it; PageView does not implement Drop.
    #[unsafe(super(WKWebView))]
    #[thread_kind = MainThreadOnly]
    pub struct PageView;

    impl PageView {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            if self.takes(info) {
                self.dragged(true);
                return NSDragOperation::Copy;
            }
            unsafe { msg_send![super(self), draggingEntered: info] }
        }

        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            if self.takes(info) {
                return NSDragOperation::Copy;
            }
            unsafe { msg_send![super(self), draggingUpdated: info] }
        }

        #[unsafe(method(draggingExited:))]
        fn dragging_exited(&self, info: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            if self.is_vault() {
                self.dragged(false);
            }
            unsafe { msg_send![super(self), draggingExited: info] }
        }

        #[unsafe(method(prepareForDragOperation:))]
        fn prepare(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            self.takes(info) || unsafe { msg_send![super(self), prepareForDragOperation: info] }
        }

        #[unsafe(method(performDragOperation:))]
        fn perform(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            if !self.takes(info) {
                return unsafe { msg_send![super(self), performDragOperation: info] };
            }
            self.dragged(false);
            let paths = files_in(info);
            with(move |b| crate::shared::stash::add(b, paths));
            true
        }
    }
);

impl PageView {
    fn is_vault(&self) -> bool {
        unsafe { self.URL() }.and_then(|u| u.absoluteString()).is_some_and(|u| u.to_string().trim_end_matches('/') == "volant://vault")
    }

    /// Files from somewhere else, over the Vault.
    fn takes(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
        self.is_vault() && !files_in(info).is_empty()
    }

    fn dragged(&self, on: bool) {
        let js = format!("window.volantDrag && volantDrag({on})");
        unsafe { self.evaluateJavaScript_completionHandler(&ns(&js), None) };
    }
}

fn files_in(info: &ProtocolObject<dyn NSDraggingInfo>) -> Vec<PathBuf> {
    let items = info.draggingPasteboard().pasteboardItems();
    let urls = items.into_iter().flat_map(|all| all.to_vec()).filter_map(|i| i.stringForType(unsafe { objc2_app_kit::NSPasteboardTypeFileURL }));
    urls.filter_map(|u| Some(NSURL::URLWithString(&u)?.path()?.to_string().into())).collect()
}

/// Whether this is a page made ahead, which then isn't used (see [`instant::spoil`]).
fn spoil(web: &WKWebView) -> bool {
    let ptr = ptr_of(web);
    super::try_with(|b| tab_of(b, ptr).is_some_and(|id| instant::spoil(b, id))).unwrap_or(false)
}

fn ptr_of(web: &WKWebView) -> usize {
    web as *const WKWebView as usize
}

pub fn tab_of(b: &Browser, ptr: usize) -> Option<TabId> {
    b.webs.iter().find(|(_, t)| Retained::as_ptr(&t.web) as usize == ptr).map(|(id, _)| *id)
}

fn frame_host(frame: &WKFrameInfo) -> String {
    let h = unsafe { frame.securityOrigin().host() }.to_string();
    if h.is_empty() {
        "This page says".into()
    } else {
        format!("{h} says")
    }
}

/// Shows a modal alert and returns the index of the button pressed.
pub fn alert(title: &str, text: &str, buttons: &[&str]) -> usize {
    let Some(mtm) = MainThreadMarker::new() else { return 0 };
    let a = NSAlert::new(mtm);
    a.setMessageText(&ns(title));
    a.setInformativeText(&ns(text));
    for b in buttons {
        a.addButtonWithTitle(&ns(b));
    }
    let r = a.runModal();
    (r - NSAlertFirstButtonReturn).max(0) as usize
}

/// The configuration every tab starts from (each tab then gets its own content controller).
pub fn make_config(del: &WebDelegate, mtm: MainThreadMarker) -> Retained<WKWebViewConfiguration> {
    unsafe {
        let config = WKWebViewConfiguration::new(mtm);
        config.setURLSchemeHandler_forURLScheme(Some(ProtocolObject::from_ref(del)), &ns("volant"));
        config.setApplicationNameForUserAgent(Some(&ns(UA_SUFFIX)));
        config.setPreferences(&preferences(mtm));
        config
    }
}

fn preferences(mtm: MainThreadMarker) -> Retained<WKPreferences> {
    unsafe {
        let prefs = WKPreferences::new(mtm);
        if prefs.respondsToSelector(sel!(setElementFullscreenEnabled:)) {
            prefs.setElementFullscreenEnabled(true);
        }
        prefs
    }
}

/// Whether what's in `web` may be of the system's own glass, as WebKit has it for Apple's apps
/// (`-apple-visual-effect` in glass.css). Only Volant's own pages may, in the Mac's own look: a site
/// never hears of it. Where WebKit has no such thing they're of what CSS has.
pub fn give_glass(web: &WKWebView, own: bool) {
    let on = own && super::glass::on() && super::glass::is_liquid();
    if web.respondsToSelector(sel!(_setUseSystemAppearance:)) && web.respondsToSelector(sel!(_useSystemAppearance)) {
        // SAFETY: it's there, and it's a yes or no.
        unsafe {
            let is: bool = msg_send![web, _useSystemAppearance];
            if is != on {
                let _: () = msg_send![web, _setUseSystemAppearance: on];
            }
        }
    }
}

pub fn paint_background(web: &WKWebView) {
    unsafe {
        if web.respondsToSelector(sel!(setUnderPageBackgroundColor:)) {
            web.setUnderPageBackgroundColor(Some(&theme::ns(theme::current().content)));
        }
    }
}

/// Whether a page lies on paper where it says nothing about it, or lets through what's behind it.
pub fn set_paper(web: &WKWebView, on: bool) {
    if web.respondsToSelector(sel!(_setDrawsBackground:)) && web.respondsToSelector(sel!(_drawsBackground)) {
        // SAFETY: it's there, and it's a yes or no.
        unsafe {
            let is: bool = msg_send![web, _drawsBackground];
            if is != on {
                let _: () = msg_send![web, _setDrawsBackground: on];
            }
        }
    }
}

/// Has the look follow the slider in System Settings while it's moved.
pub fn watch_slider(b: &Browser) {
    let all = objc2_foundation::NSUserDefaults::standardUserDefaults();
    unsafe { all.addObserver_forKeyPath_options_context(&b.web_delegate, &ns(super::glass::SLIDER), NSKeyValueObservingOptions::New, std::ptr::null_mut()) };
}

/// Whether this macOS can keep sign-ins apart (from macOS 14).
pub fn has_spaces() -> bool {
    objc2::class!(WKWebsiteDataStore).metaclass().responds_to(sel!(dataStoreForIdentifier:))
}

/// The name WebKit keeps a space's data under.
fn identifier(space: SpaceId) -> Retained<objc2_foundation::NSUUID> {
    let mut id = *b"\x56\x6f\x6c\x61\x6e\x74\x40\x00\x80\x53\x70\x61\0\0\0\0";
    id[12..].copy_from_slice(&space.to_be_bytes());
    objc2_foundation::NSUUID::from_bytes(id)
}

/// Where a space's tabs keep their cookies and data.
pub fn store(b: &mut Browser, space: SpaceId) -> Retained<WKWebsiteDataStore> {
    let mtm = b.mtm;
    if space == 0 || (space != PRIVATE && !has_spaces()) {
        return unsafe { WKWebsiteDataStore::defaultDataStore(mtm) };
    }
    let make = || unsafe { if space == PRIVATE { WKWebsiteDataStore::nonPersistentDataStore(mtm) } else { WKWebsiteDataStore::dataStoreForIdentifier(&identifier(space), mtm) } };
    b.stores.entry(space).or_insert_with(make).clone()
}

/// The last private tab closed: what they had goes with it.
pub fn forget_private(b: &mut Browser) {
    b.stores.remove(&PRIVATE);
}

/// Deletes a removed space's data, once its pages are gone.
pub fn delete_space(b: &mut Browser, space: SpaceId) {
    b.stores.remove(&space);
    if space == 0 || !has_spaces() {
        return;
    }
    let mtm = b.mtm;
    super::after(3.0, move || {
        let done = RcBlock::new(move |err: *mut NSError| {
            // Still in use, say: it's tried again at the next launch.
            if err.is_null() {
                with(move |b| spaces::deleted(b, space));
            }
        });
        unsafe { WKWebsiteDataStore::removeDataStoreForIdentifier_completionHandler(&identifier(space), &done, mtm) };
    });
}

/// Creates the web view for a tab (or adopts one WebKit made for a popup).
pub fn create(b: &mut Browser, id: TabId, config: Option<&WKWebViewConfiguration>) -> Retained<WKWebView> {
    // Each tab gets its own content controller, so its blocking can follow the site it's on.
    let cfg: Retained<WKWebViewConfiguration> = match config {
        Some(c) => c.retain(),
        None => {
            // (A page made ahead isn't a tab yet: it's for the one in front.)
            let space = b.tabs.get(id).map_or(b.tabs.space(), |t| t.space);
            let own = b.config.copy();
            let store = store(b, space);
            unsafe {
                own.setWebsiteDataStore(&store);
                // (Its own, for `give_glass` to be about this tab and no other.)
                own.setPreferences(&preferences(b.mtm));
            }
            own
        }
    };
    let ucc = unsafe { WKUserContentController::new(b.mtm) };
    unsafe {
        ucc.addScriptMessageHandler_name(ProtocolObject::from_ref(&*b.web_delegate), &ns("volant"));
        ucc.addScriptMessageHandler_name(ProtocolObject::from_ref(&*b.web_delegate), &ns("volantPicker"));
        ucc.addScriptMessageHandler_contentWorld_name(ProtocolObject::from_ref(&*b.web_delegate), &WKContentWorld::defaultClientWorld(b.mtm), &ns(canard::logins::HANDLER));
        cfg.setUserContentController(&ucc);
    }
    let web = PageView::alloc(b.mtm).set_ivars(());
    let web: Retained<PageView> = unsafe { msg_send![super(web), initWithFrame: b.ui.content.bounds(), configuration: &*cfg] };
    let web: Retained<WKWebView> = web.into_super();
    unsafe {
        web.setNavigationDelegate(Some(ProtocolObject::from_ref(&*b.web_delegate)));
        web.setUIDelegate(Some(ProtocolObject::from_ref(&*b.web_delegate)));
        web.setAllowsBackForwardNavigationGestures(true);
        web.setAllowsMagnification(true);
        if web.respondsToSelector(sel!(setInspectable:)) {
            web.setInspectable(true);
        }
    }
    web.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
    paint_background(&web);
    for key in OBSERVED {
        unsafe { web.addObserver_forKeyPath_options_context(&b.web_delegate, &ns(key), NSKeyValueObservingOptions::New, std::ptr::null_mut()) };
    }
    b.webs.insert(id, WebTab { web: web.clone(), ucc, recorded: String::new(), storage: None, stay: false, shares: config.is_some() });
    web
}

/// Tears down a tab's web view, freeing its memory (closing or sleeping a tab).
pub fn release(b: &mut Browser, id: TabId) {
    logins::gone(b, id);
    if let Some(t) = b.webs.remove(&id) {
        unsafe {
            for key in OBSERVED {
                t.web.removeObserver_forKeyPath(&b.web_delegate, &ns(key));
            }
            t.web.stopLoading();
            t.web.setNavigationDelegate(None);
            t.web.setUIDelegate(None);
        }
        t.web.removeFromSuperview();
        // WebKit would keep the page's process for half an hour, in case another
        // page of the site is opened. The memory's worth more. (A moment later,
        // so what the page last saved or sent is on its way.)
        super::after(0.5, move || {
            if !t.shares && t.web.respondsToSelector(sel!(_killWebContentProcess)) {
                let _: () = unsafe { msg_send![&*t.web, _killWebContentProcess] };
            }
            drop(t);
        });
    }
}

/// Loads an address in a view that isn't in front. `state`: the pages to put
/// behind it (see [`state`]).
pub fn open_behind(b: &mut Browser, id: TabId, url: &str, state: &[u8]) {
    let web = create(b, id, None);
    if instant::is_spare(b, id) {
        unsafe { web.setAllMediaPlaybackSuspended_completionHandler(true, None) };
    }
    restore(b, id, state, true);
    load(b, id, url);
}

/// A page made ahead became a tab: it can play, and it's been visited.
pub fn shown(b: &mut Browser, id: TabId) {
    let Some(w) = b.webs.get_mut(&id) else { return };
    unsafe { w.web.setAllMediaPlaybackSuspended_completionHandler(false, None) };
    let (url, title) = (uri(w), title(w));
    if url.starts_with("http") {
        w.recorded = url.clone();
        spaces::visited(b, id, &url, &title);
    }
    if b.webs.get(&id).is_some_and(|w| !is_loading(w)) {
        fetch_icon(b, id);
    }
}

// ---------------------------------------------------------------- sleeping and waking

/// WebKit's record of a view's pages: where each was, and what was typed in it.
pub fn state(w: &WebTab) -> Vec<u8> {
    unsafe { w.web.interactionState() }.and_then(|s| s.downcast::<NSData>().ok()).map(|d| d.to_vec()).unwrap_or_default()
}

/// Gives a new view the pages in `state`. WebKit loads the last of them, unless
/// it's to `stay` for another.
fn restore(b: &mut Browser, id: TabId, state: &[u8], stay: bool) {
    let Some(w) = b.webs.get_mut(&id).filter(|_| !state.is_empty()) else { return };
    w.stay = stay;
    let web = w.web.clone();
    unsafe { web.setInteractionState(Some(&NSData::with_bytes(state))) };
}

/// Brings a sleeping tab's page back in its new view, or goes on to `instead`.
pub fn wake(b: &mut Browser, id: TabId, kept: &Kept, instead: Option<&str>) {
    let Some(w) = b.webs.get_mut(&id) else { return };
    // Coming back to it isn't another visit.
    w.recorded = kept.url.clone();
    w.storage = (!kept.storage.is_empty()).then(|| (kept.origin.clone(), kept.storage.clone()));
    restore(b, id, &kept.state, instead.is_some());
    if let Some(url) = instead {
        load(b, id, url);
    }
}

/// Takes a picture of a view as it looks now.
pub fn picture(b: &Browser, id: TabId, done: impl FnOnce(Option<Picture>) + 'static) {
    let Some(web) = b.webs.get(&id).map(|w| w.web.clone()) else { return done(None) };
    let area = web.bounds().size;
    let done = std::cell::Cell::new(Some(done));
    let taken = RcBlock::new(move |image: *mut NSImage, _e: *mut NSError| {
        let picture = unsafe { image.as_ref() }.and_then(jpeg).map(|jpeg| Picture { jpeg, size: (area.width as u32, area.height as u32) });
        if let Some(done) = done.take() {
            done(picture);
        }
    });
    unsafe {
        // As it was drawn last: it isn't in the window to be drawn again.
        let how = WKSnapshotConfiguration::new(b.mtm);
        how.setAfterScreenUpdates(false);
        web.takeSnapshotWithConfiguration_completionHandler(Some(&how), &taken);
    }
}

fn jpeg(image: &NSImage) -> Option<Vec<u8>> {
    let bitmap = NSBitmapImageRep::imageRepWithData(&*image.TIFFRepresentation()?)?;
    let quality = NSNumber::new_f64(0.8);
    let how = NSDictionary::from_slices(&[unsafe { NSImageCompressionFactor }], &[&*quality as &AnyObject]);
    unsafe { bitmap.representationUsingType_properties(NSBitmapImageFileType::JPEG, &how) }.map(|d| d.to_vec())
}

pub fn load(b: &Browser, id: TabId, url: &str) {
    if let Some(w) = b.webs.get(&id) {
        load_in(&w.web, &canard::links::cleaned(&b.settings, url));
    }
}

fn load_in(web: &WKWebView, url: &str) {
    let Some(u) = NSURL::URLWithString(&ns(url)).or_else(|| {
        // Percent-encode anything NSURL won't take as-is (spaces, non-ASCII paths).
        let enc: String = url
            .chars()
            .map(|c| if c.is_ascii() && !c.is_ascii_whitespace() && c != '"' && c != '<' && c != '>' { c.to_string() } else { c.to_string().bytes().map(|b| format!("%{b:02X}")).collect() })
            .collect();
        NSURL::URLWithString(&ns(&enc))
    }) else {
        return;
    };
    let req = objc2_foundation::NSURLRequest::requestWithURL(&u);
    unsafe { web.loadRequest(&req) };
}

/// Runs a script in a tab's page, for its effect.
pub fn eval(w: &WebTab, js: &str) {
    unsafe { w.web.evaluateJavaScript_completionHandler(&ns(js), None) };
}

pub fn is_loading(w: &WebTab) -> bool {
    unsafe { w.web.isLoading() }
}

/// Whether it's using the camera or the microphone.
pub fn is_capturing(w: &WebTab) -> bool {
    unsafe { w.web.cameraCaptureState() != WKMediaCaptureState::None || w.web.microphoneCaptureState() != WKMediaCaptureState::None }
}

pub fn title(w: &WebTab) -> String {
    unsafe { w.web.title() }.map(|t| t.to_string()).unwrap_or_default()
}

pub fn uri(w: &WebTab) -> String {
    unsafe { w.web.URL() }.and_then(|u| u.absoluteString()).map(|s| s.to_string()).unwrap_or_default()
}

/// The site a view is on, or nothing if it's on a page of Volant's own.
pub fn host(w: &WebTab) -> String {
    let url = uri(w);
    if url.starts_with("http") { volant_core::omnibox::host(&url).to_string() } else { String::new() }
}

pub fn zoom(w: &WebTab) -> f64 {
    unsafe { w.web.pageZoom() }
}

/// [`ask`], beside the page: in Canard's own world, out of the page's reach.
pub fn ask_beside(w: &WebTab, js: &str, done: impl FnOnce(Option<String>) + 'static) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let block = answer(done);
    unsafe { w.web.evaluateJavaScript_inFrame_inContentWorld_completionHandler(&ns(js), None, &WKContentWorld::defaultClientWorld(mtm), Some(&block)) };
}

/// Runs a script in a tab's page and hands on what it gave, as text.
pub fn ask(w: &WebTab, js: &str, done: impl FnOnce(Option<String>) + 'static) {
    let block = answer(done);
    unsafe { w.web.evaluateJavaScript_completionHandler(&ns(js), Some(&block)) };
}

fn answer(done: impl FnOnce(Option<String>) + 'static) -> RcBlock<dyn Fn(*mut AnyObject, *mut NSError)> {
    let done = std::cell::Cell::new(Some(done));
    RcBlock::new(move |res: *mut AnyObject, _e: *mut NSError| {
        let text = unsafe { res.as_ref() }.and_then(|o| o.downcast_ref::<NSString>()).map(|s| s.to_string());
        if let Some(done) = done.take() {
            done(text);
        }
    })
}

pub fn reload(w: &WebTab) {
    unsafe { w.web.reload() };
}

fn decide_navigation(web: &WKWebView, action: &WKNavigationAction) -> WKNavigationActionPolicy {
    let req = unsafe { action.request() };
    let url = req.URL().and_then(|u| u.absoluteString()).map(|s| s.to_string()).unwrap_or_default();
    let scheme = url.split(':').next().unwrap_or("").to_ascii_lowercase();
    let main_frame = unsafe { action.targetFrame() }.map(|f| unsafe { f.isMainFrame() }).unwrap_or(true);
    let source_internal = unsafe { action.sourceFrame() }.map(|f| unsafe { f.securityOrigin().protocol() }.to_string() == "volant").unwrap_or(false);
    let kind = unsafe { action.navigationType() };

    // Web pages can't frame or push you into Volant's own pages.
    if scheme == "volant" && (!main_frame || (!source_internal && kind == WKNavigationType::LinkActivated && !current_is_internal(web))) {
        return WKNavigationActionPolicy::Cancel;
    }
    // ⌘-click or middle-click: open in a new tab.
    if kind == WKNavigationType::LinkActivated && (scheme == "http" || scheme == "https") {
        let mods = unsafe { action.modifierFlags() };
        let middle = unsafe { action.buttonNumber() } == 2;
        if mods.contains(NSEventModifierFlags::Command) || middle {
            let front = mods.contains(NSEventModifierFlags::Shift);
            with(move |b| {
                actions::open_tab(b, &url, front);
            });
            return WKNavigationActionPolicy::Cancel;
        }
    }
    // mailto:, tel:, zoommtg:, and other app links go to the app that handles them.
    if !matches!(scheme.as_str(), "http" | "https" | "about" | "data" | "blob" | "file" | "volant" | "javascript" | "") {
        if let Some(u) = req.URL().filter(|_| !spoil(web)) {
            NSWorkspace::sharedWorkspace().openURL(&u);
        }
        return WKNavigationActionPolicy::Cancel;
    }
    if unsafe { action.respondsToSelector(sel!(shouldPerformDownload)) && action.shouldPerformDownload() } {
        return WKNavigationActionPolicy::Download;
    }
    WKNavigationActionPolicy::Allow
}

/// Just before a main-frame load: gives the tab what Canard says the page it's going to gets.
fn prepare_page(web: &WKWebView, action: &WKNavigationAction, prefs: &WKWebpagePreferences) {
    let main_frame = unsafe { action.targetFrame() }.map(|f| unsafe { f.isMainFrame() }).unwrap_or(true);
    let url = unsafe { action.request() }.URL();
    let host = url.as_ref().and_then(|u| u.host()).map(|h| h.to_string()).unwrap_or_default();
    let http = url.as_ref().and_then(|u| u.scheme()).map(|s| s.to_string().starts_with("http")).unwrap_or(false);
    let ptr = ptr_of(web);
    super::try_with(|b| {
        if !main_frame {
            return;
        }
        if let Some(w) = tab_of(b, ptr).and_then(|id| b.webs.get(&id)) {
            let javascript = super::blocking::prepare(b, w, if http { &host } else { "" });
            unsafe { prefs.setAllowsContentJavaScript(javascript) };
        }
    });
}

pub fn current_is_internal(web: &WKWebView) -> bool {
    unsafe { web.URL() }.and_then(|u| u.scheme()).map(|s| s.to_string() == "volant").unwrap_or(false)
}

fn decide_response(response: &WKNavigationResponse) -> WKNavigationResponsePolicy {
    unsafe {
        if !response.isForMainFrame() {
            return WKNavigationResponsePolicy::Allow;
        }
        let r = response.response();
        if let Some(http) = r.downcast_ref::<NSHTTPURLResponse>() {
            if let Some(cd) = http.valueForHTTPHeaderField(&ns("Content-Disposition")) {
                if cd.to_string().trim_start().to_ascii_lowercase().starts_with("attachment") {
                    return WKNavigationResponsePolicy::Download;
                }
            }
        }
        if !response.canShowMIMEType() {
            return WKNavigationResponsePolicy::Download;
        }
    }
    WKNavigationResponsePolicy::Allow
}

fn load_failed(web: &WKWebView, error: &NSError) {
    let code = error.code();
    let domain = error.domain().to_string();
    // Cancelled (-999), or turned into a download / handled elsewhere (WebKit 102, 204).
    if code == -999 || (domain == "WebKitErrorDomain" && (code == 102 || code == 204)) {
        return;
    }
    let info = error.userInfo();
    let failing = info
        .objectForKey(&ns("NSErrorFailingURLStringKey"))
        .and_then(|o| o.downcast::<NSString>().ok())
        .map(|s| s.to_string())
        .unwrap_or_default();
    let message = error.localizedDescription().to_string();
    let ptr = ptr_of(web);
    with(move |b| {
        let Some(id) = tab_of(b, ptr) else { return };
        if instant::spoil(b, id) {
            return;
        }
        let html = super::pages::error_page(&failing, &message, code);
        if let Some(t) = b.webs.get(&id) {
            let base = NSURL::URLWithString(&ns(&pages::stand_in("error", &failing)));
            unsafe { t.web.loadHTMLString_baseURL(&ns(&html), base.as_deref()) };
        }
        if let Some(tab) = b.tabs.get_mut(id) {
            if !failing.is_empty() {
                tab.url = failing.clone();
            }
        }
        ui::update_row(b, id);
        ui::update_chrome(b);
    });
}

/// A watched property changed on one of our web views.
fn changed(b: &mut Browser, ptr: usize, key: &str) {
    let Some(id) = tab_of(b, ptr) else { return };
    // Not a tab (yet): nothing to show, and it's not been visited.
    if instant::is_spare(b, id) {
        return;
    }
    let active = b.tabs.active == Some(id);
    let web = b.webs[&id].web.clone();
    match key {
        "title" => {
            let title = unsafe { web.title() }.map(|t| t.to_string()).unwrap_or_default();
            if let Some(tab) = b.tabs.get_mut(id) {
                if !title.is_empty() {
                    tab.title = title.clone();
                }
                let url = tab.url.clone();
                spaces::titled(b, id, &url, &title);
            }
            ui::update_row(b, id);
            super::mark_dirty(b);
            if active {
                ui::update_chrome(b);
            }
        }
        "URL" => {
            let url = unsafe { web.URL() }.and_then(|u| u.absoluteString()).map(|s| s.to_string()).unwrap_or_default();
            if url.is_empty() || url.starts_with("volant://error") || url.starts_with("volant://reader") {
                // Error and Reader pages stand in for the real page; keep its address.
                ui::update_chrome(b);
                return;
            }
            let url = canard::links::cleaned(&b.settings, &url);
            if let Some(tab) = b.tabs.get_mut(id) {
                if tab.url != url {
                    tab.url = url.clone();
                    super::mark_dirty(b);
                }
            }
            if let Some(w) = b.webs.get_mut(&id) {
                if w.recorded != url {
                    w.recorded = url.clone();
                    let title = unsafe { web.title() }.map(|t| t.to_string()).unwrap_or_default();
                    spaces::visited(b, id, &url, &title);
                }
            }
            ui::update_row(b, id);
            if active {
                ui::update_chrome(b);
                super::find::page_changed(b);
            }
        }
        "estimatedProgress" | "loading" => {
            if active {
                ui::update_progress(b);
                if key == "loading" {
                    ui::update_chrome(b);
                }
            }
        }
        _ => {
            if active {
                ui::update_chrome(b);
            }
        }
    }
}

const ICON_JS: &str = r#"(() => {
  const pick = [...document.querySelectorAll('link[rel~="icon" i], link[rel="shortcut icon" i], link[rel="apple-touch-icon" i]')]
    .filter((l) => l.href && !/\.svg(\?|$)/i.test(l.href))
    .sort((a, b) => (parseInt((b.sizes && b.sizes.value) || '0') >= 32 ? 1 : 0) - (parseInt((a.sizes && a.sizes.value) || '0') >= 32 ? 1 : 0))[0];
  return pick ? pick.href : location.origin + '/favicon.ico';
})()"#;

/// Finds the page's icon and downloads it in the background (once per site).
fn fetch_icon(b: &mut Browser, id: TabId) {
    let Some(tab) = b.tabs.get(id) else { return };
    if !tab.url.starts_with("http") {
        return;
    }
    let host = volant_core::omnibox::host(&tab.url).to_string();
    if b.icons.contains_key(&host) || !b.icon_requests.insert(host.clone()) {
        return;
    }
    let Some(w) = b.webs.get(&id) else { return };
    let block = RcBlock::new(move |res: *mut AnyObject, _err: *mut NSError| {
        let href = unsafe { res.as_ref() }.and_then(|o| o.downcast_ref::<NSString>()).map(|s| s.to_string());
        let Some(href) = href else { return };
        let host = host.clone();
        std::thread::spawn(move || {
            let Ok(bytes) = super::net::fetch(&href, 512 * 1024) else { return };
            if bytes.is_empty() {
                return;
            }
            super::on_main(move || {
                with(move |b| {
                    let data = NSData::with_bytes(&bytes);
                    let Some(img) = objc2_app_kit::NSImage::initWithData(objc2_app_kit::NSImage::alloc(), &data) else { return };
                    if !img.isValid() {
                        return;
                    }
                    b.icons.insert(host.clone(), img);
                    let ids: Vec<TabId> = b.tabs.list.iter().filter(|t| volant_core::omnibox::host(&t.url) == host).map(|t| t.id).collect();
                    for id in ids {
                        ui::update_row(b, id);
                    }
                });
            });
        });
    });
    unsafe { w.web.evaluateJavaScript_completionHandler(&ns(ICON_JS), Some(&block)) };
}
