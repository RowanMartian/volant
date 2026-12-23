//! Unicode's character properties, for `\p{…}` in regular expressions (and
//! whatever else asks what a character is). `props.bin` holds each one's
//! characters; `scripts/unicode/props.js` made it and describes it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

static DATA: &[u8] = include_bytes!("props.bin");

/// The characters that have a property.
#[derive(Debug, PartialEq)]
pub struct Set {
    /// The first 128, a bit each.
    ascii: u128,
    /// Where it starts and stops having it, by turns.
    edges: Vec<u32>,
}

impl Set {
    #[inline]
    pub fn has(&self, c: u32) -> bool {
        if c < 128 {
            self.ascii >> c & 1 == 1
        } else {
            self.edges.partition_point(|&e| e <= c) % 2 == 1
        }
    }

    fn new(edges: Vec<u32>) -> Set {
        let ascii = (0..128u32).filter(|&c| edges.partition_point(|&e| e <= c) % 2 == 1).fold(0u128, |m, c| m | 1 << c);
        Set { ascii, edges }
    }
}

/// The next number at `*at` (seven bits a byte, the low ones first).
pub(crate) fn varint(data: &[u8], at: &mut usize) -> u32 {
    let (mut n, mut shift) = (0u32, 0);
    loop {
        let b = data[*at];
        *at += 1;
        n |= ((b & 127) as u32) << shift;
        if b < 128 {
            return n;
        }
        shift += 7;
    }
}

/// The property written `name` between the braces (`Lu`, `Script=Greek`, `Alphabetic`…),
/// or None if there's none.
pub fn find(name: &str) -> Option<Rc<Set>> {
    thread_local!(static SEEN: RefCell<HashMap<String, Rc<Set>>> = RefCell::new(HashMap::new()));
    if let Some(s) = SEEN.with(|m| m.borrow().get(name).cloned()) {
        return Some(s);
    }
    let set = match name {
        "Any" => Set::new(vec![0]),
        // Of strings, really (with the `v` flag): their single characters.
        "RGI_Emoji" | "Basic_Emoji" => return find("Emoji_Presentation"),
        "RGI_Modifier_Sequence" | "RGI_Emoji_Modifier_Sequence" => return find("Emoji_Modifier_Base"),
        "RGI_Flag_Sequence" | "RGI_Emoji_Flag_Sequence" => return find("Regional_Indicator"),
        "RGI_ZWJ_Sequence" | "RGI_Emoji_ZWJ_Sequence" | "Emoji_Keycap_Sequence" | "RGI_Emoji_Tag_Sequence" => return find("Extended_Pictographic"),
        _ => {
            let key = match name.split_once('=') {
                Some(("General_Category" | "gc", v)) => format!("gc={v}"),
                Some(("Script" | "sc", v)) => format!("sc={v}"),
                Some(("Script_Extensions" | "scx", v)) => format!("scx={v}"),
                Some(_) => return None,
                None => name.to_string(),
            };
            read(&key).or_else(|| if key.contains('=') { None } else { read(&format!("gc={key}")) })?
        }
    };
    let set = Rc::new(set);
    SEEN.with(|m| m.borrow_mut().insert(name.to_string(), set.clone()));
    Some(set)
}

fn read(key: &str) -> Option<Set> {
    let mut at = 0;
    while at < DATA.len() {
        let mut found = false;
        for _ in 0..varint(DATA, &mut at) {
            let len = varint(DATA, &mut at) as usize;
            found |= &DATA[at..at + len] == key.as_bytes();
            at += len;
        }
        let n = varint(DATA, &mut at);
        if found {
            let mut last = 0;
            return Some(Set::new(
                (0..n)
                    .map(|_| {
                        last += varint(DATA, &mut at);
                        last
                    })
                    .collect(),
            ));
        }
        for _ in 0..n {
            varint(DATA, &mut at);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::find;

    #[test]
    fn finds_properties() {
        let has = |p: &str, c: char| find(p).is_some_and(|s| s.has(c as u32));
        assert!(has("Pattern_Syntax", '{') && !has("Pattern_Syntax", 'a'));
        assert!(has("Lu", 'É') && has("General_Category=Uppercase_Letter", 'Q') && !has("Lu", 'é'));
        assert!(has("Script=Greek", 'λ') && has("sc=Grek", 'λ') && !has("scx=Latin", 'λ'));
        assert!(has("ID_Start", 'x') && !has("ID_Start", '1') && has("White_Space", '\u{3000}'));
        assert!(has("Emoji", '😀') && has("Any", '\u{10ffff}') && has("L", '語'));
        assert!(find("Nope").is_none() && find("Script=Nope").is_none() && find("Block=Thai").is_none() && find("Greek").is_none());
    }
}
