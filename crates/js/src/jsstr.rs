//! Strings as scripts see them: shared, immutable, and cheap to build up with `+`.
//!
//! A long `a + b` doesn't copy `a`: it makes a node holding both parts, and
//! the text is put together once, the first time something reads it. So a
//! loop doing `s += piece` costs time in proportion to the final length, not
//! its square.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

#[derive(Clone)]
pub struct JsStr(Repr);

#[derive(Clone)]
enum Repr {
    Flat(Rc<str>),
    Cat(Rc<Cat>),
}

struct Cat {
    /// Length in bytes (UTF-8).
    len: usize,
    /// Length in UTF-16 units (what `.length` says), known without putting it together.
    len16: usize,
    /// The two halves, until the text has been put together.
    parts: RefCell<Option<(JsStr, JsStr)>>,
    flat: OnceCell<Rc<str>>,
}

/// Shorter results are copied at once: a node only pays for itself on long strings.
const NODE_AT: usize = 256;

impl JsStr {
    /// `a + b`.
    pub fn concat(a: &JsStr, b: &JsStr) -> JsStr {
        let (la, lb) = (a.len(), b.len());
        if lb == 0 {
            return a.clone();
        }
        if la == 0 {
            return b.clone();
        }
        if la + lb < NODE_AT {
            return JsStr(Repr::Flat(crate::interp::concat_str(a, b)));
        }
        let len16 = a.utf16_len() + b.utf16_len();
        JsStr(Repr::Cat(Rc::new(Cat { len: la + lb, len16, parts: RefCell::new(Some((a.clone(), b.clone()))), flat: OnceCell::new() })))
    }

    /// Length in bytes, without putting a long string together.
    #[inline]
    pub fn len(&self) -> usize {
        match &self.0 {
            Repr::Flat(s) => s.len(),
            Repr::Cat(c) => c.len,
        }
    }

    /// Length in UTF-16 units, as JS counts it.
    #[inline]
    pub fn utf16_len(&self) -> usize {
        match &self.0 {
            Repr::Flat(s) => crate::interp::utf16_len(s),
            Repr::Cat(c) => c.len16,
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The text as a shared `str`.
    #[inline]
    pub fn rc(&self) -> Rc<str> {
        self.as_rc().clone()
    }

    /// The text as a shared `str`, borrowed.
    #[inline]
    pub fn as_rc(&self) -> &Rc<str> {
        match &self.0 {
            Repr::Flat(s) => s,
            Repr::Cat(c) => c.flat(),
        }
    }

    /// Whether the two are the same string object (not just equal text).
    pub fn ptr_eq(a: &JsStr, b: &JsStr) -> bool {
        match (&a.0, &b.0) {
            (Repr::Flat(x), Repr::Flat(y)) => Rc::ptr_eq(x, y),
            (Repr::Cat(x), Repr::Cat(y)) => Rc::ptr_eq(x, y),
            _ => false,
        }
    }

    /// The address of the text, once put together (for caches keyed by identity).
    pub fn as_ptr(&self) -> *const u8 {
        (**self).as_ptr()
    }
}

impl Cat {
    fn flat(&self) -> &Rc<str> {
        self.flat.get_or_init(|| {
            let mut out = String::with_capacity(self.len);
            let (l, r) = self.parts.borrow_mut().take().expect("a node keeps its parts until put together");
            // In order, without recursing (a loop of `+=` makes a very deep tree).
            let mut todo = vec![r, l];
            while let Some(s) = todo.pop() {
                match &s.0 {
                    Repr::Flat(f) => out.push_str(f),
                    Repr::Cat(c) => match c.flat.get() {
                        Some(f) => out.push_str(f),
                        None => {
                            let p = c.parts.borrow();
                            let (l, r) = p.as_ref().expect("a node keeps its parts until put together");
                            todo.push(r.clone());
                            todo.push(l.clone());
                        }
                    },
                }
            }
            out.into()
        })
    }
}

impl Drop for Cat {
    // Dropped without recursing, for the same reason.
    fn drop(&mut self) {
        let mut todo = Vec::new();
        if let Some((l, r)) = self.parts.get_mut().take() {
            todo.push(l);
            todo.push(r);
        }
        while let Some(s) = todo.pop() {
            if let Repr::Cat(c) = s.0 {
                if let Ok(mut cat) = Rc::try_unwrap(c) {
                    if let Some((l, r)) = cat.parts.get_mut().take() {
                        todo.push(l);
                        todo.push(r);
                    }
                }
            }
        }
    }
}

impl std::ops::Deref for JsStr {
    type Target = str;
    #[inline]
    fn deref(&self) -> &str {
        match &self.0 {
            Repr::Flat(s) => s,
            Repr::Cat(c) => c.flat(),
        }
    }
}

impl AsRef<str> for JsStr {
    fn as_ref(&self) -> &str {
        self
    }
}

impl std::borrow::Borrow<str> for JsStr {
    fn borrow(&self) -> &str {
        self
    }
}

impl PartialEq for JsStr {
    fn eq(&self, other: &Self) -> bool {
        JsStr::ptr_eq(self, other) || (self.len() == other.len() && **self == **other)
    }
}
impl Eq for JsStr {}

impl PartialEq<str> for JsStr {
    fn eq(&self, other: &str) -> bool {
        self.len() == other.len() && &**self == other
    }
}
impl PartialEq<&str> for JsStr {
    fn eq(&self, other: &&str) -> bool {
        self.len() == other.len() && &**self == *other
    }
}

impl PartialEq<Rc<str>> for JsStr {
    fn eq(&self, other: &Rc<str>) -> bool {
        self.len() == other.len() && **self == **other
    }
}
impl PartialEq<JsStr> for Rc<str> {
    fn eq(&self, other: &JsStr) -> bool {
        other == self
    }
}

impl PartialOrd for JsStr {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for JsStr {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (**self).cmp(&**other)
    }
}

impl std::hash::Hash for JsStr {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        (**self).hash(h)
    }
}

impl std::fmt::Display for JsStr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&**self, f)
    }
}

impl std::fmt::Debug for JsStr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&**self, f)
    }
}

impl From<Rc<str>> for JsStr {
    #[inline]
    fn from(s: Rc<str>) -> Self {
        JsStr(Repr::Flat(s))
    }
}
impl From<&Rc<str>> for JsStr {
    #[inline]
    fn from(s: &Rc<str>) -> Self {
        JsStr(Repr::Flat(s.clone()))
    }
}
impl From<&str> for JsStr {
    #[inline]
    fn from(s: &str) -> Self {
        JsStr(Repr::Flat(s.into()))
    }
}
impl From<String> for JsStr {
    #[inline]
    fn from(s: String) -> Self {
        JsStr(Repr::Flat(s.into()))
    }
}
impl From<&String> for JsStr {
    #[inline]
    fn from(s: &String) -> Self {
        JsStr(Repr::Flat(s.as_str().into()))
    }
}
impl From<Box<str>> for JsStr {
    #[inline]
    fn from(s: Box<str>) -> Self {
        JsStr(Repr::Flat(s.into()))
    }
}
impl From<std::borrow::Cow<'_, str>> for JsStr {
    #[inline]
    fn from(s: std::borrow::Cow<'_, str>) -> Self {
        JsStr(Repr::Flat(s.into()))
    }
}
impl From<char> for JsStr {
    fn from(c: char) -> Self {
        JsStr(Repr::Flat(c.to_string().into()))
    }
}
impl From<JsStr> for Rc<str> {
    #[inline]
    fn from(s: JsStr) -> Self {
        match s.0 {
            Repr::Flat(f) => f,
            Repr::Cat(c) => c.flat().clone(),
        }
    }
}
impl From<&JsStr> for Rc<str> {
    #[inline]
    fn from(s: &JsStr) -> Self {
        s.rc()
    }
}
impl From<JsStr> for String {
    fn from(s: JsStr) -> Self {
        (*s).to_string()
    }
}

impl Default for JsStr {
    fn default() -> Self {
        JsStr::from("")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_concatenations_build_lazily() {
        let mut s = JsStr::from("");
        for i in 0..20_000 {
            s = JsStr::concat(&s, &JsStr::from(format!("<{i}>")));
        }
        assert!(s.len() > 100_000);
        assert!(s.starts_with("<0><1><2>"));
        assert!(s.ends_with("<19999>"));
        let t = JsStr::concat(&s, &JsStr::from("!"));
        assert_eq!(t.len(), s.len() + 1);
        assert!(t.ends_with("<19999>!"));
        assert_eq!(JsStr::from("ab"), JsStr::concat(&"a".into(), &"b".into()));
        // A deep tree that is never read drops without recursing.
        let mut d = JsStr::from("x".repeat(300));
        for _ in 0..200_000 {
            d = JsStr::concat(&d, &JsStr::from("y"));
        }
        drop(d);
    }
}
