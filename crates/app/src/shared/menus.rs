//! Volant's own menus: what's in each of them, the same on every system. A menu
//! says what it's about, has what's used most as a row of pictures, and the rest
//! in lines, with what can be set right there set right there. Each system
//! draws them (`os::menu`), with a drop of water behind the line that's pointed at.

use super::logins;
use super::pages::handle;
use super::places::{self, PLACES};
use super::suggest::tab_title;
use super::{import, mail, sleep, spaces};
use crate::os::{actions, blocking, find, help, switcher, system, web, Browser};
use std::rc::Rc;
use volant_core::omnibox;
use volant_core::store::Appearance;
use volant_core::tabs::{SpaceId, TabId, PRIVATE};

pub type Act = Rc<dyn Fn(&mut Browser)>;

/// A picture, by the names GNOME and the Mac have for it.
#[derive(Clone, Copy, PartialEq)]
pub struct Icon(pub &'static str, pub &'static str);

/// Something to press.
pub struct Item {
    pub words: String,
    pub icon: Option<Icon>,
    /// The key that does the same, on this system.
    pub key: &'static str,
    /// Something to say at its end: how many, or where.
    pub note: String,
    /// It's one of a few, or on or off, and whether it is.
    pub ticked: Option<bool>,
    /// It takes something away.
    pub danger: bool,
    pub act: Act,
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
impl Item {
    pub fn new(words: impl Into<String>, icon: Icon, act: impl Fn(&mut Browser) + 'static) -> Self {
        Self { words: words.into(), icon: Some(icon), key: "", note: String::new(), ticked: None, danger: false, act: Rc::new(act) }
    }
    /// The same without a picture, for lists of things that would all have the same one.
    pub fn plain(words: impl Into<String>, act: impl Fn(&mut Browser) + 'static) -> Self {
        Self { icon: None, ..Self::new(words, Icon("", ""), act) }
    }
    pub fn key(self, gnome: &'static str, mac: &'static str) -> Self {
        Self { key: if cfg!(target_os = "macos") { mac } else { gnome }, ..self }
    }
    pub fn note(self, note: impl Into<String>) -> Self {
        Self { note: note.into(), ..self }
    }
    pub fn ticked(self, on: bool) -> Self {
        Self { ticked: Some(on), ..self }
    }
    pub fn danger(self) -> Self {
        Self { danger: true, ..self }
    }
}

type Say = Rc<dyn Fn(&Browser) -> String>;

pub enum Line {
    Do(Item),
    /// The ones used most, beside each other: a picture with a word under it.
    Row(Vec<Item>),
    /// Less and more of something, with how much there is between them. The menu stays.
    Dial { words: String, icon: Icon, now: Say, less: Act, back: Act, more: Act },
    /// One of a few, set right there. The menu stays.
    Pick { words: String, icon: Icon, all: Vec<&'static str>, now: usize, set: Rc<dyn Fn(&mut Browser, usize)> },
    /// On or off, set right there. The menu stays.
    Switch { words: String, icon: Icon, on: bool, set: Rc<dyn Fn(&mut Browser, bool)> },
    /// Lines of their own, which slide in.
    More { words: String, icon: Icon, note: String, lines: Vec<Line> },
}

/// What a menu's about.
#[derive(Default)]
pub struct Head {
    pub title: String,
    pub sub: String,
    /// A site, for its icon.
    pub url: String,
    pub icon: Option<Icon>,
}

#[derive(Default)]
pub struct Menu {
    pub head: Option<Head>,
    /// Lines that belong together.
    pub parts: Vec<Vec<Line>>,
}

fn page(words: &str, icon: Icon, url: &'static str) -> Item {
    Item::new(words, icon, move |b| actions::open_or_switch(b, url))
}

/// "1 tab", "3 tabs".
fn count(n: usize, of: &str) -> String {
    format!("{n} {of}{}", if n == 1 { "" } else { "s" })
}

const SHIELD: Icon = Icon("security-high", "shield.lefthalf.filled");

/// What the address's menu, and the shield's, have for the site in front.
fn block_here(b: &Browser, id: TabId) -> Option<Line> {
    let w = b.webs.get(&id).filter(|_| b.settings.ublock)?;
    let host = web::host(w);
    if host.is_empty() {
        return None;
    }
    let on = blocking::site_on(b, &host);
    Some(Line::Switch { words: "Block Ads Here".into(), icon: SHIELD, on, set: Rc::new(|b, _| blocking::toggle_site(b)) })
}

fn pick_element() -> Line {
    Line::Do(Item::new("Hide Part of the Page…", Icon("color-select", "scope"), |b| blocking::pick_element(b)).key("Ctrl+Alt+B", "⌥⌘B"))
}

fn zoom(b: &Browser) -> Option<Line> {
    b.tabs.active.filter(|id| b.webs.contains_key(id))?;
    Some(Line::Dial {
        words: "Zoom".into(),
        icon: Icon("zoom-in", "plus.magnifyingglass"),
        now: Rc::new(|b| format!("{:.0}%", b.tabs.active.and_then(|id| b.webs.get(&id)).map_or(1.0, web::zoom) * 100.0)),
        less: Rc::new(|b| actions::zoom(b, -1)),
        back: Rc::new(|b| actions::zoom(b, 0)),
        more: Rc::new(|b| actions::zoom(b, 1)),
    })
}

/// The address's: what can be done with the page.
pub fn address(b: &Browser) -> Option<Menu> {
    let t = b.tabs.active_tab()?;
    let (id, url) = (t.id, t.url.clone());
    let head = Head { title: tab_title(t), sub: omnibox::display(&url), url: url.clone(), icon: None };
    let copy = Item::new("Copy", Icon("edit-copy", "doc.on.doc"), move |b| {
        system::copy_text(b, &url);
        crate::os::ui::say(b, "Address copied");
    });
    if !t.url.starts_with("http") {
        return Some(Menu { head: Some(head), parts: vec![vec![Line::Do(Item { words: "Copy Address".into(), ..copy.key("Ctrl+Shift+C", "⇧⌘C") })]] });
    }
    let (marked, reading) = (b.bookmarks.has(&t.url), actions::in_reader(b, id));
    let row = vec![
        Item::new(if marked { "Saved" } else { "Bookmark" }, if marked { Icon("starred", "star.fill") } else { Icon("non-starred", "star") }, import::toggle).ticked(marked),
        copy,
        Item::new("Reader", Icon("view-dual", "book"), actions::toggle_reader).ticked(reading),
        Item::new("Print", Icon("document-print", "printer"), actions::print),
    ];
    let mut look = vec![Line::Do(Item::new("Find on Page…", Icon("edit-find", "magnifyingglass"), find::open).key("Ctrl+F", "⌘F"))];
    look.extend(zoom(b));
    let mut site: Vec<Line> = block_here(b, id).into_iter().collect();
    site.push(pick_element());
    Some(Menu { head: Some(head), parts: vec![vec![Line::Row(row)], look, site] })
}

/// The shield's: what's blocked, and where.
pub fn shield(b: &Browser) -> Menu {
    let here = b.tabs.active_tab().map(|t| t.id);
    let host = b.tabs.active_tab().map(|t| omnibox::host(&t.url).to_string()).unwrap_or_default();
    let on = b.settings.ublock && blocking::site_on(b, &host);
    let head = Head { title: if on { "Blocking Ads and Trackers" } else { "Nothing Is Blocked Here" }.into(), sub: host, url: String::new(), icon: Some(if on { SHIELD } else { Icon("security-low", "shield.slash") }) };
    let mut all: Vec<Line> = here.and_then(|id| block_here(b, id)).into_iter().collect();
    all.push(pick_element());
    Menu { head: Some(head), parts: vec![all, vec![Line::Do(page("Filter Lists and Settings", Icon("applications-system", "gearshape"), "volant://blocker"))]] }
}

/// A tab's.
pub fn tab(b: &Browser, id: TabId) -> Option<Menu> {
    let t = b.tabs.get(id)?;
    let url = t.url.clone();
    let row = vec![
        Item::new(if t.pinned { "Unpin" } else { "Pin" }, Icon("view-pin", if t.pinned { "pin.slash" } else { "pin" }), move |b| actions::toggle_pin(b, id)),
        Item::new("Duplicate", Icon("tab-new", "plus.square.on.square"), move |b| sleep::duplicate(b, id)),
        Item::new("Copy Link", Icon("insert-link", "link"), move |b| {
            system::copy_text(b, &url);
            crate::os::ui::say(b, "Link copied");
        }),
    ];
    let mut some = Vec::new();
    let to: Vec<Line> = spaces::elsewhere(b, id)
        .into_iter()
        .map(|(to, name)| Line::Do(Item::new(name, if to == PRIVATE { HIDDEN } else { SPACE }, move |b| spaces::send(b, id, to))))
        .collect();
    if !to.is_empty() {
        some.push(Line::More { words: "Move To".into(), icon: Icon("go-jump", "arrow.right.square"), note: String::new(), lines: to });
    }
    if b.tabs.active != Some(id) && !t.asleep {
        some.push(Line::Do(Item::new("Put to Sleep", Icon("weather-clear-night", "moon"), move |b| {
            sleep::put(b, id);
            crate::os::ui::update_row(b, id);
        })));
    }
    let others: Vec<TabId> = b.tabs.here().filter(|t| t.id != id && !t.pinned).map(|t| t.id).collect();
    let below: Vec<TabId> = b.tabs.here().skip_while(|t| t.id != id).skip(1).filter(|t| !t.pinned).map(|t| t.id).collect();
    let mut close = vec![Line::Do(Item::new("Close Tab", Icon("window-close", "xmark"), move |b| actions::close_tab(b, id)).key("Ctrl+W", "⌘W"))];
    if !below.is_empty() && below.len() < others.len() {
        let (words, icon) = if b.settings.top { ("Close Tabs to the Right", Icon("go-last", "arrow.right.to.line")) } else { ("Close Tabs Below", Icon("go-bottom", "arrow.down.to.line")) };
        close.push(closes(words, icon, below));
    }
    if !others.is_empty() {
        close.push(closes("Close Other Tabs", Icon("edit-clear-all", "rectangle.stack.badge.minus"), others));
    }
    let head = Head { title: tab_title(t), sub: if t.asleep { format!("{} · asleep", omnibox::display(&t.url)) } else { omnibox::display(&t.url) }, url: t.url.clone(), icon: None };
    Some(Menu { head: Some(head), parts: vec![vec![Line::Row(row)], some, close] })
}

fn closes(words: &str, icon: Icon, all: Vec<TabId>) -> Line {
    let n = all.len();
    Line::Do(Item::new(words, icon, move |b| all.iter().for_each(|id| actions::close_tab(b, *id))).note(n.to_string()))
}

const SPACE: Icon = Icon("view-paged", "square.stack");
const HIDDEN: Icon = Icon("view-conceal", "eye.slash");

/// New Tab's: the other ways to begin.
pub fn new_tab(b: &Browser) -> Menu {
    let mut all = vec![Line::Do(Item::new("New Private Tab", HIDDEN, spaces::private).key("Ctrl+Shift+N", "⇧⌘N"))];
    if spaces::can_add(b) {
        all.push(Line::Do(Item::new("New Space…", SPACE, |b| switcher::name(b, None)).key("", "⌥⌘N")));
    }
    let gone = b.tabs.recently_closed();
    let mut back = Vec::new();
    if !gone.is_empty() {
        back.push(Line::Do(Item::new("Reopen Closed Tab", Icon("edit-undo", "arrow.uturn.backward"), actions::reopen_closed).key("Ctrl+Shift+T", "⇧⌘T")));
        let lines = gone.iter().take(9).map(|(n, t)| {
            let n = *n;
            let words = if t.title.is_empty() { omnibox::display(&t.url) } else { t.title.clone() };
            Line::Do(Item::plain(words, move |b| actions::reopen(b, n)).note(if omnibox::is_internal(&t.url) { "" } else { omnibox::host(&t.url) }))
        });
        back.push(Line::More { words: "Recently Closed".into(), icon: Icon("document-open-recent", "clock.arrow.circlepath"), note: gone.len().min(9).to_string(), lines: lines.collect() });
    }
    Menu { head: None, parts: vec![all, back] }
}

/// Settings': the rest of what's Volant's own.
pub fn settings(b: &Browser) -> Menu {
    let row = vec![
        page("Bookmarks", Icon("user-bookmarks", "bookmark"), "volant://bookmarks"),
        page("History", Icon("document-open-recent", "clock"), "volant://history"),
        page("Passwords", Icon("dialog-password", "key"), "volant://passwords"),
    ];
    let mut own: Vec<Line> = Vec::new();
    for (i, on) in places::shown(b).into_iter().enumerate().filter(|p| !p.1) {
        debug_assert!(!on);
        own.push(Line::Do(page(PLACES[i].name, PLACE_ICONS[i], PLACES[i].url)));
    }
    let looks = [Appearance::System, Appearance::Light, Appearance::Dark];
    let look = Line::Pick {
        words: "Look".into(),
        icon: Icon("display-brightness", "circle.lefthalf.filled"),
        all: vec!["Auto", "Light", "Dark"],
        now: looks.iter().position(|a| *a == b.settings.appearance).unwrap_or(0),
        set: Rc::new(move |b, i| handle(b, None, "set", &format!("appearance={}", looks[i].as_str()))),
    };
    let tabs = Line::Pick {
        words: "Tabs".into(),
        icon: Icon("view-dual", "macwindow"),
        all: vec!["Side", "Top"],
        now: b.settings.top as usize,
        set: Rc::new(|b, i| handle(b, None, "set", ["tabs=side", "tabs=top"][i])),
    };
    let block = Line::Switch { words: "Block Ads and Trackers".into(), icon: SHIELD, on: b.settings.ublock, set: Rc::new(|b, on| handle(b, None, "set", &format!("ublock={}", on as u8))) };
    let rest = vec![
        Line::Do(page("All Settings", Icon("applications-system", "gearshape"), "volant://settings").key("Ctrl+,", "⌘,")),
        Line::Do(Item::new("Keyboard Shortcuts", Icon("input-keyboard", "keyboard"), help::shortcuts).key("Ctrl+?", "")),
        Line::Do(Item::new("About Volant", Icon("help-about", "info.circle"), help::about)),
    ];
    Menu { head: None, parts: vec![vec![Line::Row(row)], own, vec![tabs, look, block], rest] }
}

/// One of the switcher's.
pub fn space(b: &Browser, id: SpaceId) -> Option<Menu> {
    let p = spaces::places(b).into_iter().find(|p| p.id == id)?;
    let n = b.tabs.list.iter().filter(|t| t.space == id).count();
    let head = Head { title: p.name, sub: if n == 0 { "No tabs open".into() } else { count(n, "tab") }, url: String::new(), icon: Some(if id == PRIVATE { HIDDEN } else { SPACE }) };
    let mut parts = Vec::new();
    if id == PRIVATE {
        parts.push(vec![Line::Do(Item::new("New Private Tab", Icon("tab-new", "plus"), spaces::private).key("Ctrl+Shift+N", "⇧⌘N"))]);
        if n > 0 {
            parts.push(vec![Line::Do(Item::new("Close Private Tabs", Icon("window-close", "xmark"), spaces::close_private).note(n.to_string()).danger())]);
        }
    } else {
        parts.push(vec![
            Line::Do(Item::new("New Tab There", Icon("tab-new", "plus"), move |b| {
                spaces::go(b, id);
                actions::new_tab(b);
            })),
            Line::Do(Item::new("Rename…", Icon("document-edit", "pencil"), move |b| switcher::name(b, Some(id)))),
        ]);
        if id != 0 {
            parts.push(vec![Line::Do(Item::new("Delete…", Icon("user-trash", "trash"), move |b| spaces::ask_remove(b, id)).danger())]);
        }
    }
    // (Along the top the switcher has no plus.)
    if b.settings.top && spaces::can_add(b) {
        parts.push(vec![Line::Do(Item::new("New Space…", Icon("list-add", "plus.square.on.square"), |b| switcher::name(b, None)).key("", "⌥⌘N"))]);
    }
    Some(Menu { head: Some(head), parts })
}

const PLACE_ICONS: [Icon; 3] = [Icon("mail-unread", "envelope"), Icon("document-edit", "square.and.pencil"), Icon("system-lock-screen", "lock")];

/// Mail's, Notes' or the Vault's, on its button.
pub fn place(b: &Browser, i: usize) -> Menu {
    let (locked, open) = (b.locker.is_locked(), b.locker.store.is_some());
    let sub = match i {
        _ if locked => "Locked".to_string(),
        0 if b.mail.accounts.is_empty() => "No account yet".into(),
        0 => match mail::unread(b, None) { 0 => "All read".into(), n => format!("{n} unread") },
        1 if open => count(b.notes.all.len(), "note"),
        _ if i == 2 && open => count(b.stash.shelf.items.len(), "file"),
        _ => PLACES[i].url.into(),
    };
    let head = Head { title: PLACES[i].name.into(), sub, url: String::new(), icon: Some(PLACE_ICONS[i]) };
    let mut all = vec![Line::Do(page(&format!("Open {}", PLACES[i].name), Icon("go-next", "arrow.right"), PLACES[i].url))];
    if !locked && open {
        match i {
            0 if !b.mail.accounts.is_empty() => all.push(Line::Do(Item::new("Check for Mail", Icon("view-refresh", "arrow.clockwise"), mail::check))),
            1 => all.push(Line::Do(Item::new("New Note", Icon("list-add", "plus"), |b| {
                actions::open_or_switch(b, PLACES[1].url);
                super::notes::handle(b, "noteAdd", "");
            }))),
            2 => all.push(Line::Do(Item::new("Add Files…", Icon("list-add", "plus"), |b| system::choose_files(b, super::stash::add)))),
            _ => {}
        }
        if b.locker.has_pass() {
            all.push(Line::Do(Item::new("Lock Mail, Notes and Vault", Icon("system-lock-screen", "lock"), super::locker::lock)));
        }
    }
    let out = Line::Do(Item::new("Take Out of the Bar", Icon("list-remove", "minus.circle"), move |b| places::take_out(b, i)));
    Menu { head: Some(head), parts: vec![all, vec![out]] }
}

/// The key's, where there's more than one to choose from.
pub fn key(b: &Browser) -> Menu {
    let host = b.tabs.active_tab().map(|t| omnibox::host(&t.url).to_string()).unwrap_or_default();
    let head = Head { title: "Fill In a Password".into(), sub: host, url: String::new(), icon: Some(Icon("dialog-password", "key")) };
    let all = logins::choices(b).iter().enumerate().map(|(i, l)| Line::Do(Item::new(logins::words(l), Icon("avatar-default", "person"), move |b| logins::fill(b, i)))).collect();
    Menu { head: Some(head), parts: vec![all, vec![Line::Do(page("All Passwords", Icon("view-list", "list.bullet"), "volant://passwords"))]] }
}
