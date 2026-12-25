//! Web views, and what WebKitGTK tells us about them.

use super::ffi::*;
use super::{actions, blocking, find, later, system, theme, ui, with, Browser, Paths};
use super::pages;
use crate::shared::pages::{handle, News};
use crate::shared::{files, instant, logins, sleep, spaces};
use std::ffi::{c_char, c_int};
use std::path::PathBuf;
use volant_core::omnibox;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use volant_core::tabs::{Kept, SpaceId, TabId, PRIVATE};

pub struct WebTab {
    pub view: Obj,
    /// Every tab has its own content manager, so its blocking can follow the site it's on.
    pub ucm: Obj,
    /// The site this tab is set up for (see [`blocking::prepare`]).
    pub host: String,
    /// The address it was last set up for, until that starts to load.
    pub prepared: String,
    /// The address the browser itself last sent this tab to.
    sent: String,
    /// The last address put in the history.
    recorded: String,
    /// Session storage to put back when its page starts: whose, and what.
    pub storage: Option<(String, String)>,
    /// The page of Volant's it's on: GTK draws that, over the view.
    pub page: Option<pages::Open>,
    /// Why it couldn't get where it was going, while it says so.
    pub failed: Option<pages::Failed>,
    /// It shares its process with the page that opened it, or one it opened.
    shares: bool,
}

/// What a page looked like.
pub struct Picture {
    pub jpeg: Vec<u8>,
    /// How big the page was then, in the window's measure.
    pub size: (u32, u32),
}

pub struct Download {
    pub obj: Obj,
    pub name: String,
    pub path: PathBuf,
    pub done: bool,
    pub failed: bool,
    pub finished_at: u64,
}

/// What all tabs share.
pub struct Engine {
    /// Cookies, data and caches: one set for each space that's been opened.
    sessions: HashMap<SpaceId, Obj>,
    /// Settings for pages, and for pages with their scripts off.
    pub settings: Obj,
    pub no_js: Obj,
}

impl Engine {
    pub fn new(canard: bool) -> Self {
        unsafe {
            webkit_web_context_register_uri_scheme(webkit_web_context_get_default(), c"volant".as_ptr(), serve, NULL, NULL);
            let settings = |markup: c_int| {
                let s = Obj::own(webkit_settings_new());
                g_object_set(s.ptr(), c"enable-developer-extras".as_ptr(), 1 as c_int, c"enable-javascript-markup".as_ptr(), markup, NONE);
                blocking::set_switches(s.ptr(), canard);
                s
            };
            let (with_js, no_js) = (settings(1), settings(0));
            Self { sessions: HashMap::new(), settings: with_js, no_js }
        }
    }
}

/// Where a space keeps its data, and its caches.
fn folders(paths: &Paths, space: SpaceId) -> (PathBuf, PathBuf) {
    if space == 0 { (paths.data.clone(), paths.cache.clone()) } else { (paths.data.join(format!("spaces/{space}")), paths.cache.join(format!("spaces/{space}"))) }
}

/// The session of a space's tabs: its cookies, data and caches.
pub fn session(b: &mut Browser, space: SpaceId) -> P {
    let paths = &b.paths;
    b.engine.sessions.entry(space).or_insert_with(|| unsafe {
        let path = |p: PathBuf| c(&p.to_string_lossy());
        let session = if space == PRIVATE {
            Obj::own(webkit_network_session_new_ephemeral())
        } else {
            let (data, cache) = folders(paths, space);
            let _ = std::fs::create_dir_all(&data);
            let s = Obj::own(webkit_network_session_new(path(data.join("web")).as_ptr(), path(cache.join("web")).as_ptr()));
            webkit_cookie_manager_set_persistent_storage(webkit_network_session_get_cookie_manager(s.ptr()), path(data.join("cookies.sqlite")).as_ptr(), 1);
            s
        };
        webkit_network_session_set_itp_enabled(session.ptr(), 1);
        webkit_website_data_manager_set_favicons_enabled(webkit_network_session_get_website_data_manager(session.ptr()), 1);
        on(session.ptr(), "download-started", download_started as *const (), 0);
        session
    }).ptr()
}

/// Whether tabs can have sign-ins of their own here.
pub fn has_spaces() -> bool {
    true
}

/// The last private tab closed: what they had goes with it.
pub fn forget_private(b: &mut Browser) {
    b.engine.sessions.remove(&PRIVATE);
}

/// Deletes a removed space's data, once its pages are gone.
pub fn delete_space(b: &mut Browser, space: SpaceId) {
    b.engine.sessions.remove(&space);
    let (data, cache) = folders(&b.paths, space);
    super::after(3.0, move || {
        let gone = |dir: &std::path::Path| std::fs::remove_dir_all(dir).is_ok() || !dir.exists();
        if space != 0 && gone(&data) & gone(&cache) {
            with(move |b| spaces::deleted(b, space));
        }
    });
}

/// Creates the web view for a tab. `opener`: the page that asked for this one (a popup).
pub fn create(b: &mut Browser, id: TabId, opener: Option<P>) -> P {
    // (A page made ahead isn't a tab yet: it's for the one in front.)
    let space = b.tabs.get(id).map_or(b.tabs.space(), |t| t.space);
    let session = session(b, space);
    unsafe {
        let ucm = Obj::own(webkit_user_content_manager_new());
        on(ucm.ptr(), "script-message-received::volant", message as *const (), id);
        on(ucm.ptr(), "script-message-received::volantPicker", picked as *const (), id);
        webkit_user_content_manager_register_script_message_handler(ucm.ptr(), c"volantPicker".as_ptr(), NONE);
        // Only in Canard's own world: the page can't speak to it, or see it.
        let handler = c(canard::logins::HANDLER);
        on(ucm.ptr(), &format!("script-message-received::{}", canard::logins::HANDLER), login_said as *const (), id);
        webkit_user_content_manager_register_script_message_handler(ucm.ptr(), handler.as_ptr(), c"canard".as_ptr());
        let ty = webkit_web_view_get_type();
        let (content, settings) = (c"user-content-manager".as_ptr(), c"settings".as_ptr());
        let view = match opener {
            // A popup shares its opener's session (and process: they can talk).
            Some(o) => g_object_new(ty, c"related-view".as_ptr(), o, content, ucm.ptr(), settings, b.engine.settings.ptr(), NONE),
            None => g_object_new(ty, c"network-session".as_ptr(), session, content, ucm.ptr(), settings, b.engine.settings.ptr(), NONE),
        };
        let view = Obj::keep(view);
        for (signal, f) in [
            ("decide-policy", decide as *const ()),
            ("load-changed", load_changed as *const ()),
            ("load-failed", load_failed as *const ()),
            ("web-process-terminated", process_ended as *const ()),
            ("create", create_popup as *const ()),
            ("close", close as *const ()),
            ("permission-request", permission as *const ()),
            ("enter-fullscreen", enter_fullscreen as *const ()),
            ("leave-fullscreen", leave_fullscreen as *const ()),
            ("notify::uri", uri_changed as *const ()),
            ("notify::title", title_changed as *const ()),
            ("notify::favicon", icon_changed as *const ()),
            ("notify::estimated-load-progress", progressed as *const ()),
            ("notify::is-loading", progressed as *const ()),
        ] {
            on(view.ptr(), signal, f, id);
        }
        let finder = webkit_web_view_get_find_controller(view.ptr());
        on(finder, "found-text", find::found as *const (), 0);
        on(finder, "failed-to-find-text", find::not_found as *const (), 0);
        paint_background(b, view.ptr());
        gtk_widget_set_hexpand(view.ptr(), 1);
        gtk_widget_set_vexpand(view.ptr(), 1);
        gtk_stack_add_child(b.ui.stack, view.ptr());
        // GTK only gives a size to what it shows, and a page in the background
        // should be laid out as it will be seen.
        let (w, h) = (gtk_widget_get_width(b.ui.stage), gtk_widget_get_height(b.ui.stage));
        if w > 0 && h > 0 {
            let mut least = 0;
            gtk_widget_measure(view.ptr(), 0, -1, &mut least, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            gtk_widget_size_allocate(view.ptr(), &[0, 0, w, h], -1);
        }
        let p = view.ptr();
        b.webs.insert(id, WebTab { view, ucm, host: String::new(), prepared: String::new(), sent: String::new(), recorded: String::new(), storage: None, page: None, failed: None, shares: opener.is_some() });
        if let Some(w) = b.webs.values_mut().find(|w| Some(w.view.ptr()) == opener) {
            w.shares = true;
        }
        p
    }
}

/// Loads an address in a view that isn't in front.
/// `state`: the pages to put behind it (see [`state`]).
pub fn open_behind(b: &mut Browser, id: TabId, url: &str, state: &[u8]) {
    let view = create(b, id, None);
    unsafe {
        if instant::is_spare(b, id) {
            webkit_web_view_set_is_muted(view, 1);
        }
    }
    restore(view, state);
    load(b, id, url);
}

/// A page made ahead became a tab: it can be heard, and it's been visited.
pub fn shown(b: &mut Browser, id: TabId) {
    let Some(w) = b.webs.get_mut(&id) else { return };
    unsafe { webkit_web_view_set_is_muted(w.view.ptr(), 0) };
    let url = uri(w);
    if url.starts_with("http") {
        w.recorded = url.clone();
        let title = title(w);
        spaces::visited(b, id, &url, &title);
    }
}

// ---------------------------------------------------------------- sleeping and waking

/// The engine's record of a view's pages: where each was, and what was typed in it.
pub fn state(w: &WebTab) -> Vec<u8> {
    unsafe {
        let state = webkit_web_view_get_session_state(w.view.ptr());
        if state.is_null() {
            return Vec::new();
        }
        let bytes = webkit_web_view_session_state_serialize(state);
        webkit_web_view_session_state_unref(state);
        let mut len = 0;
        let data = g_bytes_get_data(bytes, &mut len);
        let out = if data.is_null() { Vec::new() } else { std::slice::from_raw_parts(data, len).to_vec() };
        g_bytes_unref(bytes);
        out
    }
}

/// Gives a new view the pages in `state`. (It doesn't load any.)
fn restore(view: P, state: &[u8]) {
    if state.is_empty() {
        return;
    }
    unsafe {
        let bytes = g_bytes_new(state.as_ptr(), state.len());
        let state = webkit_web_view_session_state_new(bytes);
        g_bytes_unref(bytes);
        if !state.is_null() {
            webkit_web_view_restore_session_state(view, state);
            webkit_web_view_session_state_unref(state);
        }
    }
}

/// Brings a sleeping tab's page back in its new view, or goes on to `instead`.
pub fn wake(b: &mut Browser, id: TabId, kept: &Kept, instead: Option<&str>) {
    let Some(w) = b.webs.get_mut(&id) else { return };
    // Coming back to it isn't another visit.
    w.recorded = kept.url.clone();
    w.storage = (!kept.storage.is_empty()).then(|| (kept.origin.clone(), kept.storage.clone()));
    let view = w.view.ptr();
    restore(view, &kept.state);
    let item = unsafe { webkit_back_forward_list_get_current_item(webkit_web_view_get_back_forward_list(view)) };
    match instead {
        None if !item.is_null() => unsafe { webkit_web_view_go_to_back_forward_list_item(view, item) },
        _ => load(b, id, instead.unwrap_or(&kept.url)),
    }
}

/// Takes a picture of a view as it looks now.
pub fn picture(b: &Browser, id: TabId, done: impl FnOnce(Option<Picture>) + 'static) {
    type Done = Box<dyn FnOnce(Option<Picture>)>;
    unsafe extern "C" fn taken(view: P, res: P, data: P) {
        let done = Box::from_raw(data as *mut Done);
        let mut err = std::ptr::null_mut();
        let Some(texture) = Obj::take(webkit_web_view_get_snapshot_finish(view, res, &mut err)) else {
            take_error(err);
            return done(None);
        };
        let size = (gtk_widget_get_width(view).max(0) as u32, gtk_widget_get_height(view).max(0) as u32);
        let jpeg = Obj::take(gdk_pixbuf_get_from_texture(texture.ptr())).and_then(|p| jpeg(&p));
        done(jpeg.map(|jpeg| Picture { jpeg, size }));
    }
    let Some(w) = b.webs.get(&id).filter(|w| w.page.is_none()) else { return done(None) };
    let done: Done = Box::new(done);
    unsafe { webkit_web_view_get_snapshot(w.view.ptr(), 0, 0, NULL, taken, Box::into_raw(Box::new(done)) as P) };
}

unsafe fn jpeg(pixbuf: &Obj) -> Option<Vec<u8>> {
    let (mut data, mut len, mut err) = (std::ptr::null_mut(), 0, std::ptr::null_mut());
    if gdk_pixbuf_save_to_buffer(pixbuf.ptr(), &mut data, &mut len, c"jpeg".as_ptr(), &mut err, c"quality".as_ptr(), c"80".as_ptr(), NONE) == 0 {
        take_error(err);
        return None;
    }
    let out = std::slice::from_raw_parts(data, len).to_vec();
    g_free(data as P);
    Some(out)
}

/// Tears down a tab's web view, freeing its memory (closing or sleeping a tab).
pub fn release(b: &mut Browser, id: TabId) {
    logins::gone(b, id);
    if let Some(mut t) = b.webs.remove(&id) {
        if let Some(page) = t.page.take() {
            unsafe { gtk_stack_remove(b.ui.stack, page.root()) };
        }
        unsafe {
            webkit_web_view_stop_loading(t.view.ptr());
            gtk_stack_remove(b.ui.stack, t.view.ptr());
        }
        // WebKit would keep the page's process for half an hour, in case another
        // page of the site is opened. The memory's worth more. (A moment later,
        // so what the page last saved or sent is on its way.)
        super::after(0.5, move || {
            if !t.shares {
                unsafe { webkit_web_view_terminate_web_process(t.view.ptr()) };
            }
            drop(t);
        });
    }
}

/// What's behind a page: Volant's own colour until there's a page and under
/// its own ones, and white under the web's, which counts on that. (Pages that
/// say they can be dark still get a dark one from WebKit.)
pub fn paint_background(b: &Browser, view: P) {
    let url = unsafe { text(webkit_web_view_get_uri(view)) };
    let ours = url.is_empty() || omnibox::is_internal(&url);
    let c = if ours { theme::color(b, "view_bg_color") } else { Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 } };
    unsafe { webkit_web_view_set_background_color(view, &c) };
}

pub fn load(b: &mut Browser, id: TabId, url: &str) {
    let url = canard::links::cleaned(&b.settings, url);
    if let Some(w) = b.webs.get_mut(&id) {
        unsafe { webkit_web_view_load_uri(w.view.ptr(), c(&url).as_ptr()) };
        w.sent = url;
    }
}

/// Shows one of Volant's own pages made on the spot (Reader, an error).
pub fn load_page(b: &mut Browser, id: TabId, html: &str, url: &str) {
    if let Some(w) = b.webs.get_mut(&id) {
        w.sent = url.to_string();
        // What's still loading isn't wanted any more.
        unsafe { webkit_web_view_stop_loading(w.view.ptr()) };
        // (Loaded any other way, it'd have no place of its own to go back from.)
        unsafe { webkit_web_view_load_alternate_html(w.view.ptr(), c(html).as_ptr(), c(url).as_ptr(), c(url).as_ptr()) };
    }
}

/// The site it's on, or nothing.
pub fn host(w: &WebTab) -> String {
    w.host.clone()
}

/// How big the page is shown: 1 is as it is.
pub fn zoom(w: &WebTab) -> f64 {
    unsafe { webkit_web_view_get_zoom_level(w.view.ptr()) }
}

pub fn is_loading(w: &WebTab) -> bool {
    unsafe { webkit_web_view_is_loading(w.view.ptr()) != 0 }
}

/// Whether it's using the camera, microphone or screen, or can be heard, or
/// holds something that was typed and not saved.
pub fn is_capturing(w: &WebTab) -> bool {
    let v = w.view.ptr();
    unsafe {
        w.page.as_ref().is_some_and(|p| p.unsaved())
            || webkit_web_view_get_camera_capture_state(v) != 0
            || webkit_web_view_get_microphone_capture_state(v) != 0
            || webkit_web_view_get_display_capture_state(v) != 0
            || (webkit_web_view_is_playing_audio(v) != 0 && webkit_web_view_get_is_muted(v) == 0)
    }
}

pub fn title(w: &WebTab) -> String {
    unsafe { text(webkit_web_view_get_title(w.view.ptr())) }
}

pub fn uri(w: &WebTab) -> String {
    unsafe { text(webkit_web_view_get_uri(w.view.ptr())) }
}

/// Runs a script in a tab's page, for its effect.
pub fn eval(w: &WebTab, js: &str) {
    unsafe { webkit_web_view_evaluate_javascript(w.view.ptr(), c(js).as_ptr(), -1, NONE, NONE, NULL, None, NULL) };
}

/// Runs a script in a tab's page and hands on what it gave, as text.
pub fn ask(w: &WebTab, js: &str, done: impl FnOnce(Option<String>) + 'static) {
    ask_in(w, js, NONE, done);
}

/// [`ask`], beside the page: in Canard's own world, out of the page's reach.
pub fn ask_beside(w: &WebTab, js: &str, done: impl FnOnce(Option<String>) + 'static) {
    ask_in(w, js, c"canard".as_ptr(), done);
}

fn ask_in(w: &WebTab, js: &str, world: Str, done: impl FnOnce(Option<String>) + 'static) {
    type Done = Box<dyn FnOnce(Option<String>)>;
    unsafe extern "C" fn ready(view: P, res: P, data: P) {
        let done = Box::from_raw(data as *mut Done);
        let mut err = std::ptr::null_mut();
        let value = Obj::take(webkit_web_view_evaluate_javascript_finish(view, res, &mut err));
        if value.is_none() {
            take_error(err);
        }
        done(value.map(|v| take_text(jsc_value_to_string(v.ptr()))));
    }
    let done: Done = Box::new(done);
    let data = Box::into_raw(Box::new(done)) as P;
    unsafe { webkit_web_view_evaluate_javascript(w.view.ptr(), c(js).as_ptr(), -1, world, NONE, NULL, Some(ready), data) };
}

pub fn reload(w: &WebTab) {
    unsafe { webkit_web_view_reload(w.view.ptr()) };
}

fn id_of(data: P) -> TabId {
    data as usize as TabId
}

/// Runs `f` for the tab a signal is about, if it still has this view.
fn for_tab(data: P, f: impl FnOnce(&mut Browser, TabId) + 'static) {
    let id = id_of(data);
    with(move |b| {
        if b.webs.contains_key(&id) {
            f(b, id);
        }
    });
}

// ---------------------------------------------------------------- Volant's own pages

/// Answers a request for a volant:// address.
unsafe extern "C" fn serve(req: P, _: P) {
    let url = text(webkit_uri_scheme_request_get_uri(req));
    let view = webkit_uri_scheme_request_get_web_view(req);
    if let Some(rest) = url.strip_prefix("volant://vault/").filter(|_| pages::is_player(view)) {
        return serve_vault(req, rest);
    }
    // Volant's pages are for Volant: a website can't show or probe them.
    let from = view as usize;
    let ours = view.is_null() || text(webkit_web_view_get_uri(view)).starts_with("volant:");
    let req = Obj::own(g_object_ref(req));
    with(move |b| {
        let (mime, body) = if ours {
            let private = b.webs.iter().any(|(id, w)| w.view.ptr() as usize == from && spaces::is_private(b, *id));
            pages::serve(&url, private)
        } else { ("text/plain", String::new()) };
        unsafe {
            let bytes = g_bytes_new(body.as_ptr(), body.len());
            let stream = Obj::own(g_memory_input_stream_new_from_bytes(bytes));
            g_bytes_unref(bytes);
            webkit_uri_scheme_request_finish(req.ptr(), stream.ptr(), body.len() as i64, c(mime).as_ptr());
        }
    });
}

/// Answers a view that shows what's in the vault: a file, or a page to play it.
unsafe fn serve_vault(req: P, what: &str) {
    struct To(Obj);
    // SAFETY: only the main thread touches it.
    unsafe impl Send for To {}
    fn answer(to: To, mime: &str, body: &[u8]) {
        unsafe {
            let bytes = g_bytes_new(body.as_ptr(), body.len());
            let stream = Obj::own(g_memory_input_stream_new_from_bytes(bytes));
            g_bytes_unref(bytes);
            webkit_uri_scheme_request_finish(to.0.ptr(), stream.ptr(), body.len() as i64, c(mime).as_ptr());
        }
    }
    let to = To(Obj::own(g_object_ref(req)));
    let Some((how, id)) = what.split_once('/').and_then(|(how, id)| Some((how.to_string(), id.parse::<u64>().ok()?))) else { return answer(to, "text/plain", b"") };
    with(move |b| {
        if how == "play" || how == "start" {
            return answer(to, "text/html", crate::shared::stash::player(b, id, how == "start").as_bytes());
        }
        let mime = b.stash.shelf.get(id).map_or("text/plain", |i| volant_core::shelf::kind(&i.name).1);
        crate::shared::locker::work(b, move |s| crate::shared::stash::bytes_of(s, id), move |_, got| answer(to, mime, &got.unwrap_or_default()));
    });
}

/// A message from Reader. Web pages have no such handler (it's
/// only there while a tab is on a volant:// page), and aren't listened to.
unsafe extern "C" fn message(_ucm: P, value: P, data: P) {
    let said = take_text(jsc_value_to_string(value));
    for_tab(data, move |b, id| {
        if !uri(&b.webs[&id]).starts_with("volant:") {
            return;
        }
        let (cmd, value) = said.split_once('\n').unwrap_or((&said, ""));
        handle(b, Some(id), cmd, value);
    });
}

unsafe extern "C" fn login_said(_ucm: P, value: P, data: P) {
    let said = take_text(jsc_value_to_string(value));
    for_tab(data, move |b, id| logins::said(b, id, &said));
}

/// The element picker runs inside web pages; its messages carry a one-time token.
unsafe extern "C" fn picked(_ucm: P, value: P, _: P) {
    let said = take_text(jsc_value_to_string(value));
    with(move |b| blocking::picked(b, &said));
}

// ---------------------------------------------------------------- where a tab may go

unsafe extern "C" fn decide(_view: P, decision: P, kind: c_int, data: P) -> c_int {
    let d = Obj::own(g_object_ref(decision));
    match kind {
        0 => {
            let action = webkit_navigation_policy_decision_get_navigation_action(decision);
            let url = text(webkit_uri_request_get_uri(webkit_navigation_action_get_request(action)));
            let go = Go {
                scheme: url.split(':').next().unwrap_or("").to_ascii_lowercase(),
                url,
                link: webkit_navigation_action_get_navigation_type(action) == 0,
                back_or_reload: matches!(webkit_navigation_action_get_navigation_type(action), 2 | 3),
                other: webkit_navigation_action_get_navigation_type(action) == 5,
                middle: webkit_navigation_action_get_mouse_button(action) == 2,
                mods: webkit_navigation_action_get_modifiers(action),
                gesture: webkit_navigation_action_is_user_gesture(action) != 0,
            };
            let id = id_of(data);
            with(move |b| unsafe {
                if !navigate(b, id, &go) {
                    return webkit_policy_decision_ignore(d.ptr());
                }
                // The filters have to be there before the page is asked for. WebKitGTK
                // doesn't say if this is the page or a frame in it; these are the page.
                // (Anything else is set up as it starts to load, a moment later.)
                if !go.other || b.webs.get(&id).is_some_and(|w| w.sent == go.url) {
                    blocking::prepare(b, id, &go.url);
                }
                webkit_policy_decision_use(d.ptr())
            });
        }
        2 => {
            let r = webkit_response_policy_decision_get_response(decision);
            let headers = webkit_uri_response_get_http_headers(r);
            let attachment = !headers.is_null() && text(soup_message_headers_get_one(headers, c"Content-Disposition".as_ptr())).trim_start().to_ascii_lowercase().starts_with("attachment");
            let main = webkit_response_policy_decision_is_main_frame_main_resource(decision) != 0;
            // A page made ahead that turns out to be a file or an error: left for a real tab.
            if main && (attachment || webkit_uri_response_get_status_code(r) >= 400) && super::try_with(|b| instant::spoil(b, id_of(data))).unwrap_or(false) {
                webkit_policy_decision_ignore(decision);
                return 1;
            }
            if webkit_response_policy_decision_is_mime_type_supported(decision) == 0 || (attachment && main) {
                webkit_policy_decision_download(decision);
                return 1;
            }
            let url = text(webkit_uri_response_get_uri(r));
            let id = id_of(data);
            with(move |b| unsafe {
                // Where redirects ended up, if that's another site.
                if main && b.webs.get(&id).is_some_and(|w| w.host != blocking::site_of(&url)) {
                    blocking::prepare(b, id, &url);
                }
                webkit_policy_decision_use(d.ptr());
            });
        }
        _ => return 0,
    }
    1
}

struct Go {
    url: String,
    scheme: String,
    link: bool,
    back_or_reload: bool,
    other: bool,
    middle: bool,
    mods: u32,
    gesture: bool,
}

/// Whether a tab goes where it's asked to.
fn navigate(b: &mut Browser, id: TabId, go: &Go) -> bool {
    let Some(w) = b.webs.get(&id) else { return false };
    // Web pages can't show, frame or push you into Volant's own pages.
    if go.scheme == "volant" {
        return go.url == w.sent || go.back_or_reload || uri(w).starts_with("volant:");
    }
    // Ctrl-click or middle-click: open in a new tab.
    let (shift, ctrl) = (go.mods & 1 != 0, go.mods & 4 != 0);
    if go.link && (go.middle || ctrl) && matches!(go.scheme.as_str(), "http" | "https") {
        actions::open_tab(b, &go.url, shift);
        return false;
    }
    // mailto:, tel:, zoommtg:, and other app links go to the app that handles them.
    if !matches!(go.scheme.as_str(), "http" | "https" | "about" | "data" | "blob" | "file" | "javascript" | "") {
        if go.gesture && !instant::is_spare(b, id) {
            system::open_with_desktop(&go.url);
        }
        return false;
    }
    true
}

unsafe extern "C" fn load_changed(view: P, event: c_int, data: P) {
    // Started or redirected: give the tab what Canard says the page it's going to gets.
    if event <= 1 {
        let url = text(webkit_web_view_get_uri(view));
        for_tab(data, move |b, id| {
            if b.webs.get_mut(&id).map(|w| std::mem::take(&mut w.prepared)) != Some(url.clone()) {
                blocking::prepare(b, id, &url);
            }
        });
    } else if event == 3 {
        for_tab(data, |b, _| sleep::look_soon(b));
    } else if event == 2 {
        for_tab(data, |b, id| {
            pages::arrived(b, id);
            if let Some(w) = b.webs.get_mut(&id) {
                w.storage = None;
                let view = w.view.ptr();
                paint_background(b, view);
            }
            logins::gone(b, id);
        });
        // It's this page now: the buttons may mean something else.
        for_tab(data, |b, id| {
            if b.tabs.active == Some(id) {
                ui::update_chrome(b);
            }
        });
    }
}

unsafe extern "C" fn load_failed(_view: P, _event: c_int, failing: Str, err: *const GError, data: P) -> c_int {
    let (domain, code) = (text(g_quark_to_string((*err).domain)).to_lowercase(), (*err).code);
    let (failing, why) = (text(failing), text((*err).message));
    // Stopped, or turned into a download or handled elsewhere.
    if (domain.contains("network") && code == 302) || (domain.contains("policy") && code == 102) || code == 204 {
        return 1;
    }
    let id = id_of(data);
    if super::try_with(|b| instant::spoil(b, id)).unwrap_or(false) {
        return 1;
    }
    later(move || {
        with(move |b| {
            if let Some(t) = b.tabs.get_mut(id) {
                t.url = failing.clone();
            }
            pages::failed(b, id, pages::Failed { url: failing, why });
            ui::update_row(b, id);
            ui::update_chrome(b);
        })
    });
    1
}

/// The page's process crashed or was ended for its memory: bring it back.
unsafe extern "C" fn process_ended(_view: P, _why: c_int, data: P) {
    let id = id_of(data);
    later(move || with(move |b| if let Some(w) = b.webs.get(&id) { reload(w) }));
}

/// target=_blank links and window.open(): a new tab, in front.
unsafe extern "C" fn create_popup(view: P, action: P, data: P) -> P {
    if super::try_with(|b| instant::spoil(b, id_of(data))).unwrap_or(true) {
        return NULL;
    }
    let url = text(webkit_uri_request_get_uri(webkit_navigation_action_get_request(action)));
    let background = webkit_navigation_action_get_mouse_button(action) == 2;
    super::try_with(|b| actions::adopt_popup(b, view, &url, !background)).unwrap_or(NULL)
}

unsafe extern "C" fn close(_view: P, data: P) {
    for_tab(data, |b, id| if !instant::spoil(b, id) { actions::close_tab(b, id) });
}

/// A page wants the camera, your location, and so on: ask.
unsafe extern "C" fn permission(view: P, request: P, data: P) -> c_int {
    if super::try_with(|b| instant::spoil(b, id_of(data))).unwrap_or(false) {
        webkit_permission_request_deny(request);
        return 1;
    }
    let what = match text(g_type_name_from_instance(request)).as_str() {
        "WebKitUserMediaPermissionRequest" => "use your camera or microphone",
        "WebKitGeolocationPermissionRequest" => "know where you are",
        "WebKitNotificationPermissionRequest" => "send you notifications",
        "WebKitDeviceInfoPermissionRequest" => "see which cameras and microphones you have",
        "WebKitPointerLockPermissionRequest" => "take over the pointer",
        "WebKitClipboardPermissionRequest" => "read what you copied",
        "WebKitWebsiteDataAccessPermissionRequest" => "use its cookies on this page",
        "WebKitMediaKeySystemPermissionRequest" => "play protected media",
        _ => return 0,
    };
    let host = omnibox::host(&text(webkit_web_view_get_uri(view))).to_string();
    let request = Obj::own(g_object_ref(request));
    with(move |b| {
        ui::question(b, &format!("{host} wants to {what}"), &["Don’t Allow", "Allow"], move |_, answer| unsafe {
            if answer == 1 { webkit_permission_request_allow(request.ptr()) } else { webkit_permission_request_deny(request.ptr()) }
        })
    });
    1
}

unsafe extern "C" fn enter_fullscreen(_view: P, _: P) -> c_int {
    with(|b| ui::set_fullscreen_page(b, true));
    0
}

unsafe extern "C" fn leave_fullscreen(_view: P, _: P) -> c_int {
    with(|b| ui::set_fullscreen_page(b, false));
    0
}

// ---------------------------------------------------------------- what a tab shows

unsafe extern "C" fn uri_changed(_view: P, _: P, data: P) {
    for_tab(data, |b, id| {
        // Not a tab (yet): nothing to show, and it's not been visited.
        if instant::is_spare(b, id) {
            return;
        }
        pages::open(b, id);
        let w = b.webs.get_mut(&id).expect("checked");
        let url = uri(w);
        if url.is_empty() || url == "about:blank" || url.starts_with("volant://error") || url.starts_with("volant://reader") {
            // Error and Reader pages stand in for the real page; keep its address.
            return ui::update_chrome(b);
        }
        let url = canard::links::cleaned(&b.settings, &url);
        let new = std::mem::replace(&mut w.recorded, url.clone()) != url;
        let title = unsafe { text(webkit_web_view_get_title(w.view.ptr())) };
        if let Some(tab) = b.tabs.get_mut(id).filter(|t| t.url != url) {
            tab.url = url.clone();
            super::mark_dirty(b);
        }
        if new {
            spaces::visited(b, id, &url, &title);
        }
        ui::update_row(b, id);
        if b.tabs.active == Some(id) {
            ui::update_chrome(b);
            find::close(b);
        }
    });
}

unsafe extern "C" fn title_changed(_view: P, _: P, data: P) {
    for_tab(data, |b, id| {
        if instant::is_spare(b, id) {
            return;
        }
        let title = title(&b.webs[&id]);
        if let Some(tab) = b.tabs.get_mut(id) {
            if !title.is_empty() {
                tab.title = title.clone();
            }
            let url = tab.url.clone();
            spaces::titled(b, id, &url, &title);
        }
        ui::update_row(b, id);
        super::mark_dirty(b);
        if b.tabs.active == Some(id) {
            ui::update_chrome(b);
        }
    });
}

unsafe extern "C" fn icon_changed(view: P, _: P, data: P) {
    let icon = webkit_web_view_get_favicon(view);
    let host = omnibox::host(&text(webkit_web_view_get_uri(view))).to_string();
    if icon.is_null() || host.is_empty() {
        return;
    }
    let icon = Obj::own(g_object_ref(icon));
    for_tab(data, move |b, _| {
        have_icon(b, &host, icon);
    });
}

fn have_icon(b: &mut Browser, host: &str, icon: Obj) {
    b.icons.insert(host.to_string(), icon);
    let same: Vec<TabId> = b.tabs.list.iter().filter(|t| omnibox::host(&t.url) == host).map(|t| t.id).collect();
    for id in same {
        ui::update_row(b, id);
    }
    pages::tell(b, News::Icon(host));
}

/// Asks WebKit for a site's icon from an earlier visit. It's in
/// [`Browser::icons`] a moment later, if there is one.
pub fn look_for_icon(b: &Browser, url: &str) {
    thread_local!(static ASKED: RefCell<HashSet<String>> = RefCell::new(HashSet::new()));
    unsafe extern "C" fn found(db: P, res: P, host: P) {
        let host = Box::from_raw(host as *mut String);
        let mut err = std::ptr::null_mut();
        match Obj::take(webkit_favicon_database_get_favicon_finish(db, res, &mut err)) {
            Some(icon) => with(move |b| if !b.icons.contains_key(&*host) { have_icon(b, &host, icon) }),
            None => {
                take_error(err);
            }
        }
    }
    let space = if b.tabs.is_private() { 0 } else { b.tabs.space() };
    let Some(session) = b.engine.sessions.get(&space).filter(|_| url.starts_with("http")) else { return };
    if !ASKED.with(|a| a.borrow_mut().insert(url.to_string())) {
        return;
    }
    unsafe {
        let db = webkit_website_data_manager_get_favicon_database(webkit_network_session_get_website_data_manager(session.ptr()));
        if !db.is_null() {
            let host = Box::new(omnibox::host(url).to_string());
            webkit_favicon_database_get_favicon(db, c(url).as_ptr(), NULL, found, Box::into_raw(host) as P);
        }
    }
}

unsafe extern "C" fn progressed(_view: P, _: P, data: P) {
    for_tab(data, |b, id| {
        if b.tabs.active == Some(id) {
            ui::update_progress(b);
            ui::update_chrome(b);
        }
    });
}

// ---------------------------------------------------------------- downloads

unsafe extern "C" fn download_started(_session: P, download: P, _: P) {
    on(download, "decide-destination", destination as *const (), 0);
    on(download, "notify::estimated-progress", download_progressed as *const (), 0);
    on(download, "finished", download_finished as *const (), 0);
    on(download, "failed", download_failed as *const (), 0);
    let obj = Obj::own(g_object_ref(download));
    with(move |b| b.downloads.push(Download { obj, name: "file".into(), path: PathBuf::new(), done: false, failed: false, finished_at: 0 }));
}

unsafe extern "C" fn destination(download: P, suggested: *const c_char, _: P) -> c_int {
    let name = files::safe_name(&text(suggested));
    let d = Obj::own(g_object_ref(download));
    with(move |b| {
        let _ = std::fs::create_dir_all(&b.paths.downloads);
        let path = files::unique_path(&b.paths.downloads, &name);
        unsafe { webkit_download_set_destination(d.ptr(), c(&path.to_string_lossy()).as_ptr()) };
        if let Some(d) = b.downloads.iter_mut().find(|x| x.obj == d) {
            d.name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            d.path = path;
        }
        ui::update_downloads(b);
    });
    1
}

unsafe extern "C" fn download_progressed(_d: P, _: P, _: P) {
    with(ui::update_downloads);
}

fn download_over(download: P, failed: bool) {
    with(move |b| {
        if let Some(d) = b.downloads.iter_mut().find(|d| d.obj.ptr() == download) {
            // "finished" also follows "failed".
            d.failed |= failed;
            d.done = !d.failed;
            d.finished_at = super::now();
        }
        ui::update_downloads(b);
        super::after(8.5, || with(ui::update_downloads));
    });
}

unsafe extern "C" fn download_finished(download: P, _: P) {
    download_over(download, false);
}

unsafe extern "C" fn download_failed(download: P, _err: P, _: P) {
    download_over(download, true);
}
