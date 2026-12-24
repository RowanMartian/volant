//! Volant's own pages on the Mac: HTML, with their data filled in.

use super::{system, updater, web, Browser};
use crate::shared::pages::{asset, real_page, News};
use crate::shared::{favicons, import, weather};
use volant_core::json::{self, Obj};
use volant_core::search::{self, ENGINES};

const WELCOME: &str = include_str!("../../../../assets/pages/welcome.html");
const NEWTAB: &str = include_str!("../../../../assets/pages/newtab.html");
const SETTINGS: &str = include_str!("../../../../assets/pages/settings.html");
const HISTORY: &str = include_str!("../../../../assets/pages/history.html");
const BOOKMARKS: &str = include_str!("../../../../assets/pages/bookmarks.html");
const IMPORT: &str = include_str!("../../../../assets/pages/import.html");
const PASSWORDS: &str = include_str!("../../../../assets/pages/passwords.html");
const ERROR: &str = include_str!("../../../../assets/pages/error.html");
const BLOCKER: &str = include_str!("../../../../assets/pages/blocker.html");

fn engines_json() -> String {
    json::array(ENGINES.iter().map(|e| json::array([json::string(e.id), json::string(e.name)])))
}

fn settings_json(b: &Browser) -> String {
    let s = &b.settings;
    Obj::new()
        .str("engine", &s.engine)
        .bool("ublock", s.ublock)
        .str("appearance", s.appearance.as_str())
        .bool("restore_session", s.restore_session)
        .num("suspend_minutes", s.suspend_minutes)
        .str("memory_limit", &if s.memory_limit == volant_core::store::AUTO { "auto".into() } else { s.memory_limit.to_string() })
        .bool("instant", s.instant)
        .bool("passwords", s.passwords)
        .bool("embeds", s.embeds)
        .bool("clean_links", s.clean_links)
        .bool("canard", s.canard)
        .bool("jet", s.jet)
        .bool("flyby", s.flyby)
        .bool("motion", s.motion)
        .done()
}

fn binary_mb() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let len = std::fs::metadata(exe).ok()?.len() as f64 / 1_048_576.0;
    Some(if len < 10.0 { format!("{len:.1} MB") } else { format!("{len:.0} MB") })
}

fn page_data(b: &Browser, page: &str, private: bool) -> String {
    match page {
        "welcome" => {
            let mut o = Obj::new().raw("engines", &engines_json()).raw("settings", &settings_json(b)).raw("sources", &sources_json()).bool("isDefault", system::is_default()).str("version", crate::VERSION);
            if let Some(mb) = binary_mb() {
                o = o.str("binaryMB", &mb);
            }
            o.done()
        }
        "newtab" => {
            let s = &b.settings;
            let weather = Obj::new()
                .bool("on", s.weather)
                .str("place", &s.weather_place)
                .str("unit", &s.weather_unit)
                .str("data", weather::cached(b).unwrap_or(""))
                .done();
            Obj::new().raw("favorites", &favorites_json(b)).bool("private", private).raw("weather", &weather).str("engineName", search::engine(&s.engine).name).done()
        }
        "settings" => Obj::new()
            .raw("engines", &engines_json())
            .raw("settings", &settings_json(b))
            .raw("blocker", &b.blocking.shield.status_json(&b.settings))
            .bool("isDefault", system::is_default())
            .str("version", crate::VERSION)
            .str("commit", crate::COMMIT.map(|c| &c[..c.len().min(7)]).unwrap_or(""))
            .num("historyCount", b.history.len())
            .str("update", updater::state_word(b))
            .raw("spaces", &if web::has_spaces() { spaces_json(b) } else { "null".into() })
            .done(),
        "history" => {
            let items = b.history.recent(3000).into_iter().map(|p| json::array([json::string(&p.url), json::string(&p.title), p.last.to_string()]));
            Obj::new().raw("history", &json::array(items)).done()
        }
        _ => "{}".into(),
    }
}

fn favorites_json(b: &Browser) -> String {
    json::array(b.favorites.list.iter().map(|f| json::array([json::string(&f.url), json::string(&f.title)])))
}

fn sources_json() -> String {
    json::array(import::sources_here().iter().map(|s| json::string(s)))
}

fn bookmarks_json(b: &Browser) -> String {
    json::array(b.bookmarks.list.iter().map(|m| json::array([json::string(&m.url), json::string(&m.title), json::string(&m.folder)])))
}

fn spaces_json(b: &Browser) -> String {
    json::array(b.spaces.list.iter().map(|s| json::array([s.id.to_string(), json::string(&s.name)])))
}

/// A page with its data in.
fn fill(b: &Browser, template: &str, data: &str) -> Vec<u8> {
    let page = template.replacen("__VOLANT_DATA__", data, 1);
    // (See "still" in style.css.)
    if b.settings.motion { page } else { page.replacen("<html lang=\"en\">", "<html lang=\"en\" class=\"still\">", 1) }.into_bytes()
}

/// Answers a request for a volant:// URL.
/// `private`: it's for a private tab.
pub fn serve(b: &Browser, url: &str, private: bool) -> (&'static str, Vec<u8>) {
    let rest = url.strip_prefix("volant://").unwrap_or("");
    let path = rest.split(['?', '#']).next().unwrap_or("").trim_end_matches('/');
    // A favourite's icon, served from the page's own origin (volant://newtab/site-icon/host).
    if let Some((_, key)) = path.split_once("/site-icon/") {
        return favicons::serve(b, key).unwrap_or(("image/png", Vec::new()));
    }
    if let Some((kind, text)) = asset(path) {
        return (kind, text.into_bytes());
    }
    match path {
        "welcome" => ("text/html", fill(b, WELCOME, &page_data(b, "welcome", private))),
        "newtab" | "" => {
            favicons::ensure(b);
            ("text/html", fill(b, NEWTAB, &page_data(b, "newtab", private)))
        }
        "settings" => ("text/html", fill(b, SETTINGS, &page_data(b, "settings", private))),
        "history" => ("text/html", fill(b, HISTORY, &page_data(b, "history", private))),
        "bookmarks" => ("text/html", fill(b, BOOKMARKS, &Obj::new().raw("bookmarks", &bookmarks_json(b)).done())),
        "import" => ("text/html", fill(b, IMPORT, &Obj::new().raw("sources", &sources_json()).done())),
        "passwords" => ("text/html", fill(b, PASSWORDS, &Obj::new().str("store", system::PASSWORD_STORE).done())),
        "blocker" => ("text/html", fill(b, BLOCKER, &b.blocking.shield.page_data(&b.settings))),
        "error" | "reader" => ("text/html", real_page(url)),
        _ => ("text/html", fill(b, ERROR, &Obj::new().str("message", "Volant has no page here.").num("code", 404).done())),
    }
}

pub fn error_page(url: &str, message: &str, code: isize) -> String {
    let data = Obj::new().str("url", url).str("host", volant_core::omnibox::host(url)).str("message", message).num("code", code).done();
    ERROR.replacen("__VOLANT_DATA__", &data, 1)
}

/// Runs a script in every open Volant page.
fn notify(b: &Browser, js: &str) {
    for (id, w) in &b.webs {
        if b.tabs.get(*id).map(|t| t.url.starts_with("volant://")).unwrap_or(false) {
            web::eval(w, js);
        }
    }
}

/// Tells the open pages about a change.
pub fn tell(b: &Browser, news: News) {
    let js = match news {
        News::Icon(host) => format!("window.volantIconReady && volantIconReady({})", json::string(host)),
        News::Memory { used, limit, tabs, asleep } => format!("window.volantMemory && volantMemory({used}, {limit}, {tabs}, {asleep})"),
        News::Spaces => format!("window.volantSpaces && volantSpaces({})", spaces_json(b)),
        News::Logins(all, note) => {
            let all = all.iter().map(|l| json::array([json::string(&l.site), json::string(&l.name)]));
            format!("window.volantLogins && volantLogins({}, {})", json::array(all), json::string(note))
        }
        News::Weather(Ok(raw)) => format!("window.volantWeather && volantWeather({})", json::string(raw)),
        News::Weather(Err(why)) => format!("window.volantWeather && volantWeather('', {})", json::string(why)),
        News::Place(raw) => format!("window.volantGeo && volantGeo({})", json::string(raw)),
        News::Imported(note) => format!("window.volantImported && volantImported({})", json::string(note)),
        News::Favorites(err) => format!("window.volantFavorites && volantFavorites({}, {})", favorites_json(b), json::string(err)),
        News::Update(state) => format!("window.volantUpdate && volantUpdate({})", json::string(state)),
        News::DefaultBrowser(yes) => format!("window.volantDefaultChanged && volantDefaultChanged({yes})"),
        News::Motion => format!("window.volantMotion && volantMotion({})", b.settings.motion),
        News::Blocker => format!("window.volantBlocker && volantBlocker({})", b.blocking.shield.status_json(&b.settings)),
    };
    notify(b, &js);
}

/// (The style sheet they share is as the Mac likes it.)
pub fn look() -> String {
    String::new()
}
