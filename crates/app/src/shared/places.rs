//! Volant's own places: Mail, Notes and the Vault. Each has an address and,
//! unless it's been taken out, a button in the holder beside Settings.

use super::mail;
use super::pages::{self, News};
use crate::os::{ui, Browser};
use volant_core::store::Settings;

pub struct Place {
    pub name: &'static str,
    pub url: &'static str,
}

pub const PLACES: [Place; 3] = [
    Place { name: "Mail", url: "volant://mail" },
    Place { name: "Notes", url: "volant://notes" },
    Place { name: "Vault", url: "volant://vault" },
];

fn setting(s: &Settings, i: usize) -> bool {
    [s.bar_mail, s.bar_notes, s.bar_vault][i]
}

/// Which of them are in the holder.
pub fn shown(b: &Browser) -> [bool; 3] {
    [0, 1, 2].map(|i| setting(&b.settings, i))
}

/// Which one an address is of.
pub fn at(url: &str) -> Option<usize> {
    let path = url.split(['?', '#']).next()?.trim_end_matches('/');
    PLACES.iter().position(|p| path == p.url)
}

/// The one that's in front.
pub fn front(b: &Browser) -> Option<usize> {
    at(&b.tabs.active_tab()?.url)
}

/// Whether there's mail nobody has read.
pub fn has_news(b: &Browser, i: usize) -> bool {
    i == 0 && !b.locker.is_locked() && mail::unread(b, None) > 0
}

/// What a button says when it's pointed at.
pub fn tip(b: &Browser, i: usize) -> String {
    match mail::unread(b, None) {
        n if i == 0 && n > 0 => format!("Mail ({n} unread)"),
        _ => PLACES[i].name.into(),
    }
}

/// Takes one out of the holder. It's still there at its address.
pub fn take_out(b: &mut Browser, i: usize) {
    let s = &mut b.settings;
    *[&mut s.bar_mail, &mut s.bar_notes, &mut s.bar_vault][i] = false;
    b.settings.save(&b.paths.settings);
    ui::update_bar(b);
    let said = format!("{} is still at {}. Settings puts it back.", PLACES[i].name, PLACES[i].url);
    pages::tell(b, News::Bar);
    ui::notice(b, &said);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!((at("volant://notes"), at("volant://vault/#photos"), at("volant://mail?x")), (Some(1), Some(2), Some(0)));
        assert_eq!((at("volant://settings"), at("https://vault/")), (None, None));
    }
}
