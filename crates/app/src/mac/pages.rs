//! Volant's own pages on the Mac: HTML, with their data filled in.

use super::{anim, glass, images, system, theme, ui, updater, web, Browser};
use crate::shared::pages::{asset, real_page, News};
use crate::shared::mail::{self, SERVICES};
use crate::shared::{favicons, import, places, weather};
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
const MAIL: &str = include_str!("../../../../assets/pages/mail.html");
const NOTES: &str = include_str!("../../../../assets/pages/notes.html");
const VAULT: &str = include_str!("../../../../assets/pages/vault.html");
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
        .bool("top", s.top)
        .bool("glass", s.glass)
        .bool("liquid", glass::is_liquid())
        .bool("bar_mail", s.bar_mail)
        .bool("bar_notes", s.bar_notes)
        .bool("bar_vault", s.bar_vault)
        .bool("mail_pictures", s.mail_pictures)
        .num("lock_minutes", s.lock_minutes)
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
fn fill(template: &str, data: &str) -> Vec<u8> {
    let page = template.replacen("__VOLANT_DATA__", data, 1);
    dress(page).into_bytes()
}

/// How a page is to look: see "still" in style.css, and glass.css.
pub fn dress(page: String) -> String {
    let a = glass::slider();
    let class = [(!anim::wanted(), "still"), (glass::on(), "glass"), (glass::on() && a < 0.5, "clearer"), (glass::on() && a > 0.5, "tinted")];
    let class = class.iter().filter(|c| c.0).map(|c| c.1).collect::<Vec<_>>().join(" ");
    if class.is_empty() { page } else { page.replacen("<html lang=\"en\">", &format!("<html lang=\"en\" class=\"{class}\" style=\"--slider:{a};{}\">", accent()), 1) }
}

/// The accent that's chosen in System Settings, in the look that has it.
fn accent() -> String {
    glass::accent().map_or(String::new(), |c| {
        let [r, g, b] = [c.0, c.1, c.2].map(|x| (x * 255.0).round());
        let darker = [r, g, b].map(|x| (x * 0.86).round());
        format!("--accent:rgb({r},{g},{b});--accent-hover:rgb({},{},{});--accent-soft:rgba({r},{g},{b},.16)", darker[0], darker[1], darker[2])
    })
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
    // One of Apple's symbols, for the Mac's own look.
    if let Some((_, name)) = path.split_once("/symbol/") {
        return ("image/png", images::symbol(name).unwrap_or_default());
    }
    if let Some((kind, text)) = asset(path) {
        return (kind, text.into_bytes());
    }
    match path {
        "welcome" => ("text/html", fill(WELCOME, &page_data(b, "welcome", private))),
        "newtab" | "" => {
            favicons::ensure(b);
            ("text/html", fill(NEWTAB, &page_data(b, "newtab", private)))
        }
        "settings" => ("text/html", fill(SETTINGS, &page_data(b, "settings", private))),
        "history" => ("text/html", fill(HISTORY, &page_data(b, "history", private))),
        "bookmarks" => ("text/html", fill(BOOKMARKS, &Obj::new().raw("bookmarks", &bookmarks_json(b)).done())),
        "import" => ("text/html", fill(IMPORT, &Obj::new().raw("sources", &sources_json()).done())),
        "passwords" => ("text/html", fill(PASSWORDS, &Obj::new().str("store", system::PASSWORD_STORE).done())),
        "mail" => {
            let services = json::array(SERVICES.iter().map(|s| json::array([s.id, s.name, s.domains, s.how, s.at].map(json::string))));
            ("text/html", fill(MAIL, &Obj::new().raw("services", &services).done()))
        }
        "notes" => ("text/html", fill(NOTES, "{}")),
        "vault" => ("text/html", fill(VAULT, "{}")),
        "blocker" => ("text/html", fill(BLOCKER, &b.blocking.shield.page_data(&b.settings))),
        "error" | "reader" => ("text/html", real_page(url)),
        _ => ("text/html", fill(ERROR, &Obj::new().str("message", "Volant has no page here.").num("code", 404).done())),
    }
}

pub fn error_page(url: &str, message: &str, code: isize) -> String {
    let data = Obj::new().str("url", url).str("host", volant_core::omnibox::host(url)).str("message", message).num("code", code).done();
    dress(ERROR.replacen("__VOLANT_DATA__", &data, 1))
}

/// Runs a script in every open Volant page.
fn notify(b: &Browser, js: &str) {
    notify_at(b, &["volant://"], || js.to_string());
}

/// Runs a script in the open pages whose addresses begin like these. It's only
/// made if there are any.
fn notify_at(b: &Browser, at: &[&str], js: impl FnOnce() -> String) {
    let there: Vec<_> = b.webs.iter().filter(|(id, _)| b.tabs.get(**id).is_some_and(|t| at.iter().any(|a| t.url.starts_with(a)))).collect();
    if !there.is_empty() {
        let js = js();
        there.into_iter().for_each(|(_, w)| web::eval(w, &js));
    }
}

/// How the private folder is, for the pages that need it.
fn locker_json(b: &Browser) -> String {
    let l = &b.locker;
    Obj::new()
        .bool("open", l.store.is_some())
        .bool("pass", l.has_pass())
        .bool("locked", l.is_locked())
        .bool("busy", l.busy)
        .bool("converting", l.converting)
        .bool("offered", b.settings.pass_offered)
        .done()
}

fn message_json(b: &Browser, w: &mail::Which, m: &volant_core::mime::Message) -> String {
    let files = m.attachments.iter().map(|a| json::array([json::string(&a.name), a.data.len().to_string(), json::string(volant_core::shelf::kind(&a.name).0.name())]));
    let to: Vec<&str> = m.to.iter().chain(&m.cc).map(|p| p.shown()).collect();
    Obj::new()
        .str("which", &mail::word(w))
        .str("subject", &m.subject)
        .str("from", m.from.shown())
        .str("email", &m.from.email)
        .str("to", &to.join(", "))
        .num("date", mail::head(b, *w).map_or(m.date, |h| h.date))
        .bool("html", m.html.is_some())
        .bool("asks", !b.settings.mail_pictures && mail::calls_out(m))
        .str("page", &mail::page(m, b.settings.mail_pictures, theme::current().dark))
        .raw("files", &json::array(files))
        .done()
}

/// Tells the private pages about a change; or gives back what wasn't for them.
fn tell_private<'a>(b: &Browser, news: News<'a>) -> Option<News<'a>> {
    const MAIL_AT: &[&str] = &["volant://mail"];
    const NOTES_AT: &[&str] = &["volant://notes"];
    const VAULT_AT: &[&str] = &["volant://vault"];
    match news {
        News::Say(what) => ui::notice(b, what),
        News::Bar => {
            let on = places::shown(b);
            notify_at(b, &["volant://settings"], || format!("window.volantBar && volantBar({}, {}, {})", on[0], on[1], on[2]));
        }
        News::Locker(note) => {
            notify_at(b, &[MAIL_AT[0], NOTES_AT[0], VAULT_AT[0], "volant://settings"], || format!("window.volantLocker && volantLocker({}, {})", locker_json(b), json::string(note)));
            if !note.is_empty() && !b.locker.is_locked() {
                ui::notice(b, note);
            }
        }
        News::Mail(role) if b.mail.loaded => notify_at(b, MAIL_AT, || format!("window.volantMail && volantMail({})", mail::json(&b.mail, role))),
        News::Mail(_) => {}
        News::MailAdded(why) => notify_at(b, MAIL_AT, || format!("window.volantMailAdded && volantMailAdded({}, {})", json::string(why), b.mail.adding)),
        News::MailOpen(w, Ok(m)) => notify_at(b, MAIL_AT, || format!("window.volantMailOpen && volantMailOpen({}, {})", json::string(&mail::word(&w)), message_json(b, &w, &m))),
        News::MailOpen(w, Err(why)) => notify_at(b, MAIL_AT, || format!("window.volantMailOpen && volantMailOpen({}, null, {})", json::string(&mail::word(&w)), json::string(&why))),
        News::Notes if b.notes.loaded => notify_at(b, NOTES_AT, || {
            let all = volant_core::notes::sorted(&b.notes.all, "").into_iter().map(|n| json::array([n.id.to_string(), json::string(&n.title()), json::string(&n.more()), n.edited.to_string(), n.pinned.to_string(), json::string(&n.text)]));
            format!("window.volantNotes && volantNotes({})", json::array(all))
        }),
        News::Notes => {}
        News::NoteAdded(id) => {
            if let Some(n) = crate::shared::notes::get(b, id) {
                notify_at(b, NOTES_AT, || {
                    let note = Obj::new().num("id", n.id).str("text", &n.text).bool("pinned", n.pinned).raw("ink", &volant_core::notes::ink_json(&n.ink)).done();
                    format!("window.volantNote && volantNote({note})")
                });
            }
        }
        News::Shelf => notify_at(b, VAULT_AT, || {
            let s = &b.stash;
            let mut o = Obj::new().bool("loaded", s.loaded).num("originals", s.originals.len()).raw("adding", &s.adding.map_or("null".into(), |(i, n)| format!("[{i},{n}]")));
            // (While many are added, they aren't all sent for each.)
            if s.adding.is_none_or(|(i, n)| n < 40 || i % 25 == 0) {
                o = o.raw("items", &json::array(s.shelf.items.iter().map(volant_core::shelf::item_json)));
            }
            format!("window.volantShelf && volantShelf({})", o.done())
        }),
        News::Added(_) => {}
        other => return Some(other),
    }
    None
}

/// Tells the open pages about a change.
pub fn tell(b: &Browser, news: News) {
    let Some(news) = tell_private(b, news) else { return };
    let js = match news {
        // (Those were for the private pages.)
        News::Say(_) | News::Bar | News::Locker(_) | News::Mail(_) | News::MailAdded(_) | News::MailOpen(..) | News::Notes | News::NoteAdded(_) | News::Shelf | News::Added(_) => return,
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
        News::Tabs => format!("window.volantTabs && volantTabs({})", b.settings.top),
        News::Look => format!("window.volantLook && volantLook({})", json::string(b.settings.appearance.as_str())),
        News::Glass => format!("window.volantGlass && volantGlass({}, {}, {})", glass::on(), json::string(&accent()), glass::slider()),
        News::Motion => format!("window.volantMotion && volantMotion({})", b.settings.motion),
        News::Blocker => format!("window.volantBlocker && volantBlocker({})", b.blocking.shield.status_json(&b.settings)),
    };
    notify(b, &js);
}

/// The slider for Liquid Glass has been moved: WebKit's own glass doesn't go by it, so the pages do.
pub fn slid(b: &Browser) {
    notify(b, &format!("window.volantSlider && volantSlider({})", glass::slider()));
}

/// (The style sheet they share is as the Mac likes it.)
pub fn look() -> String {
    include_str!("../../../../assets/pages/glass.css").into()
}
