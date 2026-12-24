//! Canard on Linux: carries out what the `canard` crate decides, with WebKitGTK.
//!
//! Every tab has its own content manager. As a page starts to load,
//! [`prepare`] gives that tab what Canard says the page gets: the filters (or
//! none, on a trusted site) and the scripts for that one site. WebKitGTK keeps
//! compiled filters on disk, so at launch Volant only loads them by name.

use super::ffi::*;
use super::{on_main, with, Browser, Paths};
use crate::shared::pages::{self, News};
use canard::shield::{Shield, Step, NAME_PREFIX};
use canard::{ubo, World};
use std::cell::RefCell;
use std::ffi::c_int;
use std::rc::Rc;
use volant_core::store::Settings;
use volant_core::tabs::TabId;

/// A compiled list. (Filters are counted, but aren't GObjects.)
pub struct Filter(P);
impl Drop for Filter {
    fn drop(&mut self) {
        unsafe { webkit_user_content_filter_unref(self.0) }
    }
}
impl Clone for Filter {
    fn clone(&self) -> Self {
        Filter(unsafe { webkit_user_content_filter_ref(self.0) })
    }
}

pub struct State {
    pub shield: Shield,
    /// Where WebKitGTK keeps compiled filters.
    store: Obj,
    /// The compiled lists every (untrusted) tab gets.
    pub lists: Vec<Filter>,
    /// The compiled rules that hold embeds back.
    embeds: Option<Filter>,
    /// The hidden view taking in a uBlock Origin release, and its content manager.
    release: Option<(Obj, Obj)>,
}

impl State {
    pub fn new(paths: &Paths) -> Self {
        let dir = c(&paths.data.join("ublock/compiled").to_string_lossy());
        Self { shield: Shield::default(), store: Obj::own(unsafe { webkit_user_content_filter_store_new(dir.as_ptr()) }), lists: Vec::new(), embeds: None, release: None }
    }
}

/// Asks the shield for something, and carries out what it says until it rests.
pub fn ask(b: &mut Browser, what: impl FnOnce(&mut Shield, &mut Settings) -> Step) {
    let updated = b.settings.lists_updated;
    let step = what(&mut b.blocking.shield, &mut b.settings);
    if b.settings.lists_updated != updated {
        b.settings.save(&b.paths.settings);
    }
    push_status(b);
    carry_out(b, step);
}

fn carry_out(b: &mut Browser, step: Step) {
    match step {
        Step::Rest => {}
        Step::Run(task) => {
            std::thread::spawn(move || {
                let agent = super::net::options().user_agent;
                let done = task.run(&|url, o| super::net::get(url, &volant_core::http::Options { user_agent: agent.clone(), ..o.clone() }));
                on_main(move || with(move |b| ask(b, |sh, s| sh.finished(s, done))));
            });
        }
        Step::Release(version) => load_release(b, &version),
        Step::LookUp(names) => look_up(b, names),
        Step::Compile(lists) => compile(b, lists),
        Step::Clear => install(b, Vec::new()),
    }
}

pub fn init(b: &mut Browser) {
    b.blocking.shield = Shield::open(b.paths.data.join("ublock"));
    ask(b, |sh, s| sh.start(s));
    // A few rules: compiling them takes less time than asking if they're there.
    let slot = gather(1, true, |mut made| {
        with(move |b| match made.remove(0) {
            Ok(f) => {
                b.blocking.embeds = Some(f);
                apply_to_all_tabs(b);
            }
            Err(e) => eprintln!("embeds: {e}"),
        })
    });
    unsafe {
        let rules = canard::embeds::rules();
        let source = g_bytes_new(rules.as_ptr(), rules.len());
        webkit_user_content_filter_store_save(b.blocking.store.ptr(), c(canard::embeds::NAME).as_ptr(), source, NULL, answered, slot(0));
        g_bytes_unref(source);
    }
}

pub fn rebuild(b: &mut Browser) {
    ask(b, |sh, s| sh.rebuild(s));
}

/// Tells Volant's own pages how the blocker is doing.
pub fn push_status(b: &Browser) {
    pages::tell(b, News::Blocker);
}

// ---------------------------------------------------------------- WebKitGTK's filter store

type Made = Vec<Result<Filter, String>>;

/// Collects answers that arrive in any order, then hands them on in theirs.
struct Gather {
    all: RefCell<Vec<Option<Result<Filter, String>>>>,
    then: Box<dyn Fn(Made)>,
}

struct Slot {
    gather: Rc<Gather>,
    i: usize,
    saving: bool,
}

unsafe extern "C" fn answered(store: P, res: P, data: P) {
    let Slot { gather, i, saving } = *Box::from_raw(data as *mut Slot);
    let mut err = std::ptr::null_mut();
    let finish = if saving { webkit_user_content_filter_store_save_finish } else { webkit_user_content_filter_store_load_finish };
    let f = finish(store, res, &mut err);
    gather.all.borrow_mut()[i] = Some(if f.is_null() { Err(take_error(err).2) } else { Ok(Filter(f)) });
    if gather.all.borrow().iter().all(Option::is_some) {
        let all = gather.all.borrow_mut().drain(..).flatten().collect();
        (gather.then)(all);
    }
}

fn gather(n: usize, saving: bool, then: impl Fn(Made) + 'static) -> impl Fn(usize) -> P {
    let gather = Rc::new(Gather { all: RefCell::new((0..n).map(|_| None).collect()), then: Box::new(then) });
    move |i| Box::into_raw(Box::new(Slot { gather: gather.clone(), i, saving })) as P
}

fn look_up(b: &mut Browser, names: Vec<String>) {
    let slot = gather(names.len(), false, |found| {
        with(move |b| {
            let all = found.iter().all(Result::is_ok);
            if all {
                install(b, found.into_iter().flatten().collect());
            }
            ask(b, |sh, s| sh.found(s, all));
        })
    });
    for (i, name) in names.iter().enumerate() {
        unsafe { webkit_user_content_filter_store_load(b.blocking.store.ptr(), c(name).as_ptr(), NULL, answered, slot(i)) };
    }
}

fn compile(b: &mut Browser, lists: Vec<(String, String)>) {
    let names: Vec<String> = lists.iter().map(|l| l.0.clone()).collect();
    let started = std::time::Instant::now();
    let slot = gather(lists.len(), true, move |made| {
        let (names, ms) = (names.clone(), started.elapsed().as_millis());
        with(move |b| {
            let error = made.iter().find_map(|r| r.as_ref().err().cloned());
            eprintln!("shield: WebKitGTK compiled {} lists in {ms} ms, {}", made.len(), error.as_deref().unwrap_or("all well"));
            install(b, made.into_iter().flatten().collect());
            clean_up(b, names);
            ask(b, |sh, s| sh.compiled(s, error.map_or(Ok(()), Err), ms));
            // The rules took tens of megabytes to write out: give them back.
            unsafe { malloc_trim(0) };
        })
    });
    for (i, (name, rules)) in lists.iter().enumerate() {
        unsafe {
            let source = g_bytes_new(rules.as_ptr(), rules.len());
            webkit_user_content_filter_store_save(b.blocking.store.ptr(), c(name).as_ptr(), source, NULL, answered, slot(i));
            g_bytes_unref(source);
        }
    }
}

/// Removes compiled lists from earlier builds.
fn clean_up(b: &Browser, keep: Vec<String>) {
    // It insists on being able to answer.
    unsafe extern "C" fn removed(_: P, _: P, _: P) {}
    unsafe extern "C" fn names(store: P, res: P, data: P) {
        let keep = Box::from_raw(data as *mut Vec<String>);
        let ids = webkit_user_content_filter_store_fetch_identifiers_finish(store, res);
        if ids.is_null() {
            return;
        }
        let mut at = ids;
        while !(*at).is_null() {
            let name = take_text(*at);
            if name.starts_with(NAME_PREFIX) && !keep.contains(&name) {
                webkit_user_content_filter_store_remove(store, c(&name).as_ptr(), NULL, removed, NULL);
            }
            at = at.add(1);
        }
        g_free(ids as P);
    }
    unsafe { webkit_user_content_filter_store_fetch_identifiers(b.blocking.store.ptr(), NULL, names, Box::into_raw(Box::new(keep)) as P) };
}

/// Gives every open tab these lists (or none, if its site is trusted).
fn install(b: &mut Browser, lists: Vec<Filter>) {
    b.blocking.lists = lists;
    apply_to_all_tabs(b);
}

fn apply_to_all_tabs(b: &Browser) {
    for w in b.webs.values() {
        set_lists(b, w.ucm.ptr(), site_on(b, &w.host));
    }
}

fn set_lists(b: &Browser, ucm: P, on: bool) {
    unsafe {
        webkit_user_content_manager_remove_all_filters(ucm);
        let embeds = b.blocking.embeds.iter().filter(|_| b.settings.embeds);
        for l in b.blocking.lists.iter().filter(|_| on).chain(embeds) {
            webkit_user_content_manager_add_filter(ucm, l.0);
        }
    }
}

// ---------------------------------------------------------------- pages

/// The site an address is on ("" if it isn't a web page).
pub fn site_of(url: &str) -> String {
    match url.starts_with("http://") || url.starts_with("https://") {
        true => volant_core::http::Url::parse(url).map(|u| u.host).unwrap_or_default(),
        false => String::new(),
    }
}

pub fn site_on(b: &Browser, host: &str) -> bool {
    b.blocking.shield.active(&b.settings, host)
}

/// Called as a page starts to load in a tab: gives it what Canard says it gets.
pub fn prepare(b: &mut Browser, id: TabId, url: &str) {
    let host = site_of(url);
    let page = canard::page(&b.settings, &b.blocking.shield, &host);
    let Some(w) = b.webs.get_mut(&id) else { return };
    w.host = host;
    w.prepared = url.to_string();
    let (view, ucm) = (w.view.ptr(), w.ucm.ptr());
    let storage = w.storage.as_ref().filter(|(origin, _)| site_of(&format!("{origin}/")) == w.host).map(|(origin, kept)| canard::Script {
        source: canard::sleep::storage_js(origin, kept),
        world: World::Own,
        frames: false,
    });
    let cards = b.blocking.embeds.as_ref().filter(|_| page.embeds).map(|_| canard::embeds::script());
    set_lists(b, ucm, page.rules);
    unsafe {
        // Volant's own pages can talk to it; nothing else has anything to talk to.
        webkit_user_content_manager_unregister_script_message_handler(ucm, c"volant".as_ptr(), NONE);
        if url.starts_with("volant:") {
            webkit_user_content_manager_register_script_message_handler(ucm, c"volant".as_ptr(), NONE);
        }
        webkit_user_content_manager_remove_all_scripts(ucm);
        for s in page.scripts.iter().chain(&storage).chain(&cards) {
            let (src, frames) = (c(&s.source), !s.frames as c_int);
            let script = match s.world {
                World::Page => webkit_user_script_new(src.as_ptr(), frames, 0, NULL, NULL),
                World::Own => webkit_user_script_new_for_world(src.as_ptr(), frames, 0, c"canard".as_ptr(), NULL, NULL),
            };
            webkit_user_content_manager_add_script(ucm, script);
            webkit_user_script_unref(script);
        }
        webkit_web_view_set_settings(view, if page.javascript { b.engine.settings.ptr() } else { b.engine.no_js.ptr() });
    }
}

/// The person switched Canard's speed-ups on or off.
pub fn apply_switches(b: &Browser) {
    for s in [&b.engine.settings, &b.engine.no_js] {
        set_switches(s.ptr(), b.settings.canard);
    }
}

/// Sets WebKitGTK's own feature switches as Canard likes them, by name, where
/// this version has them.
pub fn set_switches(settings: P, canard: bool) {
    unsafe {
        let all = webkit_settings_get_all_features();
        for i in 0..webkit_feature_list_get_length(all) {
            let f = webkit_feature_list_get(all, i);
            if let Some(on) = canard::switch(&text(webkit_feature_get_identifier(f))) {
                webkit_settings_set_feature_enabled(settings, f, (on == canard) as c_int);
            }
        }
        webkit_feature_list_unref(all);
    }
}

// ---------------------------------------------------------------- uBlock Origin's releases

unsafe extern "C" fn release_said(ucm: P, value: P, _: P) {
    let answer = take_text(jsc_value_to_string(value));
    let from = ucm as usize;
    with(move |b| release_answered(b, from, &answer));
}

/// Takes in a release of uBlock Origin in a hidden view with nothing kept.
fn load_release(b: &mut Browser, version: &str) {
    let (html, base) = ubo::page(version);
    let (view, ucm) = unsafe {
        let ucm = Obj::own(webkit_user_content_manager_new());
        on(ucm.ptr(), &format!("script-message-received::{}", ubo::HANDLER), release_said as *const (), 0);
        webkit_user_content_manager_register_script_message_handler(ucm.ptr(), c(ubo::HANDLER).as_ptr(), NONE);
        let session = Obj::own(webkit_network_session_new_ephemeral());
        let view = g_object_new(webkit_web_view_get_type(), c"network-session".as_ptr(), session.ptr(), c"user-content-manager".as_ptr(), ucm.ptr(), NONE);
        let view = Obj::keep(view);
        webkit_web_view_load_alternate_html(view.ptr(), c(&html).as_ptr(), c(&base).as_ptr(), c(&base).as_ptr());
        (view, ucm)
    };
    let from = ucm.ptr() as usize;
    b.blocking.release = Some((view, ucm));
    super::after(ubo::TIMEOUT_SECS, move || with(move |b| release_answered(b, from, "")));
}

/// The hidden view's answer (`""` once it has had long enough). `from`: its content manager.
fn release_answered(b: &mut Browser, from: usize, answer: &str) {
    if b.blocking.release.as_ref().map(|r| r.1 .ptr() as usize) != Some(from) {
        return;
    }
    // Not dropped here: this can be running inside one of its own signals.
    if let Some(done) = b.blocking.release.take() {
        super::later(move || drop(done));
    }
    ask(b, |sh, s| sh.answered(s, answer));
}

// ---------------------------------------------------------------- what the person changes

/// The shield button: turn blocking off (or back on) for the site in front, and reload it.
pub fn toggle_site(b: &mut Browser) {
    let Some(w) = b.tabs.active.and_then(|id| b.webs.get(&id)).filter(|w| !w.host.is_empty()) else { return };
    b.blocking.shield.toggle_site(&w.host);
    super::web::reload(w);
    super::ui::update_chrome(b);
    push_status(b);
}

pub fn set_trusted(b: &mut Browser, text: &str) {
    b.blocking.shield.set_trusted(text);
    apply_to_all_tabs(b);
}

pub fn set_my_filters(b: &mut Browser, text: &str) {
    b.blocking.shield.set_my_filters(text);
    rebuild(b);
}

pub fn set_lists_selected(b: &mut Browser, ids: &str) {
    b.settings.set("ublock_lists", ids);
    b.settings.save(&b.paths.settings);
    rebuild(b);
}

/// Starts the element picker in the tab in front.
pub fn pick_element(b: &Browser) {
    if let Some(w) = b.tabs.active.and_then(|id| b.webs.get(&id)).filter(|w| !w.host.is_empty()) {
        super::web::eval(w, &b.blocking.shield.picker());
    }
}

/// The picker chose something.
pub fn picked(b: &mut Browser, message: &str) {
    if b.blocking.shield.picked(message) {
        rebuild(b);
    }
}
