//! Settings and the saved session, as small human-readable text files.

use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    System,
    Light,
    Dark,
}

impl Appearance {
    pub fn as_str(self) -> &'static str {
        match self {
            Appearance::System => "system",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }
    pub fn parse(s: &str) -> Self {
        match s {
            "light" => Appearance::Light,
            "dark" => Appearance::Dark,
            _ => Appearance::System,
        }
    }
}

/// `Settings::memory_limit`: a share of what the computer has.
pub const AUTO: u32 = u32::MAX;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub engine: String,
    /// Block ads and trackers (powered by uBlock).
    pub ublock: bool,
    /// The uBlock Origin filter lists that are on, by list id.
    pub ublock_lists: Vec<String>,
    /// uBlock Origin's switches: cosmetic filtering, remote fonts, JavaScript,
    /// hyperlink auditing (pings), WebRTC local IP leaks.
    pub ublock_cosmetic: bool,
    pub ublock_fonts: bool,
    pub ublock_noscript: bool,
    pub ublock_pings: bool,
    pub ublock_webrtc: bool,
    pub appearance: Appearance,
    pub onboarded: bool,
    pub restore_session: bool,
    /// Whether the tabs (and what's with them) show at all.
    pub sidebar: bool,
    /// They're along the top, and not at the side.
    pub top: bool,
    /// Background tabs untouched for this long are put to sleep to free memory. 0 = never.
    pub suspend_minutes: u32,
    /// The most memory pages may take together, in MB, before Canard puts tabs
    /// to sleep. 0 = no limit.
    pub memory_limit: u32,
    /// Whether Canard loads a page you're nearly sure to open while you type.
    pub instant: bool,
    /// Whether players, maps and posts from other sites wait to be pressed.
    pub embeds: bool,
    /// Whether addresses lose the parts that track who followed them.
    pub clean_links: bool,
    /// Whether to offer to save passwords, and where not to.
    pub passwords: bool,
    pub passwords_never: Vec<String>,
    /// When the strict lists were last downloaded.
    pub lists_updated: u64,
    /// The weather widget on the new tab page, and where it's for.
    pub weather: bool,
    pub weather_place: String,
    pub weather_at: Option<(f64, f64)>,
    /// "c" or "f".
    pub weather_unit: String,
    /// Reader text size in points, and "serif" or "sans".
    pub reader_size: u32,
    pub reader_font: String,
    /// Canard's speed-ups for the system's engine (the `canard` crate).
    pub canard: bool,
    /// Whether the jet flies past the new tab page now and then, and by when you search.
    pub jet: bool,
    pub flyby: bool,
    /// Whether things in the window move into place, or are just there.
    pub motion: bool,
    /// The Mac's own look instead of Volant's: glass, blur, rounder corners and Apple's springs.
    /// (Only the Mac app has it.)
    pub glass: bool,
    /// Which of Volant's own places are in the holder at the bottom.
    pub bar_mail: bool,
    pub bar_notes: bool,
    pub bar_vault: bool,
    /// The private folder locks when it hasn't been used for this long, if it
    /// has a pass. 0 = when Volant ends.
    pub lock_minutes: u32,
    /// Setting a pass for the private folder was suggested.
    pub pass_offered: bool,
    /// Whether mail loads its pictures from elsewhere without being asked to.
    pub mail_pictures: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            engine: crate::search::DEFAULT_ENGINE.into(),
            ublock: true,
            ublock_lists: crate::ublock::default_lists(),
            ublock_cosmetic: true,
            ublock_fonts: false,
            ublock_noscript: false,
            ublock_pings: true,
            ublock_webrtc: false,
            appearance: Appearance::System,
            onboarded: false,
            restore_session: true,
            sidebar: true,
            top: false,
            suspend_minutes: 20,
            memory_limit: AUTO,
            instant: true,
            embeds: true,
            clean_links: true,
            passwords: true,
            passwords_never: Vec::new(),
            lists_updated: 0,
            weather: false,
            weather_place: String::new(),
            weather_at: None,
            weather_unit: "c".into(),
            reader_size: 20,
            reader_font: "serif".into(),
            canard: true,
            jet: true,
            flyby: true,
            motion: true,
            glass: false,
            bar_mail: true,
            bar_notes: true,
            bar_vault: true,
            lock_minutes: 10,
            pass_offered: false,
            mail_pictures: false,
        }
    }
}

fn kv(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim(), v.trim()))
}

/// Writes through a temporary file so a crash never leaves a half-written file.
pub fn write_atomic(path: &Path, data: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}

impl Settings {
    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for (k, v) in kv(text) {
            match k {
                "engine" => s.engine = v.to_string(),
                // Volant before uBlock: "off" / "standard" / "strict".
                "blocking" => s.ublock = v != "off",
                "ublock" => s.ublock = v == "1",
                "ublock_lists" => s.ublock_lists = v.split(',').map(str::trim).filter(|x| crate::ublock::valid_list_id(x)).map(String::from).collect(),
                "ublock_cosmetic" => s.ublock_cosmetic = v == "1",
                "ublock_fonts" => s.ublock_fonts = v == "1",
                "ublock_noscript" => s.ublock_noscript = v == "1",
                "ublock_pings" => s.ublock_pings = v == "1",
                "ublock_webrtc" => s.ublock_webrtc = v == "1",
                "appearance" => s.appearance = Appearance::parse(v),
                "onboarded" => s.onboarded = v == "1",
                "restore_session" => s.restore_session = v == "1",
                "sidebar" => s.sidebar = v == "1",
                "tabs" => s.top = v == "top",
                "suspend_minutes" => s.suspend_minutes = v.parse().unwrap_or(s.suspend_minutes),
                "memory_limit" => s.memory_limit = if v == "auto" { AUTO } else { v.parse().unwrap_or(s.memory_limit) },
                "instant" => s.instant = v == "1",
                "embeds" => s.embeds = v == "1",
                "clean_links" => s.clean_links = v == "1",
                "passwords" => s.passwords = v == "1",
                "passwords_never" => s.passwords_never = v.split(',').filter(|x| !x.is_empty()).map(String::from).collect(),
                "lists_updated" => s.lists_updated = v.parse().unwrap_or(0),
                "reader_size" => s.reader_size = v.parse::<u32>().map(|n| n.clamp(14, 30)).unwrap_or(s.reader_size),
                "canard" => s.canard = v == "1",
                "jet" => s.jet = v == "1",
                "flyby" => s.flyby = v == "1",
                "motion" => s.motion = v == "1",
                "glass" => s.glass = v == "1",
                "bar_mail" => s.bar_mail = v == "1",
                "bar_notes" => s.bar_notes = v == "1",
                "bar_vault" => s.bar_vault = v == "1",
                "lock_minutes" => s.lock_minutes = v.parse().unwrap_or(s.lock_minutes),
                "pass_offered" => s.pass_offered = v == "1",
                "mail_pictures" => s.mail_pictures = v == "1",
                "reader_font" => s.reader_font = if v == "sans" { "sans".into() } else { "serif".into() },
                "weather" => s.weather = v == "1",
                "weather_place" => s.weather_place = v.to_string(),
                "weather_at" => {
                    s.weather_at = v.split_once(',').and_then(|(a, b)| Some((a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?))).filter(|(a, b)| a.abs() <= 90.0 && b.abs() <= 180.0)
                }
                "weather_unit" => s.weather_unit = if v == "f" { "f".into() } else { "c".into() },
                _ => {}
            }
        }
        s
    }

    pub fn serialize(&self) -> String {
        let b = |x: bool| if x { "1" } else { "0" };
        format!(
            "engine={}\nublock={}\nublock_lists={}\nublock_cosmetic={}\nublock_fonts={}\nublock_noscript={}\nublock_pings={}\nublock_webrtc={}\nappearance={}\nonboarded={}\nrestore_session={}\nsidebar={}\ntabs={}\nsuspend_minutes={}\nmemory_limit={}\ninstant={}\nembeds={}\nclean_links={}\npasswords={}\npasswords_never={}\nlists_updated={}\nreader_size={}\nreader_font={}\ncanard={}\njet={}\nflyby={}\nmotion={}\nglass={}\nbar_mail={}\nbar_notes={}\nbar_vault={}\nlock_minutes={}\npass_offered={}\nmail_pictures={}\nweather={}\nweather_place={}\nweather_at={}\nweather_unit={}\n",
            self.engine,
            b(self.ublock),
            self.ublock_lists.join(","),
            b(self.ublock_cosmetic),
            b(self.ublock_fonts),
            b(self.ublock_noscript),
            b(self.ublock_pings),
            b(self.ublock_webrtc),
            self.appearance.as_str(),
            b(self.onboarded),
            b(self.restore_session),
            b(self.sidebar),
            if self.top { "top" } else { "side" },
            self.suspend_minutes,
            if self.memory_limit == AUTO { "auto".into() } else { self.memory_limit.to_string() },
            b(self.instant),
            b(self.embeds),
            b(self.clean_links),
            b(self.passwords),
            self.passwords_never.join(","),
            self.lists_updated,
            self.reader_size,
            self.reader_font,
            b(self.canard),
            b(self.jet),
            b(self.flyby),
            b(self.motion),
            b(self.glass),
            b(self.bar_mail),
            b(self.bar_notes),
            b(self.bar_vault),
            self.lock_minutes,
            b(self.pass_offered),
            b(self.mail_pictures),
            b(self.weather),
            self.weather_place,
            self.weather_at.map(|(a, o)| format!("{a},{o}")).unwrap_or_default(),
            self.weather_unit
        )
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        let _ = write_atomic(path, &self.serialize());
    }

    /// Applies one `key=value` change coming from the Settings page. Returns false for unknown keys.
    pub fn set(&mut self, key: &str, value: &str) -> bool {
        let before = self.clone();
        *self = Self::parse(&format!("{}{key}={value}\n", self.serialize()));
        *self != before
            || key.starts_with("ublock")
            || matches!(key, "engine" | "blocking" | "appearance" | "onboarded" | "restore_session" | "sidebar" | "tabs" | "suspend_minutes" | "memory_limit" | "instant" | "passwords" | "embeds" | "clean_links" | "reader_size" | "reader_font" | "canard" | "jet" | "flyby" | "motion" | "glass" | "bar_mail" | "bar_notes" | "bar_vault" | "lock_minutes" | "pass_offered" | "mail_pictures" | "weather" | "weather_place" | "weather_at" | "weather_unit")
    }
}

/// A site pinned to the new tab page.
#[derive(Clone, Debug, PartialEq)]
pub struct Favorite {
    pub url: String,
    pub title: String,
}

/// The new tab page's favourite sites, in the order you arranged them.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Favorites {
    pub list: Vec<Favorite>,
}

pub const MAX_FAVORITES: usize = 24;

impl Favorites {
    pub fn parse(text: &str) -> Self {
        let list = text
            .lines()
            .filter_map(|l| l.split_once('\t').map(|(u, t)| (u, t)).or(Some((l, ""))))
            .filter(|(u, _)| u.starts_with("http://") || u.starts_with("https://"))
            .take(MAX_FAVORITES)
            .map(|(u, t)| Favorite { url: u.to_string(), title: t.to_string() })
            .collect();
        Self { list }
    }

    pub fn serialize(&self) -> String {
        self.list.iter().map(|f| format!("{}\t{}\n", clean(&f.url), clean(&f.title))).collect()
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        let _ = write_atomic(path, &self.serialize());
    }

    /// Adds a site (typed as `example.com` or a full address). Returns false if it isn't one, it's there already, or the list is full.
    pub fn add(&mut self, typed: &str, title: &str) -> bool {
        let Some(url) = crate::omnibox::as_url(typed).filter(|u| u.starts_with("http")) else { return false };
        let key = |u: &str| u.trim_end_matches('/').to_ascii_lowercase();
        if self.list.len() >= MAX_FAVORITES || self.list.iter().any(|f| key(&f.url) == key(&url)) {
            return false;
        }
        let title = clean(title.trim());
        let title = if title.is_empty() { crate::omnibox::host(&url).to_string() } else { title };
        self.list.push(Favorite { url, title });
        true
    }

    pub fn remove(&mut self, url: &str) {
        self.list.retain(|f| f.url != url);
    }

    /// Moves the favourite at `from` to position `to`.
    pub fn reorder(&mut self, from: usize, to: usize) {
        if from < self.list.len() {
            let f = self.list.remove(from);
            self.list.insert(to.min(self.list.len()), f);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
    pub pinned: bool,
    pub space: u32,
}

/// A set of tabs with sign-ins and site data of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Space {
    pub id: u32,
    pub name: String,
}

/// The spaces there are. The first is always there, with the number 0.
#[derive(Clone, Debug, PartialEq)]
pub struct Spaces {
    pub list: Vec<Space>,
    /// Removed ones whose data may still be there.
    pub gone: Vec<u32>,
}

pub const MAX_SPACES: usize = 8;

impl Default for Spaces {
    fn default() -> Self {
        Self { list: vec![Space { id: 0, name: "Personal".into() }], gone: Vec::new() }
    }
}

impl Spaces {
    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for (id, name) in text.lines().filter_map(|l| l.split_once('\t')) {
            let Ok(id) = id.parse::<u32>() else { continue };
            if id == 0 {
                s.rename(0, name);
            } else if name.is_empty() {
                s.gone.push(id);
            } else if id != u32::MAX && s.get(id).is_none() && s.list.len() < MAX_SPACES {
                s.list.push(Space { id, name: clean(name) });
            }
        }
        s
    }

    pub fn serialize(&self) -> String {
        let list = self.list.iter().map(|s| format!("{}\t{}\n", s.id, clean(&s.name)));
        list.chain(self.gone.iter().map(|id| format!("{id}\t\n"))).collect()
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        let _ = write_atomic(path, &self.serialize());
    }

    pub fn get(&self, id: u32) -> Option<&Space> {
        self.list.iter().find(|s| s.id == id)
    }

    /// Makes a space. Its number is the time, so one that was deleted never comes back.
    pub fn add(&mut self, name: &str, now: u64) -> Option<u32> {
        let name = clean(name.trim());
        if name.is_empty() || self.list.len() >= MAX_SPACES {
            return None;
        }
        let mut id = (now as u32).clamp(1, u32::MAX - 100);
        while self.get(id).is_some() || self.gone.contains(&id) {
            id += 1;
        }
        self.list.push(Space { id, name });
        Some(id)
    }

    pub fn rename(&mut self, id: u32, name: &str) {
        let name = clean(name.trim());
        if let Some(s) = self.list.iter_mut().find(|s| s.id == id).filter(|_| !name.is_empty()) {
            s.name = name;
        }
    }

    /// Whether it was there (and wasn't the first).
    pub fn remove(&mut self, id: u32) -> bool {
        let n = self.list.len();
        self.list.retain(|s| s.id == 0 || s.id != id);
        let removed = self.list.len() < n;
        if removed {
            self.gone.push(id);
        }
        removed
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Session {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
}

pub(crate) fn clean(s: &str) -> String {
    s.chars().map(|c| if c == '\t' || c == '\n' || c == '\r' { ' ' } else { c }).collect()
}

impl Session {
    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            let mut f = line.split('\t');
            match f.next() {
                Some("tab") => {
                    let pinned = f.next() == Some("1");
                    let url = f.next().unwrap_or("").to_string();
                    let title = f.next().unwrap_or("").to_string();
                    let space = f.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                    if !url.is_empty() {
                        s.tabs.push(SavedTab { url, title, pinned, space });
                    }
                }
                Some("active") => s.active = f.next().and_then(|v| v.parse().ok()).unwrap_or(0),
                _ => {}
            }
        }
        if s.active >= s.tabs.len() {
            s.active = 0;
        }
        s
    }

    pub fn serialize(&self) -> String {
        let mut o = String::new();
        for t in &self.tabs {
            o.push_str(&format!("tab\t{}\t{}\t{}\t{}\n", if t.pinned { 1 } else { 0 }, clean(&t.url), clean(&t.title), t.space));
        }
        o.push_str(&format!("active\t{}\n", self.active));
        o
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        let _ = write_atomic(path, &self.serialize());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_round_trip() {
        let mut s = Settings::default();
        assert!(s.set("engine", "kagi"));
        assert!(s.set("ublock", "0"));
        assert!(s.set("ublock_lists", "easylist,not a list!,easyprivacy"));
        assert!(s.set("onboarded", "1"));
        let t = Settings::parse(&s.serialize());
        assert_eq!(t, s);
        assert_eq!(t.engine, "kagi");
        assert!(!t.ublock);
        assert_eq!(t.ublock_lists, ["easylist", "easyprivacy"]);
        assert!(Settings::parse("blocking=off\n").ublock == false && Settings::parse("blocking=strict\n").ublock, "old settings carry over");
        assert_eq!(Settings::parse("").ublock_lists, crate::ublock::default_lists());
        assert!(s.set("weather_at", "43.65,-79.38"));
        assert!(s.set("weather_place", "Toronto, Ontario"));
        let t = Settings::parse(&s.serialize());
        assert_eq!((t.weather_at, t.weather_place.as_str()), (Some((43.65, -79.38)), "Toronto, Ontario"));
        s.set("weather_at", "999,1");
        assert_eq!(s.weather_at, None, "out-of-range coordinates are dropped");
        assert!(!s.set("nonsense", "1"));
    }
    #[test]
    fn favorites() {
        let mut f = Favorites::default();
        assert!(f.add("github.com", ""));
        assert!(f.add("https://news.ycombinator.com/", "HN"));
        assert!(!f.add("github.com/", ""), "no duplicates");
        assert!(!f.add("not a site", ""));
        assert_eq!(f.list[0].title, "github.com");
        f.reorder(1, 0);
        assert_eq!(f.list[0].title, "HN");
        let g = Favorites::parse(&f.serialize());
        assert_eq!(g, f);
        f.remove("https://github.com");
        assert_eq!(f.list.len(), 1);
    }

    #[test]
    fn session_round_trip() {
        let s = Session {
            tabs: vec![
                SavedTab { url: "https://a.com/".into(), title: "A\tB".into(), pinned: true, space: 0 },
                SavedTab { url: "https://b.com/".into(), title: "".into(), pinned: false, space: 5 },
            ],
            active: 1,
        };
        let t = Session::parse(&s.serialize());
        assert_eq!(t.tabs.len(), 2);
        assert_eq!(t.tabs[0].title, "A B");
        assert!(t.tabs[0].pinned);
        assert_eq!((t.active, t.tabs[1].space), (1, 5));
        // Written before there were spaces.
        assert_eq!(Session::parse("tab\t0\thttps://a.com/\tA\nactive\t0\n").tabs[0].space, 0);
    }

    #[test]
    fn spaces_round_trip() {
        let mut s = Spaces::default();
        let work = s.add(" Work\t", 1000).unwrap();
        let other = s.add("Other", 1000).unwrap();
        assert!(work != other && s.add("  ", 1).is_none());
        s.rename(0, "Home");
        s.rename(work, "");
        assert!(s.remove(other) && !s.remove(0) && !s.remove(5));
        let t = Spaces::parse(&s.serialize());
        assert_eq!(t, s);
        assert_eq!(t.list.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Home", "Work"]);
        assert_eq!(t.gone, [other]);
        assert_eq!(Spaces::parse("nonsense"), Spaces::default());
    }
}
