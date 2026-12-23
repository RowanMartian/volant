//! `String.prototype.normalize`: Unicode's four normalization forms. The data
//! is in `decomp.bin`, which `scripts/unicode/decomp.js` made (and describes).

use crate::props::varint;
use std::cell::OnceCell;
use std::collections::HashMap;

static DATA: &[u8] = include_bytes!("decomp.bin");

struct Tables {
    /// What characters become: canonically, and for compatibility.
    canonical: HashMap<char, Box<str>>,
    compat: HashMap<char, Box<str>>,
    /// Two that make one.
    pairs: HashMap<(char, char), char>,
    /// The classes marks are ordered by (0, none, for the rest).
    classes: HashMap<char, u8>,
}

fn with<R>(f: impl FnOnce(&Tables) -> R) -> R {
    thread_local!(static TABLES: OnceCell<Tables> = const { OnceCell::new() });
    TABLES.with(|t| f(t.get_or_init(load)))
}

fn load() -> Tables {
    let mut t = Tables { canonical: HashMap::new(), compat: HashMap::new(), pairs: HashMap::new(), classes: HashMap::new() };
    let mut at = 0;
    let mut next = || varint(DATA, &mut at);
    let ch = |n: u32| char::from_u32(n).unwrap_or('\u{fffd}');
    let mut whole: Vec<(char, Box<str>)> = Vec::new();
    let mut last = 0;
    for _ in 0..next() {
        last += next();
        let (c, head) = (ch(last), next());
        let to: Box<str> = (0..head >> 2).map(|_| ch(next())).collect::<String>().into();
        if head & 2 != 0 {
            whole.push((c, to.clone()));
        }
        if head & 1 != 0 { &mut t.compat } else { &mut t.canonical }.insert(c, to);
    }
    last = 0;
    for _ in 0..next() {
        last += next();
        t.classes.insert(ch(last), next() as u8);
    }
    // One made of more than two is made of the one without its last mark, and that.
    let made: HashMap<&str, char> = whole.iter().map(|(c, to)| (&**to, *c)).collect();
    for (c, to) in &whole {
        let Some((k, mark)) = to.char_indices().last() else { continue };
        let base = &to[..k];
        let mut it = base.chars();
        let base = match (it.next(), it.next()) {
            (Some(b), None) => Some(b),
            _ => made.get(base).copied(),
        };
        if let Some(b) = base {
            t.pairs.insert((b, mark), *c);
        }
    }
    t
}

/// `s` in NFC or NFD (or with `compat`, NFKC or NFKD).
pub fn normalize(s: &str, compose: bool, compat: bool) -> String {
    // (Nothing before the combining marks changes when put together.)
    if s.is_ascii() || (compose && !compat && s.chars().all(|c| (c as u32) < 0x300)) {
        return s.to_string();
    }
    with(|t| {
        let mut out: Vec<(char, u8)> = Vec::with_capacity(s.len() + 8);
        let mut push = |c: char| {
            let class = if c < '\u{300}' { 0 } else { t.classes.get(&c).copied().unwrap_or(0) };
            // Marks go in the order of their classes, otherwise as they come.
            let mut at = out.len();
            if class > 0 {
                while at > 0 && out[at - 1].1 > class {
                    at -= 1;
                }
            }
            out.insert(at, (c, class));
        };
        for c in s.chars() {
            let n = c as u32;
            if n < 0xA0 {
                push(c);
            } else if (0xAC00..0xD7A4).contains(&n) {
                let k = n - 0xAC00;
                for j in [0x1100 + k / 588, 0x1161 + k % 588 / 28, 0x11A7 + k % 28] {
                    if j != 0x11A7 {
                        push(char::from_u32(j).unwrap_or(c));
                    }
                }
            } else {
                match compat.then(|| t.compat.get(&c)).flatten().or_else(|| t.canonical.get(&c)) {
                    Some(to) => to.chars().for_each(&mut push),
                    None => push(c),
                }
            }
        }
        if !compose {
            return out.into_iter().map(|x| x.0).collect();
        }
        let mut made: Vec<char> = Vec::with_capacity(out.len());
        // Where the last character that isn't a mark is, and the class of what follows it.
        let (mut base, mut before) = (None, 0u8);
        for (c, class) in out {
            if let Some(b) = base {
                let next_to = made.len() == b + 1;
                if next_to || (before < class && before != 0) {
                    if let Some(one) = t.pairs.get(&(made[b], c)).copied().or_else(|| hangul(made[b], c)) {
                        made[b] = one;
                        continue;
                    }
                }
            }
            if class == 0 {
                base = Some(made.len());
            }
            before = class;
            made.push(c);
        }
        made.into_iter().collect()
    })
}

/// The Hangul syllable two pieces make.
fn hangul(a: char, b: char) -> Option<char> {
    let (a, b) = (a as u32, b as u32);
    if (0x1100..0x1113).contains(&a) && (0x1161..0x1176).contains(&b) {
        return char::from_u32(0xAC00 + ((a - 0x1100) * 21 + b - 0x1161) * 28);
    }
    if (0xAC00..0xD7A4).contains(&a) && (a - 0xAC00) % 28 == 0 && (0x11A8..0x11C3).contains(&b) {
        return char::from_u32(a + b - 0x11A7);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::normalize;

    #[test]
    fn normalizes() {
        let (d, c) = (|s: &str| normalize(s, false, false), |s: &str| normalize(s, true, false));
        assert_eq!(d("Crème brûlée"), "Cre\u{300}me bru\u{302}le\u{301}e");
        assert_eq!(c("Cre\u{300}me"), "Crème");
        assert_eq!(d("Việt").chars().count(), 6);
        assert_eq!(c(&d("Việt")), "Việt");
        assert_eq!(c("plain"), "plain");
        assert_eq!((d("한글").chars().count(), c(&d("한글"))), (6, "한글".into()));
        assert_eq!(d("か\u{3099}が"), "か\u{3099}か\u{3099}");
        // Marks in any order come to the same; one that can't join stays.
        assert_eq!(c("q\u{307}\u{323}"), "q\u{323}\u{307}");
        assert_eq!(c("s\u{307}\u{323}"), "ṩ");
        assert_eq!(normalize("ﬁ①Ａ", true, true), "fi1A");
        assert_eq!(c("ﬁ\u{212b}"), "ﬁÅ");
    }
}
