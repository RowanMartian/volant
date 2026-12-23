//! Strings as scripts see them: shared, immutable, and cheap to build up with `+`.
//!
//! A long `a + b` doesn't copy `a`: it makes a node holding both parts, and
//! the text is put together once, the first time something reads it. So a
//! loop doing `s += piece` costs time in proportion to the final length, not
//! its square.

use std::cell::{Cell, OnceCell, RefCell};
use std::mem::ManuallyDrop;
use std::ptr::NonNull;
use std::rc::Rc;

/// A pointer and a length, packed to twelve bytes so that a [`Value`](crate::Value)
/// is sixteen. Short text is an `Rc<str>` taken apart; long text is an `Rc<Cat>`.
#[repr(C, packed(4))]
pub struct JsStr {
    ptr: NonNull<u8>,
    /// The text's length in bytes, or [`CAT`].
    len: u32,
}

const CAT: u32 = u32::MAX;

enum View<'a> {
    Flat(&'a str),
    Cat(&'a Cat),
}

struct Cat {
    /// Length in bytes (UTF-8).
    len: usize,
    /// Length in UTF-16 units (what `.length` says); `usize::MAX` until it's been counted.
    len16: Cell<usize>,
    /// The two halves, until the text has been put together.
    parts: RefCell<Option<(JsStr, JsStr)>>,
    flat: OnceCell<Rc<str>>,
}

/// Shorter results are copied at once: a node only pays for itself on long strings.
const NODE_AT: usize = 256;

fn count16(s: &str) -> usize {
    if s.is_ascii() {
        s.len()
    } else {
        s.encode_utf16().count()
    }
}

/// A string's `Rc<str>`, borrowed.
pub struct Shared<'a>(ManuallyDrop<Rc<str>>, std::marker::PhantomData<&'a JsStr>);

impl std::ops::Deref for Shared<'_> {
    type Target = Rc<str>;
    #[inline]
    fn deref(&self) -> &Rc<str> {
        &self.0
    }
}

impl JsStr {
    #[inline]
    fn view(&self) -> View<'_> {
        let (p, n) = (self.ptr, self.len);
        // SAFETY: made by `flat` (an Rc<str>'s text) or `node` (an Rc<Cat>), which this holds.
        unsafe {
            if n == CAT {
                View::Cat(p.cast::<Cat>().as_ref())
            } else {
                View::Flat(std::str::from_utf8_unchecked(std::slice::from_raw_parts(p.as_ptr(), n as usize)))
            }
        }
    }

    #[inline]
    fn flat(s: Rc<str>) -> JsStr {
        if s.len() >= NODE_AT {
            // (A node, to remember its length in UTF-16.)
            return JsStr::long(s);
        }
        let len = s.len() as u32;
        // SAFETY: an Rc's pointer isn't null.
        JsStr { ptr: unsafe { NonNull::new_unchecked(Rc::into_raw(s) as *mut u8) }, len }
    }

    fn long(s: Rc<str>) -> JsStr {
        JsStr::node(Cat { len: s.len(), len16: Cell::new(usize::MAX), parts: RefCell::new(None), flat: OnceCell::from(s) })
    }

    fn node(c: Cat) -> JsStr {
        // SAFETY: an Rc's pointer isn't null.
        JsStr { ptr: unsafe { NonNull::new_unchecked(Rc::into_raw(Rc::new(c)) as *mut u8) }, len: CAT }
    }

    /// Its `Rc<str>`, if it's short, made whole again (this one's count isn't raised).
    #[inline]
    fn whole(&self) -> ManuallyDrop<Rc<str>> {
        let (p, n) = (self.ptr, self.len);
        debug_assert_ne!(n, CAT);
        // SAFETY: taken apart in `flat`.
        ManuallyDrop::new(unsafe { Rc::from_raw(std::ptr::slice_from_raw_parts(p.as_ptr(), n as usize) as *const str) })
    }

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
            return JsStr::flat(crate::interp::concat_str(a, b));
        }
        let len16 = a.utf16_len() + b.utf16_len();
        JsStr::node(Cat { len: la + lb, len16: Cell::new(len16), parts: RefCell::new(Some((a.clone(), b.clone()))), flat: OnceCell::new() })
    }

    /// Length in bytes, without putting a long string together.
    #[inline]
    pub fn len(&self) -> usize {
        match self.view() {
            View::Flat(s) => s.len(),
            View::Cat(c) => c.len,
        }
    }

    /// Length in UTF-16 units, as JS counts it.
    #[inline]
    pub fn utf16_len(&self) -> usize {
        match self.view() {
            View::Flat(s) => count16(s),
            View::Cat(c) => {
                if c.len16.get() == usize::MAX {
                    c.len16.set(count16(c.flat()));
                }
                c.len16.get()
            }
        }
    }

    /// The text, if it's all ASCII (a long string remembers).
    #[inline]
    pub(crate) fn ascii(&self) -> Option<&str> {
        match self.view() {
            View::Flat(s) => s.is_ascii().then_some(s),
            View::Cat(c) => (self.utf16_len() == c.len).then(|| &**c.flat()),
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The text as a shared `str`.
    #[inline]
    pub fn rc(&self) -> Rc<str> {
        (*self.as_rc()).clone()
    }

    /// The text as a shared `str`, borrowed.
    #[inline]
    pub fn as_rc(&self) -> Shared<'_> {
        Shared(
            match self.view() {
                View::Flat(_) => self.whole(),
                // SAFETY: a bitwise copy that's never dropped, of an Rc this string holds for as long.
                View::Cat(c) => ManuallyDrop::new(unsafe { std::ptr::read(c.flat()) }),
            },
            std::marker::PhantomData,
        )
    }

    /// Whether the two are the same string object (not just equal text).
    #[inline]
    pub fn ptr_eq(a: &JsStr, b: &JsStr) -> bool {
        let (pa, pb, la, lb) = (a.ptr, b.ptr, a.len, b.len);
        pa == pb && la == lb
    }

    /// The address of the text, once put together (for caches keyed by identity).
    pub fn as_ptr(&self) -> *const u8 {
        (**self).as_ptr()
    }
}

impl Clone for JsStr {
    #[inline]
    fn clone(&self) -> JsStr {
        let (ptr, len) = (self.ptr, self.len);
        if len == CAT {
            // SAFETY: made by `node`.
            unsafe { Rc::increment_strong_count(ptr.as_ptr() as *const Cat) };
        } else {
            std::mem::forget(Rc::clone(&self.whole()));
        }
        JsStr { ptr, len }
    }
}

impl Drop for JsStr {
    #[inline]
    fn drop(&mut self) {
        let (ptr, len) = (self.ptr, self.len);
        if len == CAT {
            // SAFETY: made by `node`.
            drop(unsafe { Rc::from_raw(ptr.as_ptr() as *const Cat) });
        } else {
            drop(ManuallyDrop::into_inner(self.whole()));
        }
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
                match s.view() {
                    View::Flat(f) => out.push_str(f),
                    View::Cat(c) => match c.flat.get() {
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
            if s.len != CAT {
                continue;
            }
            let s = ManuallyDrop::new(s);
            // SAFETY: made by `node`; this takes over the string's hold on it.
            let c = unsafe { Rc::from_raw(s.ptr.as_ptr() as *const Cat) };
            if let Ok(mut cat) = Rc::try_unwrap(c) {
                if let Some((l, r)) = cat.parts.get_mut().take() {
                    todo.push(l);
                    todo.push(r);
                }
            }
        }
    }
}

impl std::ops::Deref for JsStr {
    type Target = str;
    #[inline]
    fn deref(&self) -> &str {
        match self.view() {
            View::Flat(s) => s,
            View::Cat(c) => c.flat(),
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
        JsStr::flat(s)
    }
}
impl From<&Rc<str>> for JsStr {
    #[inline]
    fn from(s: &Rc<str>) -> Self {
        JsStr::flat(s.clone())
    }
}
impl From<&str> for JsStr {
    #[inline]
    fn from(s: &str) -> Self {
        JsStr::flat(s.into())
    }
}
impl From<String> for JsStr {
    #[inline]
    fn from(s: String) -> Self {
        JsStr::flat(s.into())
    }
}
impl From<&String> for JsStr {
    #[inline]
    fn from(s: &String) -> Self {
        JsStr::flat(s.as_str().into())
    }
}
impl From<Box<str>> for JsStr {
    #[inline]
    fn from(s: Box<str>) -> Self {
        JsStr::flat(s.into())
    }
}
impl From<std::borrow::Cow<'_, str>> for JsStr {
    #[inline]
    fn from(s: std::borrow::Cow<'_, str>) -> Self {
        JsStr::flat(s.into())
    }
}
impl From<char> for JsStr {
    fn from(c: char) -> Self {
        JsStr::flat(c.to_string().into())
    }
}
impl From<JsStr> for Rc<str> {
    #[inline]
    fn from(s: JsStr) -> Self {
        if s.len == CAT {
            return s.rc();
        }
        let s = ManuallyDrop::new(s);
        ManuallyDrop::into_inner(s.whole())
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
