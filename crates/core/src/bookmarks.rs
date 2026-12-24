//! Bookmarks: one line each in a text file, all in memory. Also reads the
//! ones other browsers keep or export.

use crate::json::Value;
use crate::store::{clean, write_atomic};
use crate::{fuzzy, html, omnibox};
use std::collections::HashSet;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
    /// The folder it's in ("" for none). Folders in folders are `Outer / Inner`.
    pub folder: String,
}

#[derive(Default)]
pub struct Bookmarks {
    pub list: Vec<Bookmark>,
}

/// Addresses that differ only in this are the same bookmark.
fn key(url: &str) -> &str {
    url.trim_end_matches('/')
}

fn web(url: &str) -> bool {
    (url.starts_with("http://") || url.starts_with("https://")) && url.len() < 4096
}

impl Bookmarks {
    pub fn parse(text: &str) -> Self {
        let list = text.lines().filter_map(|l| {
            let mut f = l.split('\t');
            let url = f.next().filter(|u| web(u))?;
            Some(Bookmark { url: url.into(), title: f.next().unwrap_or("").into(), folder: f.next().unwrap_or("").into() })
        });
        Self { list: list.collect() }
    }

    pub fn serialize(&self) -> String {
        self.list.iter().map(|b| format!("{}\t{}\t{}\n", b.url, b.title, b.folder)).collect()
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        let _ = write_atomic(path, &self.serialize());
    }

    pub fn has(&self, url: &str) -> bool {
        self.list.iter().any(|b| key(&b.url) == key(url))
    }

    pub fn remove(&mut self, url: &str) {
        self.list.retain(|b| key(&b.url) != key(url));
    }

    /// Adds the ones that aren't there yet, and says how many that was.
    pub fn add(&mut self, more: impl IntoIterator<Item = Bookmark>) -> usize {
        let mut had: HashSet<String> = self.list.iter().map(|b| key(&b.url).to_string()).collect();
        let before = self.list.len();
        for b in more {
            let url = clean(b.url.trim());
            if web(&url) && had.insert(key(&url).to_string()) {
                let title = clean(b.title.trim());
                let title = if title.is_empty() { omnibox::host(&url).to_string() } else { title };
                self.list.push(Bookmark { url, title, folder: clean(b.folder.trim()) });
            }
        }
        self.list.len() - before
    }

    /// The best matches for what's being typed.
    pub fn query(&self, typed: &str, most: usize) -> Vec<&Bookmark> {
        let q = fuzzy::fold(typed);
        let words: Vec<&str> = q.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }
        let score = |b: &Bookmark| fuzzy::score(&words, &fuzzy::fold(&omnibox::display(&b.url)), &fuzzy::fold(&b.title));
        let mut hits: Vec<_> = self.list.iter().filter_map(|b| Some((score(b)?, b))).collect();
        hits.sort_by(|a, b| b.0.cmp(&a.0));
        hits.into_iter().take(most).map(|h| h.1).collect()
    }
}

fn inside(outer: &str, name: &str) -> String {
    if outer.is_empty() { name.trim().into() } else { format!("{outer} / {}", name.trim()) }
}

/// The bookmarks file of Chrome and the browsers made from it. Their bookmarks
/// bar and "other bookmarks" count as no folder.
pub fn from_chrome(file: &Value) -> Vec<Bookmark> {
    fn walk(v: &Value, folder: &str, out: &mut Vec<Bookmark>) {
        for item in v.get("children").map_or(&[][..], Value::as_array) {
            let name = item.str_at("name").unwrap_or("");
            match item.str_at("url") {
                Some(url) => out.push(Bookmark { url: url.into(), title: name.into(), folder: folder.into() }),
                None => walk(item, &inside(folder, name), out),
            }
        }
    }
    let mut out = Vec::new();
    for root in ["bookmark_bar", "other", "synced"] {
        if let Some(v) = file.get("roots").and_then(|r| r.get(root)) {
            walk(v, "", &mut out);
        }
    }
    out
}

fn text(s: &str) -> String {
    let mut out = String::new();
    html::decode_into(s, &mut out);
    out
}

/// The HTML file every browser can export its bookmarks to.
pub fn from_html(file: &str) -> Vec<Bookmark> {
    let (mut out, mut folders, mut next): (Vec<Bookmark>, Vec<String>, _) = (Vec::new(), Vec::new(), String::new());
    let mut rest = file;
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        let Some(end) = rest.find('>') else { break };
        let (tag, after) = (&rest[..end], &rest[end + 1..]);
        let words = after.split('<').next().unwrap_or("");
        match tag.split_whitespace().next().unwrap_or("").to_ascii_lowercase().as_str() {
            "h3" => {
                // The bar itself isn't a folder.
                let bar = tag.to_ascii_lowercase().contains("personal_toolbar_folder=\"true\"");
                next = if bar { String::new() } else { text(words) };
            }
            "dl" => folders.push(std::mem::take(&mut next)),
            "/dl" => {
                folders.pop();
            }
            "a" => {
                let low = tag.to_ascii_lowercase();
                if let Some(url) = low.find("href=\"").and_then(|i| tag[i + 6..].split('"').next()) {
                    let folder = folders.iter().filter(|f| !f.is_empty()).fold(String::new(), |all, f| inside(&all, f));
                    out.push(Bookmark { url: text(url), title: text(words), folder });
                }
            }
            _ => {}
        }
        rest = after;
    }
    out
}

/// Safari's bookmarks, as `plutil -convert xml1` writes them out.
pub fn from_safari(plist: &str) -> Vec<Bookmark> {
    let mut out = Vec::new();
    // For each <dict> we're in: its address and title.
    let mut open: Vec<(String, String)> = Vec::new();
    let (mut name, mut rest) = (String::new(), plist);
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        let Some(end) = rest.find('>') else { break };
        let (tag, after) = (&rest[..end], &rest[end + 1..]);
        let words = after.split('<').next().unwrap_or("");
        match tag {
            "dict" => open.push(Default::default()),
            "/dict" => {
                let (url, title) = open.pop().unwrap_or_default();
                if !url.is_empty() {
                    out.push(Bookmark { url, title, folder: String::new() });
                } else if let Some(up) = open.last_mut().filter(|up| up.1.is_empty()) {
                    // The title is in a dictionary of its own.
                    up.1 = title;
                }
            }
            "key" => name = words.into(),
            "string" => {
                if let Some(d) = open.last_mut() {
                    match name.as_str() {
                        "URLString" => d.0 = text(words),
                        "title" => d.1 = text(words),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        rest = after;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(list: &[Bookmark]) -> Vec<String> {
        list.iter().map(|b| format!("{}|{}|{}", b.url, b.title, b.folder)).collect()
    }

    #[test]
    fn keeps_each_page_once() {
        let mut b = Bookmarks::default();
        let one = |url: &str| Bookmark { url: url.into(), title: "A\tB\n".into(), folder: "F".into() };
        assert_eq!(b.add([one("https://a.example/"), one("https://a.example"), one("javascript:x"), one("https://b.example/x")]), 2);
        assert_eq!(b.add([one("https://a.example")]), 0);
        let back = Bookmarks::parse(&b.serialize());
        assert_eq!(lines(&back.list), ["https://a.example/|A B|F", "https://b.example/x|A B|F"]);
        assert!(b.has("https://b.example/x/"));
        b.remove("https://a.example");
        assert_eq!(b.list.len(), 1);
        assert_eq!(b.query("b.ex", 5).len(), 1);
        assert!(b.query("nothing", 5).is_empty() && b.query(" ", 5).is_empty());
    }

    #[test]
    fn reads_chromes() {
        let file = r#"{"roots":{"bookmark_bar":{"children":[{"name":"One","type":"url","url":"https://one.example/"},
            {"name":"Work","type":"folder","children":[{"name":"In","type":"folder","children":[{"name":"Two","type":"url","url":"https://two.example/"}]}]}]},
            "other":{"children":[]},"synced":{}},"version":1}"#;
        assert_eq!(lines(&from_chrome(&crate::json::parse(file).unwrap())), ["https://one.example/|One|", "https://two.example/|Two|Work / In"]);
    }

    #[test]
    fn reads_exported_files() {
        let file = "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<TITLE>Bookmarks</TITLE><H1>Bookmarks</H1>\n<DL><p>\n<DT><H3 ADD_DATE=\"1\" PERSONAL_TOOLBAR_FOLDER=\"true\">Bar</H3>\n<DL><p>\n\
            <DT><A HREF=\"https://a.example/?x=1&amp;y=2\" ICON=\"data:x\">A &amp; B</A>\n<DT><H3>In</H3><DL><p><DT><A HREF=\"https://b.example/\">B</A></DL><p>\n</DL><p>\n<DT><A HREF=\"https://c.example/\">C</A>\n</DL>";
        assert_eq!(lines(&from_html(file)), ["https://a.example/?x=1&y=2|A & B|", "https://b.example/|B|In", "https://c.example/|C|"]);
        assert!(from_html("not bookmarks <").is_empty());
    }

    #[test]
    fn reads_safaris() {
        let file = "<plist><dict><key>Children</key><array><dict><key>Title</key><string>BookmarksBar</string><key>Children</key><array>\
            <dict><key>URIDictionary</key><dict><key>title</key><string>A &amp; B</string></dict><key>URLString</key><string>https://a.example/</string></dict>\
            <dict><key>URLString</key><string>https://b.example/</string><key>URIDictionary</key><dict><key>title</key><string>B</string></dict></dict>\
            </array></dict></array></dict></plist>";
        assert_eq!(lines(&from_safari(file)), ["https://a.example/|A & B|", "https://b.example/|B|"]);
    }
}
