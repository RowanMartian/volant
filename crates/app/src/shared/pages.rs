//! Volant's own pages (volant://welcome, newtab, settings, history) and the
//! messages they send back.

use super::{favicons, import, logins, spaces, weather};
use crate::os::{actions, blocking, system, theme, ui, updater, web, Browser};
use volant_core::json::{self, Obj};
use volant_core::search::{self, ENGINES};
use volant_core::tabs::TabId;

const STYLE: &str = include_str!("../../../../assets/pages/style.css");
const SCRIPT: &str = include_str!("../../../../assets/pages/volant.js");
const WELCOME: &str = include_str!("../../../../assets/pages/welcome.html");
const NEWTAB: &str = include_str!("../../../../assets/pages/newtab.html");
const SETTINGS: &str = include_str!("../../../../assets/pages/settings.html");
const HISTORY: &str = include_str!("../../../../assets/pages/history.html");
const BOOKMARKS: &str = include_str!("../../../../assets/pages/bookmarks.html");
const IMPORT: &str = include_str!("../../../../assets/pages/import.html");
const PASSWORDS: &str = include_str!("../../../../assets/pages/passwords.html");
const ERROR: &str = include_str!("../../../../assets/pages/error.html");
const READER: &str = include_str!("../../../../assets/pages/reader.html");
const BLOCKER: &str = include_str!("../../../../assets/pages/blocker.html");
const ICON: &str = include_str!("../../../../assets/icon.svg");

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
        .done()
}

fn binary_mb() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let len = std::fs::metadata(exe).ok()?.len() as f64 / 1_048_576.0;
    Some(if len < 10.0 { format!("{len:.1} MB") } else { format!("{len:.0} MB") })
}

fn page_data(b: &Browser, page: &str) -> String {
    match page {
        "welcome" => {
            let mut o = Obj::new().raw("engines", &engines_json()).raw("settings", &settings_json(b)).raw("sources", &import::json()).bool("isDefault", system::is_default()).str("version", crate::VERSION);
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
            Obj::new().raw("favorites", &favorites_json(b)).bool("private", b.tabs.is_private()).raw("weather", &weather).str("engineName", search::engine(&s.engine).name).done()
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
            .raw("spaces", &if web::has_spaces() { spaces::json(b) } else { "null".into() })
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

fn send_favorites(b: &Browser, err: &str) {
    notify(b, &format!("window.volantFavorites && volantFavorites({}, {})", favorites_json(b), json::string(err)));
}

/// A page with its data in, and its words fitted to the system it's on (⌘ or Ctrl).
fn fill(template: &str, data: &str) -> Vec<u8> {
    let page = system::WORDS.iter().fold(template.to_string(), |t, (mac, here)| t.replace(mac, here));
    page.replacen("__VOLANT_DATA__", data, 1).into_bytes()
}

/// Answers a request for a volant:// URL.
pub fn serve(b: &Browser, url: &str) -> (&'static str, Vec<u8>) {
    let rest = url.strip_prefix("volant://").unwrap_or("");
    let path = rest.split(['?', '#']).next().unwrap_or("").trim_end_matches('/');
    // A favourite's icon, served from the page's own origin (volant://newtab/site-icon/host).
    if let Some((_, key)) = path.split_once("/site-icon/") {
        return favicons::serve(b, key).unwrap_or(("image/png", Vec::new()));
    }
    match path {
        "app/style.css" => ("text/css", STYLE.as_bytes().to_vec()),
        "app/volant.js" => ("text/javascript", SCRIPT.as_bytes().to_vec()),
        "app/icon.svg" => ("image/svg+xml", ICON.as_bytes().to_vec()),
        "welcome" => ("text/html", fill(WELCOME, &page_data(b, "welcome"))),
        "newtab" | "" => {
            favicons::ensure(b);
            ("text/html", fill(NEWTAB, &page_data(b, "newtab")))
        }
        "settings" => ("text/html", fill(SETTINGS, &page_data(b, "settings"))),
        "history" => ("text/html", fill(HISTORY, &page_data(b, "history"))),
        "bookmarks" => ("text/html", fill(BOOKMARKS, &Obj::new().raw("bookmarks", &import::bookmarks_json(b)).done())),
        "import" => ("text/html", fill(IMPORT, &Obj::new().raw("sources", &import::json()).done())),
        "passwords" => ("text/html", fill(PASSWORDS, &Obj::new().str("store", system::PASSWORD_STORE).done())),
        "blocker" => ("text/html", fill(BLOCKER, &b.blocking.shield.page_data(&b.settings))),
        "error" | "reader" => ("text/html", real_page(url)),
        _ => ("text/html", fill(ERROR, &Obj::new().str("message", "Volant has no page here.").num("code", 404).done())),
    }
}

/// The address of a page Volant shows in place of `url`: an error, or Reader.
/// WebKit is handed those pages as text, so it can only ask for one by its
/// address later, going back to it: then `real_page` answers.
pub fn stand_in(kind: &str, url: &str) -> String {
    format!("volant://{kind}?{}", volant_core::search::encode_query(url))
}

/// A page that goes straight on to the one that `stand_in` stood in for.
fn real_page(url: &str) -> Vec<u8> {
    let real = url.split_once('?').map(|(_, q)| volant_core::search::decode_query(q)).filter(|u| u.starts_with("http")).unwrap_or("volant://newtab".into());
    format!("<!doctype html><meta name=color-scheme content='light dark'><script>location.replace({})</script>", volant_core::json::string(&real)).into_bytes()
}

/// Reader mode's page for an extracted article.
pub fn reader_page(b: &Browser, a: &volant_core::reader::Article, url: &str) -> String {
    let data = Obj::new()
        .str("title", &a.title)
        .str("byline", &a.byline)
        .str("site", &a.site)
        .str("host", volant_core::omnibox::host(url))
        .str("url", url)
        .num("minutes", a.minutes())
        .num("size", b.settings.reader_size)
        .str("font", &b.settings.reader_font)
        .str("html", &a.html)
        .done();
    READER.replacen("__VOLANT_DATA__", &data, 1)
}

pub fn error_page(url: &str, message: &str, code: isize) -> String {
    let data = Obj::new().str("url", url).str("host", volant_core::omnibox::host(url)).str("message", message).num("code", code).done();
    ERROR.replacen("__VOLANT_DATA__", &data, 1)
}

/// Runs a script in every open Volant page (to tell Settings about changes).
pub fn notify(b: &Browser, js: &str) {
    for (id, w) in &b.webs {
        if b.tabs.get(*id).map(|t| t.url.starts_with("volant://")).unwrap_or(false) {
            web::eval(w, js);
        }
    }
}

/// A message from one of Volant's pages.
pub fn handle(b: &mut Browser, tab: Option<TabId>, cmd: &str, value: &str) {
    match cmd {
        "set" => {
            let Some((k, v)) = value.split_once('=') else { return };
            if k.contains(['\n', '\r']) || v.contains(['\n', '\r']) {
                return;
            }
            if !b.settings.set(k, v) {
                return;
            }
            b.settings.save(&b.paths.settings);
            match k {
                "appearance" => {
                    theme::apply(b, b.settings.appearance);
                }
                // Switches that change what's compiled.
                "ublock" | "ublock_cosmetic" | "ublock_fonts" | "ublock_pings" => blocking::rebuild(b),
                // These apply from the next page load.
                "ublock_noscript" | "ublock_webrtc" => blocking::push_status(b),
                "canard" => blocking::apply_switches(b),
                "memory_limit" => super::sleep::look(b),
                "sidebar" => ui::layout(b),
                _ => {}
            }
        }
        "onboarded" => {
            b.settings.onboarded = true;
            b.settings.save(&b.paths.settings);
            if let Some(id) = tab {
                actions::select(b, id);
            }
            actions::navigate(b, actions::NEWTAB);
        }
        // The new tab page's search field.
        "go" => {
            let text = value.trim();
            if !text.is_empty() {
                let url = volant_core::omnibox::resolve(text, &b.settings.engine);
                actions::navigate(b, &url);
            }
        }
        // What's in it so far.
        "typing" => super::instant::consider(b, value, value),
        "favAdd" => {
            let (url, title) = value.split_once('\t').unwrap_or((value, ""));
            if b.favorites.add(url, title) {
                b.favorites.save(&b.paths.favorites);
                send_favorites(b, "");
                favicons::ensure(b);
            } else if volant_core::omnibox::as_url(url).is_none() {
                send_favorites(b, "That doesn’t look like a web address.");
            } else if b.favorites.list.len() >= volant_core::store::MAX_FAVORITES {
                send_favorites(b, "That’s the most favourites the page can show.");
            } else {
                send_favorites(b, "That site is already a favourite.");
            }
        }
        "favRemove" => {
            b.favorites.remove(value);
            b.favorites.save(&b.paths.favorites);
        }
        "favMove" => {
            if let Some((from, to)) = value.split_once('\t').and_then(|(f, t)| Some((f.parse().ok()?, t.parse().ok()?))) {
                b.favorites.reorder(from, to);
                b.favorites.save(&b.paths.favorites);
            }
        }
        "loginList" | "loginCopy" | "loginRemove" | "loginImport" => logins::handle(b, cmd, value),
        "importFrom" | "importFile" | "bookmarkRemove" => import::handle(b, cmd, value),
        "spaceAdd" => spaces::add(b, value),
        "spaceRename" => {
            if let Some((id, name)) = value.split_once('\t').and_then(|(id, name)| Some((id.parse().ok()?, name))) {
                spaces::rename(b, id, name);
            }
        }
        "spaceRemove" => {
            if let Ok(id) = value.parse() {
                spaces::remove(b, id);
            }
        }
        "weatherPlace" => weather::find_place(value),
        "memory" => super::sleep::look(b),
        "weatherFetch" => weather::refresh(b),
        "checkUpdates" => updater::check(b, true),
        "installUpdate" => updater::install(b),
        "open" => {
            if !value.is_empty() {
                actions::navigate(b, value);
            }
        }
        "makeDefault" => system::make_default(),
        "removeHistory" => b.history.remove(value),
        "clearHistory" => b.history.clear(),
        "clearData" => system::clear_website_data(b),
        "ublockUpdate" => blocking::ask(b, |sh, s| sh.refresh(s)),
        "ublockLists" => blocking::set_lists_selected(b, value),
        "ublockMyFilters" => blocking::set_my_filters(b, value),
        "ublockTrusted" => blocking::set_trusted(b, value),
        "exitReader" => actions::toggle_reader(b),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn going_back_to_a_stand_in_opens_the_real_page() {
        let url = "https://example.com/a?b=c&d=</script>\"é#x";
        let at = stand_in("reader", url);
        assert!(at.starts_with("volant://reader?") && !at.contains(['<', '"', '#']));
        let page = String::from_utf8(real_page(&at)).unwrap();
        assert_eq!(page.matches("</script>").count(), 1, "{page}");
        assert!(page.contains("example.com/a?b=c&d="), "{page}");
        assert!(String::from_utf8(real_page("volant://error?javascript%3Ax")).unwrap().contains("volant://newtab"));
    }
}
