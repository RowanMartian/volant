//! The order people expect text in, for `localeCompare` and `Intl.Collator`:
//! spaces, punctuation, symbols, digits, then letters script by script, first
//! by letter, then by accent, then by case. It follows the Unicode collation
//! algorithm's root order for what's common, with the few letters that some
//! languages put elsewhere.

use crate::props;
use std::cmp::Ordering;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Tell {
    /// Only letters apart.
    Base,
    /// Letters and accents.
    Accent,
    /// Letters and case.
    Case,
    #[default]
    All,
}

#[derive(Default)]
pub struct How<'a> {
    pub tell: Tell,
    /// Runs of digits by their value.
    pub numeric: bool,
    pub upper_first: bool,
    pub ignore_punctuation: bool,
    pub locale: &'a str,
}

/// Before the digits, in order.
const MARKS: &str = "\t\n\u{b}\u{c}\r\u{85}\u{2028}\u{2029} _-‐‑‒–—―,;:!¡?¿.․·'‘’‚‛‹›\"“”„‟«»()[]{}§¶@*/\\&#%‰†‡•‣‧′`´¨^¯˘˙¸°©®+±÷×<=>¬|¦~¤¢$£¥€";

/// Letters of their own: which one they come after.
const AFTER: &str = "ƀbɓbƈcƌdɖdɗdǝeəeɛeƒfɠgɣgƣgƕhıiɨiƙkƚlƛlɲnƞnŋnɔoɵoƥpʀrʃsŧtƭtʈtʊuʋvƴyȝyƶzʒzþzƿz";

/// Scripts in order, by where they start and stop.
const SCRIPTS: &[(u32, u32, u8)] = &[
    (0x370, 0x3FF, 1), (0x400, 0x52F, 3), (0x530, 0x58F, 6), (0x590, 0x5FF, 7), (0x600, 0x6FF, 8), (0x700, 0x74F, 9), (0x750, 0x77F, 8), (0x780, 0x7BF, 10), (0x7C0, 0x7FF, 11),
    (0x8A0, 0x8FF, 8), (0x900, 0x97F, 14), (0x980, 0x9FF, 15), (0xA00, 0xA7F, 16), (0xA80, 0xAFF, 17), (0xB00, 0xB7F, 18), (0xB80, 0xBFF, 19), (0xC00, 0xC7F, 20), (0xC80, 0xCFF, 21), (0xD00, 0xD7F, 22),
    (0xD80, 0xDFF, 23), (0xE00, 0xE7F, 24), (0xE80, 0xEFF, 25), (0xF00, 0xFFF, 26), (0x1000, 0x109F, 27), (0x10A0, 0x10FF, 5), (0x1100, 0x11FF, 33), (0x1200, 0x139F, 13), (0x13A0, 0x13FF, 30),
    (0x1400, 0x167F, 31), (0x1680, 0x169F, 32), (0x16A0, 0x16FF, 32), (0x1780, 0x17FF, 28), (0x1800, 0x18AF, 29), (0x1C80, 0x1C8F, 3), (0x1F00, 0x1FFF, 1), (0x2C00, 0x2C5F, 4), (0x2C80, 0x2CFF, 2),
    (0x2D00, 0x2D2F, 5), (0x2D30, 0x2D7F, 12), (0x2D80, 0x2DDF, 13), (0x2DE0, 0x2DFF, 3), (0x3040, 0x30FF, 34), (0x3100, 0x312F, 35), (0x3130, 0x318F, 33), (0x31F0, 0x31FF, 34), (0x3400, 0x4DBF, 38),
    (0x4E00, 0x9FFF, 38), (0xA000, 0xA4CF, 36), (0xA4D0, 0xA4FF, 37), (0xA640, 0xA69F, 3), (0xAC00, 0xD7AF, 33), (0xF900, 0xFAFF, 38), (0xFB50, 0xFEFC, 8), (0x20000, 0x3FFFF, 38),
];

const DIGIT: u32 = 1 << 20;
const LATIN: u32 = 2 << 20;
/// Room between two Latin letters.
const STEP: u32 = 64;

/// What a character counts as, letter, accent and case.
#[derive(Clone, Copy)]
struct Weight {
    base: u32,
    accent: u32,
    case: u8,
}

struct Weigher<'a> {
    how: &'a How<'a>,
    marks: Rc<props::Set>,
    out: Vec<Weight>,
}

impl Weigher<'_> {
    fn put(&mut self, base: u32, case: u8) {
        self.out.push(Weight { base, accent: 0, case });
    }

    /// Two letters for one ("æ"), told from them by an accent.
    fn pair(&mut self, s: &str, case: u8) {
        for c in s.bytes() {
            self.out.push(Weight { base: LATIN + (c - b'a') as u32 * STEP, accent: 0, case });
        }
        if let Some(w) = self.out.last_mut() {
            w.accent = 1;
        }
    }

    fn add(&mut self, c: char, case: u8) {
        let n = c as u32;
        match c {
            'a'..='z' => return self.put(LATIN + (n - 97) * STEP, case),
            'A'..='Z' => return self.put(LATIN + (n - 65) * STEP, case + 1),
            '0'..='9' => return self.put(DIGIT + n - 48, case),
            _ => {}
        }
        if n < 0x20 && !(9..=13).contains(&n) {
            return;
        }
        if n >= 0x300 && self.marks.has(n) {
            // (An accent on nothing counts for itself.)
            match self.out.last_mut() {
                Some(w) => w.accent = w.accent.wrapping_mul(0x400).wrapping_add(n),
                None => self.out.push(Weight { base: 0, accent: n, case }),
            }
            return;
        }
        if let Some(at) = MARKS.chars().position(|m| m == c) {
            if !self.how.ignore_punctuation || matches!(c, '`' | '´' | '¨' | '^' | '¯' | '˘' | '˙' | '¸' | '°' | '©' | '®' | '+' | '±' | '÷' | '×' | '<' | '=' | '>' | '¬' | '|' | '¦' | '~' | '¤' | '¢' | '$' | '£' | '¥' | '€') {
                // (Currencies come after other symbols.)
                let at = at as u32 + if matches!(c, '¤' | '¢' | '$' | '£' | '¥' | '€') { 1 << 19 } else { 0 };
                self.put(at + 1, case);
            }
            return;
        }
        let low = c.to_lowercase().next().unwrap_or(c);
        let case = case + (low != c) as u8;
        match low {
            'æ' | 'ǽ' | 'ǣ' => return self.pair("ae", case),
            'œ' => return self.pair("oe", case),
            'ß' => return self.pair("ss", case),
            'ð' | 'đ' => return self.pair("d", case),
            'ø' | 'ǿ' => return self.pair("o", case),
            'ħ' => return self.pair("h", case),
            'ł' | 'ŀ' => return self.pair("l", case),
            'ĳ' => return self.pair("ij", case),
            'ǆ' => return self.pair("dz", case),
            'ǉ' => return self.pair("lj", case),
            'ǌ' => return self.pair("nj", case),
            _ => {}
        }
        if n >= 0x80 && n < 0x2C0 && low.is_alphabetic() {
            let mut it = AFTER.chars();
            let mut k = 0;
            while let (Some(l), Some(b)) = (it.next(), it.next()) {
                k += 1;
                if l == low {
                    return self.put(LATIN + (b as u32 - 97) * STEP + k, case);
                }
            }
            return self.put(LATIN + 26 * STEP + low as u32, case);
        }
        let kana = match low {
            // Katakana with its hiragana; the small ones with the large.
            'ァ'..='ヶ' => char::from_u32(low as u32 - 0x60).unwrap_or(low),
            _ => low,
        };
        let small = matches!(kana, 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'っ' | 'ゃ' | 'ゅ' | 'ょ' | 'ゎ');
        let base = kana as u32 + small as u32;
        let k = SCRIPTS.partition_point(|s| s.0 <= base);
        match k.checked_sub(1).map(|k| SCRIPTS[k]).filter(|s| base <= s.1 && low.is_alphanumeric()) {
            Some((_, _, rank)) => self.put(LATIN * (rank as u32 + 1) + (base & 0xFFFFF), case * 4 + (kana != low) as u8 * 2 + !small as u8),
            // Other symbols come after punctuation, other letters last.
            None if !low.is_alphanumeric() => {
                if !matches!(n, 0xAD | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0xFEFF) {
                    self.put(0x200 + n.min(0x7FDFF), case)
                }
            }
            None => self.put(LATIN * 60 + base, case),
        }
    }

    /// Letters some languages count as their own, after `z` (or after another).
    fn own(&mut self, c: char) -> bool {
        let low = c.to_lowercase().next().unwrap_or(c);
        let end = LATIN + 26 * STEP;
        let base = match (self.how.locale, low) {
            ("sv" | "fi", 'å') => end + 1,
            ("sv" | "fi", 'ä' | 'æ') => end + 2,
            ("sv" | "fi", 'ö' | 'ø') => end + 3,
            ("da" | "nb" | "nn" | "no", 'æ' | 'ä') => end + 1,
            ("da" | "nb" | "nn" | "no", 'ø' | 'ö') => end + 2,
            ("da" | "nb" | "nn" | "no", 'å') => end + 3,
            ("es", 'ñ') => LATIN + 13 * STEP + 60,
            ("pl", 'ą') => LATIN + 60,
            ("pl", 'ć') => LATIN + 2 * STEP + 60,
            ("pl", 'ę') => LATIN + 4 * STEP + 60,
            ("pl", 'ł') => LATIN + 11 * STEP + 60,
            ("pl", 'ń') => LATIN + 13 * STEP + 60,
            ("pl", 'ó') => LATIN + 14 * STEP + 60,
            ("pl", 'ś') => LATIN + 18 * STEP + 60,
            ("pl", 'ź') => LATIN + 25 * STEP + 60,
            ("pl", 'ż') => LATIN + 25 * STEP + 61,
            ("tr" | "az", 'ç') => LATIN + 2 * STEP + 60,
            ("tr" | "az", 'ğ') => LATIN + 6 * STEP + 60,
            ("tr" | "az", 'ı') => LATIN + 7 * STEP + 60,
            ("tr" | "az", 'ö') => LATIN + 14 * STEP + 60,
            ("tr" | "az", 'ş') => LATIN + 18 * STEP + 60,
            ("tr" | "az", 'ü') => LATIN + 20 * STEP + 60,
            _ => return false,
        };
        self.put(base, (low != c) as u8);
        true
    }
}

fn weigh(s: &str, how: &How) -> Vec<Weight> {
    thread_local!(static MARKS_SET: Rc<props::Set> = props::find("M").expect("the marks"));
    let mut w = Weigher { how, marks: MARKS_SET.with(Rc::clone), out: Vec::with_capacity(s.len()) };
    let tailored = matches!(how.locale, "sv" | "fi" | "da" | "nb" | "nn" | "no" | "es" | "pl" | "tr" | "az");
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii() {
            if how.numeric && c.is_ascii_digit() {
                // A number: how long it is, then its digits, without zeros in front.
                let mut digits = vec![c];
                while let Some(d) = chars.next_if(char::is_ascii_digit) {
                    digits.push(d);
                }
                let zeros = digits.iter().take_while(|&&d| d == '0').count().min(digits.len() - 1);
                w.put(DIGIT + (digits.len() - zeros) as u32, 0);
                for d in &digits[zeros..] {
                    w.add(*d, 0);
                }
                continue;
            }
            w.add(c, 0);
        } else if !(tailored && w.own(c)) {
            let d = crate::normalize::normalize(c.encode_utf8(&mut [0; 4]), false, false);
            let k = crate::normalize::normalize(&d, false, true);
            // (What's only for compatibility, "Ａ" or "²", comes after the plain one.)
            let case = if k != d && !matches!(c, 'Ĳ' | 'ĳ' | '´' | '¨' | '¯' | '¸' | '˘' | '˙') { 2 } else { 0 };
            for c in if case == 2 { k } else { d }.chars() {
                w.add(c, case);
            }
        }
    }
    w.out
}

/// How `a` and `b` go.
pub fn compare(a: &str, b: &str, how: &How) -> Ordering {
    if a == b {
        return Ordering::Equal;
    }
    let (a, b) = (weigh(a, how), weigh(b, how));
    let by_base = a.iter().map(|w| w.base).cmp(b.iter().map(|w| w.base));
    if by_base.is_ne() || how.tell == Tell::Base {
        return by_base;
    }
    let by_accent = a.iter().map(|w| w.accent).cmp(b.iter().map(|w| w.accent));
    if how.tell != Tell::Case && (by_accent.is_ne() || how.tell == Tell::Accent) {
        return by_accent;
    }
    let by_case = a.iter().map(|w| w.case).cmp(b.iter().map(|w| w.case));
    if how.upper_first { by_case.reverse() } else { by_case }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(words: &str, how: How) -> String {
        let mut w: Vec<&str> = words.split(' ').collect();
        w.sort_by(|a, b| compare(a, b, &how));
        w.join(" ")
    }

    #[test]
    fn sorts_as_people_do() {
        assert_eq!(
            sorted("Z résumé b Ab a ß co-op résume æ coop á 10 resume A ab aB Á 2 z ss ae 1 Resume", How::default()),
            "1 10 2 a A á Á ab aB Ab ae æ b co-op coop resume Resume résume résumé ss ß z Z"
        );
        assert_eq!(sorted("日本語 한국어 Ελλ Рус English עבר ไทย العر", How::default()), "English Ελλ Рус עבר العر ไทย 한국어 日本語");
        assert_eq!(sorted("a10 a9 a010 a1 b", How { numeric: true, ..How::default() }), "a1 a9 a10 a010 b");
        assert_eq!(sorted("öl zoo ål ära apa", How { locale: "sv", ..How::default() }), "apa zoo ål ära öl");
        assert_eq!(sorted("öl zoo ål ära apa", How::default()), "ål apa ära öl zoo");
        let base = How { tell: Tell::Base, ..How::default() };
        assert!(compare("a", "Á", &base).is_eq() && compare("a", "b", &base).is_lt());
        assert!(compare("a", "A", &How { tell: Tell::Accent, ..How::default() }).is_eq());
        assert!(compare("a", "A", &How { upper_first: true, ..How::default() }).is_gt());
        assert!(compare("$1", "1", &How::default()).is_lt() && compare(" a", "a", &How::default()).is_lt());
    }
}
