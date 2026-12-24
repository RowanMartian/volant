//! What's in the vault: names, kinds, when photos were taken, and how photos
//! fill rows. The files themselves are only numbers in the private folder.

use crate::json::{self, Obj, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Photo,
    Video,
    Audio,
    Pdf,
    Text,
    Other,
}

impl Kind {
    pub fn name(self) -> &'static str {
        ["photo", "video", "audio", "pdf", "text", "other"][self as usize]
    }
}

/// Endings, what they are, and what to call them.
const KINDS: &[(&str, Kind, &str)] = &[
    ("jpg jpeg jpe jfif", Kind::Photo, "image/jpeg"),
    ("png", Kind::Photo, "image/png"),
    ("gif", Kind::Photo, "image/gif"),
    ("webp", Kind::Photo, "image/webp"),
    ("avif", Kind::Photo, "image/avif"),
    ("heic heif", Kind::Photo, "image/heic"),
    ("tif tiff", Kind::Photo, "image/tiff"),
    ("bmp", Kind::Photo, "image/bmp"),
    ("jxl", Kind::Photo, "image/jxl"),
    ("svg", Kind::Photo, "image/svg+xml"),
    ("mp4 m4v", Kind::Video, "video/mp4"),
    ("mov qt", Kind::Video, "video/quicktime"),
    ("webm", Kind::Video, "video/webm"),
    ("mkv", Kind::Video, "video/x-matroska"),
    ("mp3", Kind::Audio, "audio/mpeg"),
    ("m4a aac", Kind::Audio, "audio/mp4"),
    ("ogg oga opus", Kind::Audio, "audio/ogg"),
    ("flac", Kind::Audio, "audio/flac"),
    ("wav", Kind::Audio, "audio/wav"),
    ("pdf", Kind::Pdf, "application/pdf"),
    ("txt md log csv tsv json xml yaml yml toml ini conf html htm css js ts rs py c h cpp go java sh rb swift", Kind::Text, "text/plain"),
];

/// What a file is, by its name.
pub fn kind(name: &str) -> (Kind, &'static str) {
    let end = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    KINDS.iter().find(|k| k.0.split(' ').any(|e| e == end)).map_or((Kind::Other, "application/octet-stream"), |k| (k.1, k.2))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub id: u64,
    pub name: String,
    pub size: u64,
    pub added: u64,
    /// When the photo was taken, or the file was last changed.
    pub taken: u64,
    /// How big the picture is, once that's known.
    pub wide: u32,
    pub high: u32,
    pub starred: bool,
    /// There's a small picture of it.
    pub thumb: bool,
}

impl Item {
    pub fn kind(&self) -> Kind {
        kind(&self.name).0
    }
    /// It belongs among the photos.
    pub fn is_seen(&self) -> bool {
        matches!(self.kind(), Kind::Photo | Kind::Video)
    }
    /// Its shape. (A square, until that's known.)
    pub fn aspect(&self) -> f64 {
        if self.wide == 0 || self.high == 0 { 1.0 } else { (self.wide as f64 / self.high as f64).clamp(0.4, 3.2) }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shelf {
    pub items: Vec<Item>,
}

/// How the files are put in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Newest,
    Name,
    Size,
}

impl Shelf {
    pub fn parse(text: &str) -> Option<Self> {
        let v = json::parse(text)?;
        let n = |i: &Value, k: &str| if let Some(Value::Num(n)) = i.get(k) { *n as u64 } else { 0 };
        let b = |i: &Value, k: &str| i.get(k) == Some(&Value::Bool(true));
        let items = v.get("items")?.as_array().iter().filter_map(|i| {
            Some(Item { id: n(i, "id"), name: i.str_at("name")?.into(), size: n(i, "size"), added: n(i, "added"), taken: n(i, "taken"), wide: n(i, "wide") as u32, high: n(i, "high") as u32, starred: b(i, "starred"), thumb: b(i, "thumb") })
        });
        Some(Self { items: items.collect() })
    }

    pub fn save(&self) -> String {
        Obj::new().raw("items", &json::array(self.items.iter().map(item_json))).done()
    }

    pub fn get(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// A name nothing here has yet: "a (2).txt".
    pub fn free_name(&self, name: &str) -> String {
        let name: String = name.rsplit(['/', '\\']).next().unwrap_or("").chars().filter(|c| !c.is_control()).take(200).collect();
        let name = if name.trim().is_empty() { "Untitled".to_string() } else { name };
        let taken = |n: &str| self.items.iter().any(|i| i.name.eq_ignore_ascii_case(n));
        if !taken(&name) {
            return name;
        }
        let (stem, end) = name.rsplit_once('.').map_or((name.as_str(), String::new()), |(s, e)| (s, format!(".{e}")));
        (2..).map(|n| format!("{stem} ({n}){end}")).find(|n| !taken(n)).unwrap_or_default()
    }

    /// The photos and films, the latest first; or everything, in order.
    pub fn list(&self, photos: bool, starred: bool, words: &str, by: By) -> Vec<&Item> {
        let words: Vec<String> = words.to_lowercase().split_whitespace().map(String::from).collect();
        let mut all: Vec<&Item> = self.items.iter().filter(|i| (!photos || i.is_seen()) && (!starred || i.starred) && { let n = i.name.to_lowercase(); words.iter().all(|w| n.contains(w)) }).collect();
        match by {
            _ if photos => all.sort_by_key(|i| (std::cmp::Reverse(i.taken), std::cmp::Reverse(i.id))),
            By::Newest => all.sort_by_key(|i| (std::cmp::Reverse(i.added), i.name.to_lowercase(), i.id)),
            By::Name => all.sort_by_key(|i| (i.name.to_lowercase(), i.id)),
            By::Size => all.sort_by_key(|i| (std::cmp::Reverse(i.size), i.id)),
        }
        all
    }
}

pub fn item_json(i: &Item) -> String {
    Obj::new()
        .num("id", i.id)
        .str("name", &i.name)
        .str("kind", i.kind().name())
        .num("size", i.size)
        .num("added", i.added)
        .num("taken", i.taken)
        .num("wide", i.wide)
        .num("high", i.high)
        .bool("starred", i.starred)
        .bool("thumb", i.thumb)
        .done()
}

/// "4.2 MB".
pub fn size(b: u64) -> String {
    match b {
        0..=999 => format!("{b} bytes"),
        1000..=999_999 => format!("{} KB", b / 1000),
        1_000_000..=999_999_999 => format!("{:.1} MB", b as f64 / 1e6),
        _ => format!("{:.2} GB", b as f64 / 1e9),
    }
}

/// Year, month (1 to 12) and day of a time.
pub fn day(t: u64) -> (i64, u32, u32) {
    let z = (t / 86400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m as u32, (doy - (153 * mp + 2) / 5 + 1) as u32)
}

pub const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Fills rows of about `high` with pictures of these shapes, edge to edge.
/// Gives how many are in each row, and its height.
pub fn rows(shapes: &[f64], width: f64, high: f64, gap: f64) -> Vec<(usize, f64)> {
    let mut out = Vec::new();
    let mut from = 0;
    while from < shapes.len() {
        let (mut sum, mut n) = (0.0, 0);
        let at = |sum: f64, n: usize| (width - gap * (n.saturating_sub(1)) as f64).max(1.0) / sum;
        while from + n < shapes.len() {
            let next = sum + shapes[from + n];
            // Whichever comes closer: with this one, or without.
            if n > 0 && at(next, n + 1) < high && high - at(next, n + 1) > at(sum, n) - high {
                break;
            }
            (sum, n) = (next, n + 1);
            if at(sum, n) <= high {
                break;
            }
        }
        // The last row isn't blown up to fill it, and is no higher than the one above.
        let last = from + n == shapes.len();
        let above = out.last().map_or(high * 1.15, |r: &(usize, f64)| r.1);
        out.push((n, at(sum, n).min(if last { above.max(high * 0.6) } else { high * 2.0 })));
        from += n;
    }
    out
}

/// When a JPEG says it was taken, and which way up it is (1 to 8).
pub fn exif(b: &[u8]) -> (Option<u64>, u16) {
    let none = (None, 1);
    if !b.starts_with(&[0xff, 0xd8]) {
        return none;
    }
    let mut at = 2;
    while let Some(&[0xff, mark, hi, lo]) = b.get(at..at + 4).and_then(|s| <&[u8; 4]>::try_from(s).ok()) {
        let len = u16::from_be_bytes([hi, lo]) as usize;
        if mark == 0xda || len < 2 {
            return none;
        }
        let body = b.get(at + 4..at + 2 + len).unwrap_or(&[]);
        if let Some(tiff) = body.strip_prefix(b"Exif\0\0").filter(|_| mark == 0xe1) {
            return tiff_says(tiff).unwrap_or(none);
        }
        at += 2 + len;
    }
    none
}

fn tiff_says(t: &[u8]) -> Option<(Option<u64>, u16)> {
    let little = t.starts_with(b"II");
    let n16 = |at: usize| t.get(at..at + 2).map(|b| if little { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) });
    let n32 = |at: usize| t.get(at..at + 4).and_then(|b| b.try_into().ok()).map(|b| if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) } as usize);
    let find = |dir: usize, tag: u16| (0..n16(dir)? as usize).map(|i| dir + 2 + i * 12).find(|e| n16(*e) == Some(tag)).map(|e| e + 8);
    let first = n32(4)?;
    let turn = find(first, 0x0112).and_then(n16).filter(|o| (1..=8).contains(o)).unwrap_or(1);
    // "2024:05:17 18:03:22": when it was taken, or else when it was last changed.
    let taken = find(first, 0x8769).and_then(n32).and_then(|d| find(d, 0x9003)).or_else(|| find(first, 0x0132)).and_then(n32);
    let when = taken.and_then(|at| std::str::from_utf8(t.get(at..at + 19)?).ok()).and_then(|s| {
        const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let month = M.get(s.get(5..7)?.parse::<usize>().ok()?.checked_sub(1)?)?;
        crate::mime::date(&format!("{} {month} {} {}", s.get(8..10)?, s.get(..4)?, s.get(11..)?))
    });
    Some((when, turn))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_index_comes_back() {
        let mut s = Shelf::default();
        for (id, name, taken) in [(1, "beach.JPG", 50), (2, "Zebra \"x\".txt", 90), (3, "clip.mov", 70)] {
            s.items.push(Item { id, name: name.into(), taken, added: id, size: id * 100, starred: id == 3, ..Item::default() });
        }
        assert_eq!(Shelf::parse(&s.save()).unwrap(), s);
        let ids = |l: Vec<&Item>| l.iter().map(|i| i.id).collect::<Vec<_>>();
        assert_eq!(ids(s.list(true, false, "", By::Name)), [3, 1]);
        assert_eq!(ids(s.list(false, false, "", By::Name)), [1, 3, 2]);
        assert_eq!(ids(s.list(false, false, "", By::Size)), [3, 2, 1]);
        assert_eq!(ids(s.list(false, true, "CLIP", By::Newest)), [3]);
        assert_eq!(s.free_name("../../beach.jpg"), "beach (2).jpg");
        assert_eq!((s.free_name("new"), s.free_name("")), ("new".into(), "Untitled".into()));
    }

    #[test]
    fn rows_fill_the_width() {
        let shapes = [1.5, 0.67, 1.5, 1.0, 1.78, 1.5, 0.75, 1.33, 1.5, 1.5, 3.0];
        let r = rows(&shapes, 1000.0, 220.0, 6.0);
        assert_eq!(r.iter().map(|r| r.0).sum::<usize>(), shapes.len());
        let mut at = 0;
        for (i, (n, h)) in r.iter().enumerate() {
            let w = shapes[at..at + n].iter().sum::<f64>() * h + 6.0 * (*n as f64 - 1.0);
            assert!(if i + 1 < r.len() { (w - 1000.0).abs() < 0.01 && (130.0..350.0).contains(h) } else { w <= 1000.01 }, "{w} {h}");
            at += n;
        }
        assert_eq!(rows(&[], 100.0, 10.0, 1.0), []);
        assert!(matches!(rows(&[1.0], 1000.0, 200.0, 6.0)[..], [(1, h)] if (h - 230.0).abs() < 0.01));
    }

    #[test]
    fn dates_and_sizes() {
        assert_eq!(day(0), (1970, 1, 1));
        assert_eq!(day(1_709_251_199), (2024, 2, 29));
        assert_eq!((size(12), size(5400), size(4_230_000)), ("12 bytes".into(), "5 KB".into(), "4.2 MB".into()));
        assert_eq!(kind("a.b.Jpeg"), (Kind::Photo, "image/jpeg"));
        assert_eq!(kind("jpeg").0, Kind::Other);
    }

    #[test]
    fn a_photo_says_when_it_was_taken() {
        // Orientation 6, and a date in the Exif part.
        let mut t = b"II*\0\x08\0\0\0\x02\0".to_vec();
        t.extend(b"\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\x69\x87\x04\0\x01\0\0\0\x26\0\0\0\0\0\0\0");
        t.extend(b"\x01\0\x03\x90\x02\0\x14\0\0\0\x38\0\0\0\0\0\0\0");
        t.extend(b"2024:02:29 23:59:59\0");
        let mut j = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xe1];
        j.extend(((t.len() + 8) as u16).to_be_bytes());
        j.extend(b"Exif\0\0");
        j.extend(&t);
        j.extend([0xff, 0xda, 0, 2]);
        assert_eq!(exif(&j), (Some(1_709_251_199), 6));
        // Cut anywhere, it's no more than unknown.
        for n in 0..j.len() {
            exif(&j[..n]);
        }
        assert_eq!(exif(b"\x89PNG"), (None, 1));
    }
}
