//! The keyboard shortcuts, and About Volant.

use super::{sheet, updater, Browser};
use crate::shared::menus::{Head, Icon, Item, Line, Menu};
use super::actions::open_tab;

type Keys = &'static [(&'static str, &'static str)];

const TABS: Keys = &[
    ("New tab", "⌘T"),
    ("New private tab", "⇧⌘N"),
    ("Close tab", "⌘W"),
    ("Reopen a closed tab", "⇧⌘T"),
    ("Pin or unpin the tab", "⌘D"),
    ("Next tab", "⇧⌘]"),
    ("Previous tab", "⇧⌘["),
    ("A tab by its place", "⌘1…9"),
];
const SPACES: Keys = &[("New space", "⌥⌘N"), ("Next space", "⌃⌘→"), ("Previous space", "⌃⌘←")];
const PAGES: Keys = &[
    ("Edit the address", "⌘L"),
    ("Back", "⌘["),
    ("Forward", "⌘]"),
    ("Reload", "⌘R"),
    ("Reload without the cache", "⌥⌘R"),
    ("Find on the page", "⌘F"),
    ("Show Reader", "⇧⌘R"),
    ("Hide part of the page", "⌥⌘B"),
    ("Copy the address", "⇧⌘C"),
    ("Print", "⌘P"),
];
const SIZE: Keys = &[("Zoom in", "⌘+"), ("Zoom out", "⌘−"), ("Normal size", "⌘0"), ("Full screen", "⌃⌘F")];
const VOLANT: Keys = &[
    ("Show or hide the tabs", "⌘S"),
    ("Tabs at the side or on top", "⌥⌘S"),
    ("Bookmark the page", "⇧⌘D"),
    ("Bookmarks", "⇧⌘O"),
    ("History", "⌘Y"),
    ("New tab page", "⇧⌘H"),
    ("Settings", "⌘,"),
    ("Keyboard shortcuts", "⌘/"),
    ("Quit", "⌘Q"),
];

pub fn shortcuts(b: &mut Browser) {
    let all = [vec![TABS, SPACES], vec![PAGES], vec![VOLANT, SIZE]].map(|c| c.into_iter().map(|p| p.to_vec()).collect::<Vec<_>>());
    sheet::columns(b, "Keyboard Shortcuts", &all, &[vec!["Tabs", "Spaces"], vec!["Pages"], vec!["Volant", "Size"]]);
}

pub fn about(b: &mut Browser) {
    let version = crate::VERSION.to_string() + &crate::COMMIT.map(|c| format!(" ({})", &c[..c.len().min(7)])).unwrap_or_default();
    let head = Head { title: "Volant".into(), sub: format!("Version {version}"), ..Default::default() };
    let to = |words: &str, icon, url: &'static str| Item::new(words, icon, move |b| { open_tab(b, url, true); });
    let row = vec![
        to("Website", Icon("", "globe"), "https://rowanmartian.github.io/volant/"),
        to("Source", Icon("", "chevron.left.forwardslash.chevron.right"), "https://github.com/RowanMartian/volant"),
        to("Report a Bug", Icon("", "ladybug"), "https://github.com/RowanMartian/volant/issues"),
    ];
    let rest = vec![
        Line::Do(Item::new("Check for Updates", Icon("", "arrow.down.circle"), |b| updater::check(b, true))),
        Line::Do(Item::new("Keyboard Shortcuts", Icon("", "keyboard"), shortcuts).key("", "⌘/")),
    ];
    sheet::open_middle(b, Menu { head: Some(head), parts: vec![vec![Line::Row(row)], rest] });
}
