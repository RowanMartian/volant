//! Canard on macOS: carries out what the `canard` crate decides, with WebKit.
//!
//! Every tab has its own content controller. Just before a page loads,
//! [`prepare`] gives that tab what Canard says the page gets: the rule lists
//! (or none, on a trusted site) and the scripts for that one site. WebKit
//! keeps compiled rule lists on disk, so at launch Volant only looks them up.

use super::{ns, on_main, with, Browser};
use crate::shared::pages;
use block2::RcBlock;
use canard::shield::{Shield, Step, NAME_PREFIX};
use canard::{ubo, World};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{msg_send, sel, ClassType, MainThreadOnly};
use objc2_foundation::{NSArray, NSError, NSObjectProtocol, NSString, NSURL};
use objc2_web_kit::{
    WKContentRuleList, WKContentRuleListStore, WKContentWorld, WKPreferences, WKUserContentController, WKUserScript, WKUserScriptInjectionTime, WKWebView,
    WKWebViewConfiguration, WKWebsiteDataStore,
};
use std::cell::RefCell;
use std::rc::Rc;
use volant_core::store::Settings;

#[derive(Default)]
pub struct State {
    pub shield: Shield,
    /// The compiled lists every (untrusted) tab gets.
    pub lists: Vec<Retained<WKContentRuleList>>,
    /// The compiled rules that hold embeds back.
    embeds: Option<Retained<WKContentRuleList>>,
    /// The hidden view taking in a uBlock Origin release.
    release: Option<Retained<WKWebView>>,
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
    let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(b.mtm) }) else { return };
    // A few rules: compiling them takes less time than asking if they're there.
    let done = gather(1, |mut made| {
        with(move |b| match made.remove(0) {
            Ok(l) => {
                b.blocking.embeds = Some(l);
                apply_to_all_tabs(b);
            }
            Err(e) => eprintln!("embeds: {e}"),
        })
    });
    let (name, rules) = (ns(canard::embeds::NAME), ns(&canard::embeds::rules()));
    unsafe { store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(Some(&name), Some(&rules), Some(&done(0))) };
}

pub fn rebuild(b: &mut Browser) {
    ask(b, |sh, s| sh.rebuild(s));
}

/// Tells Volant's own pages how the blocker is doing.
pub fn push_status(b: &Browser) {
    pages::notify(b, &format!("window.volantBlocker && volantBlocker({})", b.blocking.shield.status_json(&b.settings)));
}

// ---------------------------------------------------------------- WebKit's rule lists

type Lists = Vec<Result<Retained<WKContentRuleList>, String>>;

/// Collects `n` answers that arrive in any order, then hands them on in theirs.
fn gather(n: usize, then: impl Fn(Lists) + 'static) -> impl Fn(usize) -> RcBlock<dyn Fn(*mut WKContentRuleList, *mut NSError)> {
    let all: Rc<RefCell<Vec<Option<Result<Retained<WKContentRuleList>, String>>>>> = Rc::new(RefCell::new(vec![None; n]));
    let then = Rc::new(then);
    move |i| {
        let (all, then) = (all.clone(), then.clone());
        RcBlock::new(move |list: *mut WKContentRuleList, err: *mut NSError| {
            let got = unsafe { Retained::retain(list) };
            let why = || unsafe { err.as_ref() }.map_or("unknown error".into(), |e| e.localizedDescription().to_string());
            all.borrow_mut()[i] = Some(got.ok_or_else(why));
            if all.borrow().iter().all(Option::is_some) {
                then(all.borrow_mut().drain(..).flatten().collect());
            }
        })
    }
}

fn look_up(b: &mut Browser, names: Vec<String>) {
    let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(b.mtm) }) else { return };
    let done = gather(names.len(), |found| {
        with(move |b| {
            let lists: Vec<_> = found.iter().flatten().cloned().collect();
            let all = lists.len() == found.len();
            if all {
                install(b, lists);
            }
            ask(b, |sh, s| sh.found(s, all));
        })
    });
    for (i, name) in names.iter().enumerate() {
        unsafe { store.lookUpContentRuleListForIdentifier_completionHandler(Some(&ns(name)), Some(&done(i))) };
    }
}

fn compile(b: &mut Browser, lists: Vec<(String, String)>) {
    let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(b.mtm) }) else { return };
    let names: Vec<String> = lists.iter().map(|l| l.0.clone()).collect();
    let started = std::time::Instant::now();
    let done = gather(lists.len(), move |made| {
        let (names, ms) = (names.clone(), started.elapsed().as_millis());
        with(move |b| {
            let error = made.iter().find_map(|r| r.as_ref().err().cloned());
            eprintln!("shield: WebKit compiled {} lists in {ms} ms, {}", made.len(), error.as_deref().unwrap_or("all well"));
            install(b, made.into_iter().flatten().collect());
            clean_up(b, names);
            ask(b, |sh, s| sh.compiled(s, error.map_or(Ok(()), Err), ms));
        })
    });
    for (i, (name, rules)) in lists.iter().enumerate() {
        unsafe { store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(Some(&ns(name)), Some(&ns(rules)), Some(&done(i))) };
    }
}

/// Removes compiled lists from earlier builds.
fn clean_up(b: &Browser, keep: Vec<String>) {
    let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(b.mtm) }) else { return };
    let store2 = store.clone();
    let done = RcBlock::new(move |ids: *mut NSArray<NSString>| {
        let Some(ids) = (unsafe { ids.as_ref() }) else { return };
        for id in ids.iter() {
            let s = id.to_string();
            if s.starts_with(NAME_PREFIX) && !keep.contains(&s) {
                // WebKit calls this handler without checking it, so it must be a real block.
                let removed = RcBlock::new(|_err: *mut NSError| {});
                unsafe { store2.removeContentRuleListForIdentifier_completionHandler(Some(&id), Some(&removed)) };
            }
        }
    });
    unsafe { store.getAvailableContentRuleListIdentifiers(Some(&done)) };
}

/// Gives every open tab these lists (or none, if its site is trusted).
fn install(b: &mut Browser, lists: Vec<Retained<WKContentRuleList>>) {
    b.blocking.lists = lists;
    apply_to_all_tabs(b);
}

fn apply_to_all_tabs(b: &Browser) {
    for w in b.webs.values() {
        let host = unsafe { w.web.URL() }.and_then(|u| u.host()).map(|h| h.to_string()).unwrap_or_default();
        set_lists(b, &w.ucc, site_on(b, &host));
    }
}

fn set_lists(b: &Browser, ucc: &WKUserContentController, on: bool) {
    unsafe { ucc.removeAllContentRuleLists() };
    let embeds = b.blocking.embeds.iter().filter(|_| b.settings.embeds);
    for l in b.blocking.lists.iter().filter(|_| on).chain(embeds) {
        unsafe { ucc.addContentRuleList(l) };
    }
}

// ---------------------------------------------------------------- pages

pub fn site_on(b: &Browser, host: &str) -> bool {
    b.blocking.shield.active(&b.settings, host)
}

/// Called just before a page loads in a tab: gives it what Canard says pages at
/// `host` get. Returns whether the page's scripts may run.
pub fn prepare(b: &Browser, w: &super::web::WebTab, host: &str) -> bool {
    let ucc = &w.ucc;
    let page = canard::page(&b.settings, &b.blocking.shield, host);
    let cards = b.blocking.embeds.as_ref().filter(|_| page.embeds).map(|_| canard::embeds::script());
    set_lists(b, ucc, page.rules);
    unsafe { ucc.removeAllUserScripts() };
    // What a waking tab's page had in its session storage goes back first.
    let theirs = |origin: &str| volant_core::http::Url::parse(&format!("{origin}/")).is_some_and(|u| u.host.eq_ignore_ascii_case(host));
    let storage = w.storage.as_ref().filter(|(origin, _)| theirs(origin)).map(|(origin, kept)| canard::Script {
        source: canard::sleep::storage_js(origin, kept),
        world: World::Own,
        frames: false,
    });
    for s in page.scripts.iter().chain(&storage).chain(&cards) {
        let world = match s.world {
            World::Page => unsafe { WKContentWorld::pageWorld(b.mtm) },
            World::Own => unsafe { WKContentWorld::defaultClientWorld(b.mtm) },
        };
        let script = unsafe {
            WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                WKUserScript::alloc(b.mtm),
                &ns(&s.source),
                WKUserScriptInjectionTime::AtDocumentStart,
                !s.frames,
                &world,
            )
        };
        unsafe { ucc.addUserScript(&script) };
    }
    page.javascript
}

/// The person switched Canard's speed-ups on or off. (Every tab shares these preferences.)
pub fn apply_switches(b: &Browser) {
    set_switches(&b.config, b.settings.canard);
}

/// Sets WebKit's own feature switches as Canard likes them. They're found by
/// name among the ones this macOS has; where WebKit doesn't offer the list,
/// everything stays as it came.
pub fn set_switches(config: &WKWebViewConfiguration, canard: bool) {
    let prefs = unsafe { config.preferences() };
    let class = WKPreferences::class();
    if !class.responds_to(sel!(_features)) || !prefs.respondsToSelector(sel!(_setEnabled:forFeature:)) {
        return;
    }
    let features: Option<Retained<NSArray<AnyObject>>> = unsafe { msg_send![class, _features] };
    for f in features.iter().flat_map(|a| a.iter()) {
        let key: Option<Retained<NSString>> = unsafe { msg_send![&*f, key] };
        if let Some(on) = key.and_then(|k| canard::switch(&k.to_string())) {
            let _: () = unsafe { msg_send![&*prefs, _setEnabled: on == canard, forFeature: &*f] };
        }
    }
}

// ---------------------------------------------------------------- uBlock Origin's releases

/// Takes in a release of uBlock Origin in a hidden view with nothing kept.
fn load_release(b: &mut Browser, version: &str) {
    let (html, base) = ubo::page(version);
    let web = unsafe {
        let config = WKWebViewConfiguration::new(b.mtm);
        config.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(b.mtm));
        let ucc = WKUserContentController::new(b.mtm);
        ucc.addScriptMessageHandler_name(ProtocolObject::from_ref(&*b.web_delegate), &ns(ubo::HANDLER));
        config.setUserContentController(&ucc);
        let web = WKWebView::initWithFrame_configuration(WKWebView::alloc(b.mtm), super::rect(0.0, 0.0, 16.0, 16.0), &config);
        web.loadHTMLString_baseURL(&ns(&html), NSURL::URLWithString(&ns(&base)).as_deref());
        web
    };
    let ptr = Retained::as_ptr(&web) as usize;
    b.blocking.release = Some(web);
    super::after(ubo::TIMEOUT_SECS, move || with(move |b| release_answered(b, ptr, "")));
}

/// The hidden view's answer (`""` once it has had long enough). `web` is the view it came from.
pub fn release_answered(b: &mut Browser, web: usize, answer: &str) {
    if b.blocking.release.as_ref().map(|w| Retained::as_ptr(w) as usize) != Some(web) {
        return;
    }
    if let Some(web) = b.blocking.release.take() {
        unsafe {
            web.configuration().userContentController().removeScriptMessageHandlerForName(&ns(ubo::HANDLER));
            web.stopLoading();
        }
    }
    ask(b, |sh, s| sh.answered(s, answer));
}

// ---------------------------------------------------------------- what the person changes

/// The shield button: turn blocking off (or back on) for the site in front, and reload it.
pub fn toggle_site(b: &mut Browser) {
    let Some(w) = b.tabs.active.and_then(|id| b.webs.get(&id)) else { return };
    let Some(host) = unsafe { w.web.URL() }.and_then(|u| u.host()).map(|h| h.to_string()) else { return };
    b.blocking.shield.toggle_site(&host);
    unsafe { w.web.reload() };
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
    let Some(w) = b.tabs.active.and_then(|id| b.webs.get(&id)) else { return };
    let url = unsafe { w.web.URL() }.and_then(|u| u.absoluteString()).map(|s| s.to_string()).unwrap_or_default();
    if url.starts_with("http") {
        unsafe { w.web.evaluateJavaScript_completionHandler(&ns(&b.blocking.shield.picker()), None) };
    }
}

/// The picker chose something.
pub fn picked(b: &mut Browser, message: &str) {
    if b.blocking.shield.picked(message) {
        rebuild(b);
    }
}
