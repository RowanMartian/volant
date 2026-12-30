//! Volant's own pages: what they ask for, and what they're told. How they look
//! is up to the system they're on (`os::pages`): HTML on the Mac, GTK on Linux.
//! Reader is the same page on both.

use super::{favicons, flights, import, locker, logins, mail, notes, spaces, stash, weather};
use crate::os::{actions, blocking, jet, system, theme, ui, Browser};
pub use crate::os::pages::tell;
use canard::logins::Login;
use std::sync::Arc;
use volant_core::imap::Role;
use volant_core::mime::Message;
use volant_core::json::Obj;
use volant_core::tabs::TabId;

const STYLE: &str = include_str!("../../../../assets/pages/style.css");
const SCRIPT: &str = include_str!("../../../../assets/pages/volant.js");
const READER: &str = include_str!("../../../../assets/pages/reader.html");
const ICON: &str = include_str!("../../../../assets/icon.svg");

/// Something an open page may be showing has changed.
pub enum News<'a> {
    /// There's a sharper icon for this site.
    Icon(&'a str),
    /// What pages take together and the most they may (0: no limit), in MB; tabs, and those asleep.
    Memory { used: u64, limit: u64, tabs: usize, asleep: usize },
    Spaces,
    /// Passwords there are, and something to say about them.
    Logins(Vec<&'a Login>, &'a str),
    /// The forecast as it came, or why there's none.
    Weather(Result<&'a str, &'a str>),
    /// What was found when looking for a city.
    Place(&'a str),
    Imported(&'a str),
    /// They changed, or (if it's not empty) this is why not.
    Favorites(&'a str),
    #[cfg(target_os = "macos")]
    Update(&'a str),
    DefaultBrowser(bool),
    Blocker,
    /// The jet, whether things move, or light and dark.
    Motion,
    /// The Mac's own look, or Volant's.
    #[cfg(target_os = "macos")]
    Glass,
    /// Light, dark, or as the system is.
    Look,
    /// What's in the holder with Mail, Notes and the Vault.
    Bar,
    /// The tabs went to the side, or to the top.
    Tabs,
    /// The private folder was opened or locked, or this is what there is to say about it.
    Locker(&'a str),
    /// A folder of mail changed; or (none) the accounts, how they are, or what was found.
    Mail(Option<Role>),
    /// Why an account couldn't be added. Empty: it's being tried. "ok": it's here.
    MailAdded(&'a str),
    /// A message that was asked for.
    MailOpen(mail::Which, Result<Arc<Message>, String>),
    Notes,
    /// This one's new, and is to be shown.
    NoteAdded(u64),
    /// What's in the vault.
    Shelf,
    /// This many files went into it.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    Added(usize),
    /// Something to say for a moment.
    Say(&'a str),
}

/// What Volant's pages in HTML share.
pub fn asset(path: &str) -> Option<(&'static str, String)> {
    Some(match path {
        "app/style.css" => ("text/css", STYLE.to_string() + &crate::os::pages::look()),
        "app/volant.js" => ("text/javascript", SCRIPT.into()),
        #[cfg(target_os = "macos")]
        "app/private.css" => ("text/css", include_str!("../../../../assets/pages/private.css").into()),
        #[cfg(target_os = "macos")]
        "app/water.js" => ("text/javascript", include_str!("../../../../assets/pages/water.js").into()),
        #[cfg(target_os = "macos")]
        "app/looks.js" => ("text/javascript", include_str!("../../../../assets/pages/looks.js").into()),
        "app/private.js" => ("text/javascript", include_str!("../../../../assets/pages/private.js").into()),
        "app/icon.svg" => ("image/svg+xml", ICON.into()),
        _ => return None,
    })
}

/// The address of a page Volant shows in place of `url`: an error, or Reader.
/// WebKit is handed those pages as text, so it can only ask for one by its
/// address later, going back to it: then `real_page` answers.
pub fn stand_in(kind: &str, url: &str) -> String {
    format!("volant://{kind}?{}", volant_core::search::encode_query(url))
}

/// A page that goes straight on to the one that `stand_in` stood in for.
pub fn real_page(url: &str) -> Vec<u8> {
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
                    tell(b, News::Look);
                }
                #[cfg(target_os = "macos")]
                "glass" => {
                    theme::apply_glass(b);
                    tell(b, News::Glass);
                }
                // Switches that change what's compiled.
                "ublock" | "ublock_cosmetic" | "ublock_fonts" | "ublock_pings" => blocking::rebuild(b),
                // These apply from the next page load.
                "ublock_noscript" | "ublock_webrtc" => blocking::push_status(b),
                "canard" => blocking::apply_switches(b),
                "memory_limit" => super::sleep::look(b),
                "sidebar" => ui::layout(b),
                "tabs" => ui::turn(b, b.settings.top),
                "bar_mail" | "bar_notes" | "bar_vault" => ui::update_bar(b),
                "jet" | "flyby" | "motion" => {
                    theme::apply_motion(b);
                    tell(b, News::Motion);
                }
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
                jet::fly(b);
                let url = volant_core::omnibox::resolve(text, &b.settings.engine);
                actions::navigate(b, &url);
            }
        }
        // What's in it so far.
        "typing" => {
            flights::typed(b);
            super::instant::consider(b, value, value)
        }
        "favAdd" => {
            let (url, title) = value.split_once('\t').unwrap_or((value, ""));
            if b.favorites.add(url, title) {
                b.favorites.save(&b.paths.favorites);
                tell(b, News::Favorites(""));
                favicons::ensure(b);
            } else if volant_core::omnibox::as_url(url).is_none() {
                tell(b, News::Favorites("That doesn’t look like a web address."));
            } else if b.favorites.list.len() >= volant_core::store::MAX_FAVORITES {
                tell(b, News::Favorites("That’s the most favourites the page can show."));
            } else {
                tell(b, News::Favorites("That site is already a favourite."));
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
        #[cfg(target_os = "macos")]
        "checkUpdates" => crate::os::updater::check(b, true),
        #[cfg(target_os = "macos")]
        "installUpdate" => crate::os::updater::install(b),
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
        c if c.starts_with("locker") => locker::handle(b, cmd, value),
        c if c.starts_with("mail") => mail::handle(b, cmd, value),
        c if c.starts_with("note") => notes::handle(b, cmd, value),
        c if c.starts_with("vault") => stash::handle(b, cmd, value),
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
