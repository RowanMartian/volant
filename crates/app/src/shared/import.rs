//! Bringing bookmarks and history over from another browser on this computer.
//!
//! Its files are only read, and from a copy: browsers keep history in SQLite
//! databases that they lock while they run. The system's own SQLite reads
//! them. Passwords stay where they are (`logins` takes the file browsers
//! export those to).

use super::pages;
use crate::os::{after, on_main, with, Browser};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use volant_core::bookmarks::{self, Bookmark};
use volant_core::history::Page;
use volant_core::json::{self, Value};

/// More pages than this don't make suggestions any better.
const MOST_PAGES: usize = 20_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Chrome,
    Firefox,
    Safari,
}

/// Someone's things in another browser.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Source {
    name: String,
    kind: Kind,
    dir: PathBuf,
}

/// Where browsers keep people's things, from the home folder.
#[cfg(target_os = "macos")]
const PLACES: &[(&str, Kind, &str)] = &[
    ("Safari", Kind::Safari, "Library/Safari"),
    ("Chrome", Kind::Chrome, "Library/Application Support/Google/Chrome"),
    ("Firefox", Kind::Firefox, "Library/Application Support/Firefox/Profiles"),
    ("Arc", Kind::Chrome, "Library/Application Support/Arc/User Data"),
    ("Brave", Kind::Chrome, "Library/Application Support/BraveSoftware/Brave-Browser"),
    ("Edge", Kind::Chrome, "Library/Application Support/Microsoft Edge"),
    ("Vivaldi", Kind::Chrome, "Library/Application Support/Vivaldi"),
    ("Chromium", Kind::Chrome, "Library/Application Support/Chromium"),
];
#[cfg(not(target_os = "macos"))]
const PLACES: &[(&str, Kind, &str)] = &[
    ("Chrome", Kind::Chrome, ".config/google-chrome"),
    ("Chrome", Kind::Chrome, ".var/app/com.google.Chrome/config/google-chrome"),
    ("Firefox", Kind::Firefox, ".mozilla/firefox"),
    ("Firefox", Kind::Firefox, ".config/mozilla/firefox"),
    ("Firefox", Kind::Firefox, "snap/firefox/common/.mozilla/firefox"),
    ("Firefox", Kind::Firefox, ".var/app/org.mozilla.firefox/.mozilla/firefox"),
    ("Brave", Kind::Chrome, ".config/BraveSoftware/Brave-Browser"),
    ("Brave", Kind::Chrome, ".var/app/com.brave.Browser/config/BraveSoftware/Brave-Browser"),
    ("Edge", Kind::Chrome, ".config/microsoft-edge"),
    ("Vivaldi", Kind::Chrome, ".config/vivaldi"),
    ("Chromium", Kind::Chrome, ".config/chromium"),
    ("Chromium", Kind::Chrome, "snap/chromium/common/chromium"),
    ("Chromium", Kind::Chrome, ".var/app/org.chromium.Chromium/config/chromium"),
];

fn sources(home: &Path) -> Vec<Source> {
    let mut out = Vec::new();
    for (name, kind, place) in PLACES {
        let root = home.join(place);
        if *kind == Kind::Safari {
            if root.exists() {
                out.push(Source { name: name.to_string(), kind: *kind, dir: root });
            }
            continue;
        }
        let holds = |d: &Path| match kind {
            Kind::Firefox => d.join("places.sqlite").exists(),
            _ => d.join("History").exists() || d.join("Bookmarks").exists(),
        };
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root).into_iter().flatten().flatten().map(|e| e.path()).filter(|d| holds(d)).collect();
        dirs.sort();
        // What people called their profiles, where there's more than one.
        let known = std::fs::read_to_string(root.join("Local State")).ok().and_then(|t| json::parse(&t));
        let several = dirs.len() > 1;
        for dir in dirs {
            let id = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let called = known.as_ref().and_then(|k| k.get("profile")?.get("info_cache")?.get(&id)?.str_at("name"));
            let called = called.map(String::from).unwrap_or_else(|| id.split_once('.').map_or(id.as_str(), |p| p.1).to_string());
            out.push(Source { name: if several { format!("{name} ({called})") } else { name.to_string() }, kind: *kind, dir });
        }
    }
    out
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

// ---------------------------------------------------------------- the system's SQLite

type Handle = *mut c_void;

struct Lib {
    open: unsafe extern "C" fn(*const c_char, *mut Handle, c_int, *const c_char) -> c_int,
    prepare: unsafe extern "C" fn(Handle, *const c_char, c_int, *mut Handle, *mut *const c_char) -> c_int,
    step: unsafe extern "C" fn(Handle) -> c_int,
    text: unsafe extern "C" fn(Handle, c_int) -> *const c_char,
    int: unsafe extern "C" fn(Handle, c_int) -> i64,
    finalize: unsafe extern "C" fn(Handle) -> c_int,
    close: unsafe extern "C" fn(Handle) -> c_int,
}

extern "C" {
    fn dlopen(name: *const c_char, how: c_int) -> *mut c_void;
    fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
}

fn sqlite() -> Option<&'static Lib> {
    static LIB: OnceLock<Option<Lib>> = OnceLock::new();
    let load = || unsafe {
        let name = if cfg!(target_os = "macos") { c"/usr/lib/libsqlite3.dylib" } else { c"libsqlite3.so.0" };
        let lib = dlopen(name.as_ptr(), 2);
        let f = |name: &CStr| if lib.is_null() { None } else { Some(dlsym(lib, name.as_ptr())).filter(|p| !p.is_null()) };
        // SAFETY: these are their types in sqlite3.h.
        Some(Lib {
            open: std::mem::transmute::<*mut c_void, _>(f(c"sqlite3_open_v2")?),
            prepare: std::mem::transmute::<*mut c_void, _>(f(c"sqlite3_prepare_v2")?),
            step: std::mem::transmute::<*mut c_void, _>(f(c"sqlite3_step")?),
            text: std::mem::transmute::<*mut c_void, _>(f(c"sqlite3_column_text")?),
            int: std::mem::transmute::<*mut c_void, _>(f(c"sqlite3_column_int64")?),
            finalize: std::mem::transmute::<*mut c_void, _>(f(c"sqlite3_finalize")?),
            close: std::mem::transmute::<*mut c_void, _>(f(c"sqlite3_close")?),
        })
    };
    LIB.get_or_init(load).as_ref()
}

/// A copy of a database to read, gone again when this is dropped.
struct Copy {
    lib: &'static Lib,
    db: Handle,
    dir: PathBuf,
}

struct Row<'a>(&'a Lib, Handle);
impl Row<'_> {
    fn text(&self, i: c_int) -> String {
        // SAFETY: a string that's good until the next step, or null.
        let p = unsafe { (self.0.text)(self.1, i) };
        if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
    }
    fn int(&self, i: c_int) -> u64 {
        unsafe { (self.0.int)(self.1, i) }.max(0) as u64
    }
}

impl Copy {
    /// `scratch`: a folder of ours to copy into.
    fn new(file: &Path, scratch: &Path) -> Result<Self, String> {
        let lib = sqlite().ok_or("SQLite isn’t installed")?;
        let _ = std::fs::remove_dir_all(scratch);
        std::fs::create_dir_all(scratch).map_err(|e| e.to_string())?;
        // From here on, dropping it tidies up.
        let mut copy = Copy { lib, db: std::ptr::null_mut(), dir: scratch.to_path_buf() };
        #[cfg(unix)]
        let _ = std::fs::set_permissions(scratch, std::os::unix::fs::PermissionsExt::from_mode(0o700));
        let to = scratch.join("db");
        std::fs::copy(file, &to).map_err(|e| e.to_string())?;
        // What was written lately may only be in the file beside it.
        for beside in ["-wal", "-journal"] {
            let with = |p: &Path| PathBuf::from(format!("{}{beside}", p.display()));
            let _ = std::fs::copy(with(file), with(&to));
        }
        let path = CString::new(to.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        const READ_WRITE: c_int = 2; // The copy: it may need putting in order first.
        match unsafe { (lib.open)(path.as_ptr(), &mut copy.db, READ_WRITE, std::ptr::null()) } {
            0 => Ok(copy),
            n => Err(format!("SQLite error {n}")),
        }
    }

    fn rows<T>(&self, sql: &str, mut each: impl FnMut(&Row) -> T) -> Result<Vec<T>, String> {
        let sql = CString::new(sql).map_err(|e| e.to_string())?;
        let (mut st, mut out) = (std::ptr::null_mut(), Vec::new());
        unsafe {
            let n = (self.lib.prepare)(self.db, sql.as_ptr(), -1, &mut st, std::ptr::null_mut());
            if n != 0 {
                return Err(format!("SQLite error {n}"));
            }
            while (self.lib.step)(st) == 100 {
                out.push(each(&Row(self.lib, st)));
            }
            (self.lib.finalize)(st);
        }
        Ok(out)
    }

    /// Pages: address, title, visits, and when last, in seconds.
    fn pages(&self, sql: &str) -> Result<Vec<Page>, String> {
        self.rows(&format!("{sql} ORDER BY 4 DESC LIMIT {MOST_PAGES}"), |r| Page { url: r.text(0), title: r.text(1), visits: r.int(2) as u32, last: r.int(3) })
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        unsafe { (self.lib.close)(self.db) };
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

// ---------------------------------------------------------------- reading each kind

type Things = (Vec<Bookmark>, Vec<Page>);

fn read(s: &Source, scratch: &Path) -> Result<Things, String> {
    match s.kind {
        Kind::Chrome => {
            let marks = std::fs::read_to_string(s.dir.join("Bookmarks")).ok().and_then(|t| json::parse(&t)).map(|v: Value| bookmarks::from_chrome(&v)).unwrap_or_default();
            let file = s.dir.join("History");
            // Its clock counts microseconds since 1601.
            let pages = match file.exists() {
                true => Copy::new(&file, scratch)?.pages("SELECT url, title, visit_count, last_visit_time / 1000000 - 11644473600 FROM urls WHERE hidden = 0")?,
                false => Vec::new(),
            };
            Ok((marks, pages))
        }
        Kind::Firefox => {
            let db = Copy::new(&s.dir.join("places.sqlite"), scratch)?;
            let marks = db.rows(
                "SELECT p.url, b.title, CASE WHEN f.guid LIKE '%\\_\\_\\_\\_' ESCAPE '\\' THEN '' ELSE f.title END \
                 FROM moz_bookmarks b JOIN moz_places p ON p.id = b.fk LEFT JOIN moz_bookmarks f ON f.id = b.parent \
                 LEFT JOIN moz_bookmarks g ON g.id = f.parent WHERE b.type = 1 AND g.guid IS NOT 'tags________' ORDER BY b.id",
                |r| Bookmark { url: r.text(0), title: r.text(1), folder: r.text(2) },
            )?;
            Ok((marks, db.pages("SELECT url, title, visit_count, last_visit_date / 1000000 FROM moz_places WHERE hidden = 0 AND last_visit_date > 0")?))
        }
        Kind::Safari => {
            // macOS lets no other app at these unless the person has said so.
            let file = s.dir.join("History.db");
            if std::fs::File::open(&file).is_err() {
                return Err("macOS keeps Safari’s files to itself. In Safari, choose File › Export › Bookmarks and import that file below. For its history too, let Volant in under System Settings › Privacy & Security › Full Disk Access, then try again.".into());
            }
            let marks = std::process::Command::new("/usr/bin/plutil").args(["-convert", "xml1", "-o", "-"]).arg(s.dir.join("Bookmarks.plist")).output();
            let marks = marks.map(|o| bookmarks::from_safari(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default();
            // Its clock starts in 2001.
            let pages = Copy::new(&file, scratch)?.pages(
                "SELECT i.url, v.title, i.visit_count, CAST(MAX(v.visit_time) AS INTEGER) + 978307200 FROM history_items i JOIN history_visits v ON v.history_item = i.id GROUP BY i.id",
            )?;
            Ok((marks, pages))
        }
    }
}

// ---------------------------------------------------------------- the pages

/// What there is to bring over, for the Import page.
pub fn json() -> String {
    json::array(sources(&home()).iter().map(|s| json::string(&s.name)))
}

pub fn bookmarks_json(b: &Browser) -> String {
    json::array(b.bookmarks.list.iter().map(|m| json::array([json::string(&m.url), json::string(&m.title), json::string(&m.folder)])))
}

fn tell(b: &Browser, note: &str) {
    pages::notify(b, &format!("window.volantImported && volantImported({})", json::string(note)));
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// A message from the Import or Bookmarks page.
pub fn handle(b: &mut Browser, cmd: &str, value: &str) {
    match cmd {
        "importFrom" => {
            let Some(s) = sources(&home()).into_iter().find(|s| s.name == value) else { return };
            let scratch = b.paths.data.join("importing");
            std::thread::spawn(move || {
                let got = read(&s, &scratch);
                on_main(move || with(move |b| take(b, &s.name, got)));
            });
        }
        "importFile" => {
            let marks = bookmarks::from_html(value);
            let note = if marks.is_empty() { "There are no bookmarks in that file.".into() } else { format!("{} added.", count(b.bookmarks.add(marks), "bookmark")) };
            b.bookmarks.save(&b.paths.bookmarks);
            tell(b, &note);
        }
        "bookmarkRemove" => {
            b.bookmarks.remove(value);
            b.bookmarks.save(&b.paths.bookmarks);
        }
        _ => {}
    }
}

fn take(b: &mut Browser, name: &str, got: Result<Things, String>) {
    match got {
        Ok((marks, pages)) => {
            let (m, p) = (b.bookmarks.add(marks), b.history.import(pages));
            b.bookmarks.save(&b.paths.bookmarks);
            tell(b, &format!("Brought over {} and {} from {name}.", count(m, "bookmark"), count(p, "page")));
        }
        Err(e) => tell(b, &e),
    }
}

/// Bookmarks the page in front, or takes its bookmark away. The address pill
/// says which for a moment.
pub fn toggle(b: &mut Browser) {
    let Some((url, title)) = b.tabs.active_tab().filter(|t| t.url.starts_with("http")).map(|t| (t.url.clone(), t.title.clone())) else { return };
    let says = if b.bookmarks.has(&url) {
        b.bookmarks.remove(&url);
        "Bookmark removed"
    } else {
        b.bookmarks.add([Bookmark { url, title, folder: String::new() }]);
        "Bookmarked"
    };
    b.bookmarks.save(&b.paths.bookmarks);
    b.says = Some(says);
    crate::os::ui::update_chrome(b);
    after(1.4, || {
        with(|b| {
            b.says = None;
            crate::os::ui::update_chrome(b);
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(db: &Path, sql: &str) {
        let lib = sqlite().unwrap();
        let path = CString::new(db.to_string_lossy().as_bytes()).unwrap();
        let mut h = std::ptr::null_mut();
        assert_eq!(unsafe { (lib.open)(path.as_ptr(), &mut h, 6, std::ptr::null()) }, 0);
        let c = Copy { lib, db: h, dir: PathBuf::from("/nonexistent") };
        for s in sql.split(';').filter(|s| !s.trim().is_empty()) {
            c.rows(s, |_| ()).unwrap();
        }
    }

    #[test]
    fn brings_things_over() {
        let home = std::env::temp_dir().join(format!("volant-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let place = |name: &str| home.join(PLACES.iter().find(|p| p.0 == name).unwrap().2);
        let chrome = place("Chrome");
        for p in ["Default", "Profile 1"] {
            std::fs::create_dir_all(chrome.join(p)).unwrap();
        }
        std::fs::write(chrome.join("Local State"), r#"{"profile":{"info_cache":{"Default":{"name":"Me"},"Profile 1":{"name":"Work"}}}}"#).unwrap();
        std::fs::write(chrome.join("Profile 1/Bookmarks"), r#"{"roots":{"other":{"children":[{"name":"One","url":"https://one.example/"}]}}}"#).unwrap();
        run(
            &chrome.join("Default/History"),
            "CREATE TABLE urls (id INTEGER PRIMARY KEY, url TEXT, title TEXT, visit_count INTEGER, last_visit_time INTEGER, hidden INTEGER);
             INSERT INTO urls VALUES (1, 'https://a.example/', 'A', 7, 13400000000000000, 0), (2, 'https://b.example/', NULL, 1, 13400000001000000, 0), (3, 'https://c.example/', 'C', 1, 1, 1)",
        );
        let firefox = place("Firefox").join("abc.default-release");
        std::fs::create_dir_all(&firefox).unwrap();
        run(
            &firefox.join("places.sqlite"),
            "CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url TEXT, title TEXT, visit_count INTEGER, hidden INTEGER, last_visit_date INTEGER);
             CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER, parent INTEGER, title TEXT, guid TEXT);
             INSERT INTO moz_places VALUES (1, 'https://f.example/', 'F', 3, 0, 1700000000000000), (2, 'https://g.example/', 'G', 0, 0, NULL);
             INSERT INTO moz_bookmarks VALUES (1, 2, NULL, 0, '', 'root________'), (2, 2, NULL, 1, 'menu', 'menu________'), (4, 2, NULL, 1, 'tags', 'tags________'),
             (5, 2, NULL, 4, 'red', 'aaaaaaaaaaaa'), (6, 2, NULL, 2, 'Work', 'bbbbbbbbbbbb'), (7, 1, 1, 2, 'F page', 'cccccccccccc'), (8, 1, 2, 6, 'G page', 'dddddddddddd'), (9, 1, 1, 5, NULL, 'eeeeeeeeeeee')",
        );
        let found = sources(&home);
        assert_eq!(found.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Chrome (Me)", "Chrome (Work)", "Firefox"]);
        let scratch = home.join("scratch");
        let (marks, pages) = read(&found[0], &scratch).unwrap();
        assert!(marks.is_empty() && !scratch.exists());
        assert_eq!(pages.iter().map(|p| (p.url.as_str(), p.title.as_str(), p.visits, p.last)).collect::<Vec<_>>(), [("https://b.example/", "", 1, 1755526401), ("https://a.example/", "A", 7, 1755526400)]);
        let (marks, pages) = read(&found[1], &scratch).unwrap();
        assert!(marks.len() == 1 && pages.is_empty());
        let (marks, pages) = read(&found[2], &scratch).unwrap();
        let marks: Vec<_> = marks.iter().map(|m| format!("{}|{}|{}", m.url, m.title, m.folder)).collect();
        assert_eq!(marks, ["https://f.example/|F page|", "https://g.example/|G page|Work"]);
        assert!(pages.len() == 1 && pages[0].last == 1700000000);
        std::fs::write(chrome.join("Default/History"), "not a database, and long enough to look like one").unwrap();
        assert!(read(&found[0], &scratch).is_err() && !scratch.exists());
        let _ = std::fs::remove_dir_all(&home);
    }
}
