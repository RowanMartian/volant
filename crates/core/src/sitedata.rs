//! What a site keeps in the browser: `localStorage` and IndexedDB's
//! databases. One [`SiteData`] per origin, shared by all its tabs; the app
//! saves the ones that changed.
//!
//! IndexedDB keys are held as bytes that sort the way the keys do (made and
//! read by the engine), and values as the bytes of their structured clones.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The most `localStorage` holds, names and values together, in bytes.
const LOCAL_QUOTA: usize = 10 << 20;
/// The most IndexedDB holds for one site.
const DB_QUOTA: usize = 512 << 20;

#[derive(Default)]
pub struct SiteData {
    pub local: Local,
    pub databases: BTreeMap<String, Database>,
    /// Changed since it was last saved.
    pub dirty: bool,
}

/// `localStorage`: names in order, and their values.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Local {
    map: BTreeMap<String, String>,
    bytes: usize,
}

impl Local {
    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
    pub fn key(&self, n: usize) -> Option<&str> {
        self.map.keys().nth(n).map(String::as_str)
    }
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.map.keys().map(String::as_str)
    }
    pub fn get(&self, k: &str) -> Option<&str> {
        self.map.get(k).map(String::as_str)
    }
    /// False if there's no room for it.
    pub fn set(&mut self, k: &str, v: &str) -> bool {
        let was = self.map.get(k).map_or(0, |o| k.len() + o.len());
        let now = self.bytes - was + k.len() + v.len();
        if now > LOCAL_QUOTA && now > self.bytes {
            return false;
        }
        self.bytes = now;
        self.map.insert(k.into(), v.into());
        true
    }
    pub fn remove(&mut self, k: &str) -> bool {
        let Some(v) = self.map.remove(k) else { return false };
        self.bytes -= k.len() + v.len();
        true
    }
    pub fn clear(&mut self) {
        *self = Local::default();
    }
}

type Key = Vec<u8>;

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Database {
    pub version: u64,
    pub stores: BTreeMap<String, Store>,
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Store {
    /// The key path, as the page gave it (JSON; "null" for none).
    pub key_path: String,
    pub auto_increment: bool,
    /// The key generator's next number.
    pub next: f64,
    rows: BTreeMap<Key, Row>,
    pub indexes: BTreeMap<String, Index>,
    bytes: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    value: Arc<[u8]>,
    /// Its entries in the store's indexes: (index, key).
    entries: Vec<(String, Key)>,
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Index {
    pub key_path: String,
    pub unique: bool,
    pub multi: bool,
    /// (index key, the row's key)
    rows: BTreeSet<(Key, Key)>,
}

impl Index {
    pub fn new(key_path: &str, unique: bool, multi: bool) -> Index {
        Index { key_path: key_path.into(), unique, multi, rows: BTreeSet::new() }
    }
}

/// Which keys: from and to, each with whether the end itself is left out.
#[derive(Default, Clone, Debug)]
pub struct Range {
    pub lower: Option<(Key, bool)>,
    pub upper: Option<(Key, bool)>,
}

impl Range {
    fn has(&self, k: &[u8]) -> bool {
        self.lower.as_ref().is_none_or(|(l, open)| if *open { k > &l[..] } else { k >= &l[..] }) && self.upper.as_ref().is_none_or(|(u, open)| if *open { k < &u[..] } else { k <= &u[..] })
    }
    /// No key can be in it.
    fn is_empty(&self) -> bool {
        matches!((&self.lower, &self.upper), (Some((l, lo)), Some((u, uo))) if l > u || (l == u && (*lo || *uo)))
    }
}

/// Why a row wasn't put.
#[derive(Debug, PartialEq)]
pub enum Refused {
    /// `add()` of a key that's there, or a unique index's key that is.
    Exists,
    Full,
}

/// How to take back one change.
#[derive(Debug, Clone)]
pub enum Undo {
    Row(String, Key, Option<Row>),
    Next(String, f64),
}

/// What a walk over a store or index is after.
pub struct Walk<'a> {
    pub range: &'a Range,
    pub backwards: bool,
    /// Only the first row for each index key.
    pub unique: bool,
    /// Go on after this (key, row key).
    pub after: Option<(Key, Key)>,
    pub limit: usize,
}

/// (key, row key, value)
pub type Found = (Key, Key, Arc<[u8]>);

impl Store {
    pub fn new(key_path: &str, auto_increment: bool) -> Store {
        Store { key_path: key_path.into(), auto_increment, next: 1.0, ..Default::default() }
    }

    fn take(&mut self, k: &[u8]) -> Option<Row> {
        let row = self.rows.remove(k)?;
        self.bytes -= k.len() + row.value.len();
        for (ix, ik) in &row.entries {
            if let Some(ix) = self.indexes.get_mut(ix) {
                ix.rows.remove(&(ik.clone(), k.to_vec()));
            }
        }
        Some(row)
    }

    fn place(&mut self, k: Key, row: Row) {
        for (ix, ik) in &row.entries {
            if let Some(ix) = self.indexes.get_mut(ix) {
                ix.rows.insert((ik.clone(), k.clone()));
            }
        }
        self.bytes += k.len() + row.value.len();
        self.rows.insert(k, row);
    }

    /// Whether a unique index already has `ik`, for a row other than `k`.
    fn taken(&self, ix: &str, ik: &Key, k: &[u8]) -> bool {
        self.indexes.get(ix).is_some_and(|x| x.unique && x.rows.range((ik.clone(), Vec::new())..).take_while(|(a, _)| a == ik).any(|(_, p)| p != k))
    }

    pub fn get(&self, k: &[u8]) -> Option<&Arc<[u8]>> {
        self.rows.get(k).map(|r| &r.value)
    }

    /// Adds an index's entry for a row there already (`createIndex`); false if the index is unique and has it.
    pub fn add_entry(&mut self, ix: &str, ik: Key, k: &[u8]) -> bool {
        if self.taken(ix, &ik, k) {
            return false;
        }
        if let (Some(x), Some(row)) = (self.indexes.get_mut(ix), self.rows.get_mut(k)) {
            x.rows.insert((ik.clone(), k.to_vec()));
            row.entries.push((ix.into(), ik));
        }
        true
    }

    pub fn delete_index(&mut self, ix: &str) {
        self.indexes.remove(ix);
        for r in self.rows.values_mut() {
            r.entries.retain(|(n, _)| n != ix);
        }
    }

    pub fn rename_index(&mut self, from: &str, to: &str) {
        if let Some(x) = self.indexes.remove(from) {
            self.indexes.insert(to.into(), x);
            for r in self.rows.values_mut() {
                for (n, _) in &mut r.entries {
                    if n == from {
                        *n = to.into();
                    }
                }
            }
        }
    }

    /// The rows a walk finds, in its order: of the store, or of one of its indexes.
    pub fn walk(&self, index: Option<&str>, w: &Walk) -> Vec<Found> {
        if w.range.is_empty() || w.limit == 0 {
            return Vec::new();
        }
        let from = w.range.lower.as_ref().map(|(k, _)| k.clone()).unwrap_or_default();
        let past = |k: &[u8]| w.range.upper.as_ref().is_some_and(|(u, _)| k > &u[..]);
        let Some(ix) = index else {
            let ok = |k: &Key| w.range.has(k) && w.after.as_ref().is_none_or(|(a, _)| if w.backwards { k < a } else { k > a });
            let found = |(k, r): (&Key, &Row)| (k.clone(), k.clone(), r.value.clone());
            return if w.backwards {
                let all = self.rows.range(from..);
                // (From the end of the range, or from where the walk is.)
                match w.after.as_ref().map(|a| &a.0).or(w.range.upper.as_ref().map(|u| &u.0)) {
                    Some(top) => self.rows.range(w.range.lower.as_ref().map(|l| l.0.clone()).unwrap_or_default().min(top.clone())..=top.clone()).rev().filter(|(k, _)| ok(k)).take(w.limit).map(found).collect(),
                    None => all.rev().filter(|(k, _)| ok(k)).take(w.limit).map(found).collect(),
                }
            } else {
                let start = w.after.as_ref().map(|a| a.0.clone()).filter(|a| *a > from).unwrap_or(from);
                self.rows.range(start..).take_while(|(k, _)| !past(k)).filter(|(k, _)| ok(k)).take(w.limit).map(found).collect()
            };
        };
        let Some(ix) = self.indexes.get(ix) else { return Vec::new() };
        let found = |(ik, k): &(Key, Key)| self.rows.get(k).map(|r| (ik.clone(), k.clone(), r.value.clone()));
        let start = match &w.after {
            Some(a) if !w.backwards && a.0 > from => (a.0.clone(), Vec::new()),
            _ => (from, Vec::new()),
        };
        let inside = ix.rows.range(start..).take_while(|(k, _)| !past(k)).filter(|(k, _)| w.range.has(k));
        let mut out: Vec<&(Key, Key)> = Vec::new();
        if w.unique {
            // The first row of each key, whichever way it goes.
            let mut firsts: Vec<&(Key, Key)> = Vec::new();
            for e in inside {
                if firsts.last().is_none_or(|l| l.0 != e.0) {
                    firsts.push(e);
                }
            }
            if w.backwards {
                firsts.reverse();
            }
            out.extend(firsts.into_iter().filter(|e| w.after.as_ref().is_none_or(|a| if w.backwards { e.0 < a.0 } else { e.0 > a.0 })).take(w.limit));
        } else if w.backwards {
            // From the end: of the range, or where the walk is. (No key starts with 0xff.)
            let end = w.after.clone().or_else(|| w.range.upper.as_ref().map(|(u, _)| (u.clone(), vec![0xff]))).unwrap_or((vec![0xff], Vec::new()));
            let low = w.range.lower.as_ref().map(|(k, _)| k.clone()).unwrap_or_default();
            if (&low, &Vec::new()) < (&end.0, &end.1) {
                out.extend(ix.rows.range((low, Vec::new())..end).rev().filter(|(k, _)| w.range.has(k)).take(w.limit));
            }
        } else {
            out.extend(inside.filter(|e| w.after.as_ref().is_none_or(|a| (&e.0, &e.1) > (&a.0, &a.1))).take(w.limit));
        }
        out.into_iter().filter_map(found).collect()
    }

    pub fn count(&self, index: Option<&str>, range: &Range) -> usize {
        if range.is_empty() {
            return 0;
        }
        let from = range.lower.as_ref().map(|(k, _)| k.clone()).unwrap_or_default();
        let past = |k: &[u8]| range.upper.as_ref().is_some_and(|(u, _)| k > &u[..]);
        match index {
            None if range.lower.is_none() && range.upper.is_none() => self.rows.len(),
            None => self.rows.range(from..).take_while(|(k, _)| !past(k)).filter(|(k, _)| range.has(k)).count(),
            Some(ix) => self.indexes.get(ix).map_or(0, |x| x.rows.range((from, Vec::new())..).take_while(|(k, _)| !past(k)).filter(|(k, _)| range.has(k)).count()),
        }
    }
}

impl SiteData {
    fn store(&mut self, db: &str, store: &str) -> Option<&mut Store> {
        self.databases.get_mut(db)?.stores.get_mut(store)
    }

    /// Puts a row (`add`: only if its key is new) with its index entries, noting in `undo` how to take it back.
    #[allow(clippy::too_many_arguments)]
    pub fn put(&mut self, db: &str, store: &str, k: Key, value: Vec<u8>, entries: Vec<(String, Key)>, add: bool, undo: &mut Vec<Undo>) -> Result<(), Refused> {
        let used: usize = self.databases.values().flat_map(|d| d.stores.values()).map(|s| s.bytes).sum();
        if used + value.len() > DB_QUOTA {
            return Err(Refused::Full);
        }
        let Some(s) = self.store(db, store) else { return Ok(()) };
        if (add && s.rows.contains_key(&k)) || entries.iter().any(|(ix, ik)| s.taken(ix, ik, &k)) {
            return Err(Refused::Exists);
        }
        let old = s.take(&k);
        undo.push(Undo::Row(store.into(), k.clone(), old));
        s.place(k, Row { value: value.into(), entries });
        self.dirty = true;
        Ok(())
    }

    pub fn delete(&mut self, db: &str, store: &str, range: &Range, undo: &mut Vec<Undo>) {
        let Some(s) = self.store(db, store) else { return };
        let gone: Vec<Key> = s.walk(None, &Walk { range, backwards: false, unique: false, after: None, limit: usize::MAX }).into_iter().map(|f| f.0).collect();
        for k in gone {
            let old = s.take(&k);
            undo.push(Undo::Row(store.into(), k, old));
        }
        self.dirty = true;
    }

    pub fn set_next(&mut self, db: &str, store: &str, next: f64, undo: &mut Vec<Undo>) {
        if let Some(s) = self.store(db, store) {
            undo.push(Undo::Next(store.into(), s.next));
            s.next = next;
            self.dirty = true;
        }
    }

    /// Takes changes back, the last first.
    pub fn undo(&mut self, db: &str, changes: Vec<Undo>) {
        for u in changes.into_iter().rev() {
            match u {
                Undo::Row(store, k, old) => {
                    if let Some(s) = self.store(db, &store) {
                        s.take(&k);
                        if let Some(r) = old {
                            s.place(k, r);
                        }
                    }
                }
                Undo::Next(store, n) => {
                    if let Some(s) = self.store(db, &store) {
                        s.next = n;
                    }
                }
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.local.is_empty() && self.databases.is_empty()
    }

    // ------------------------------------------------------------ on disk

    /// All of it as bytes, for [`SiteData::load`].
    pub fn save(&self) -> Vec<u8> {
        let mut o = Out(b"VSD1".to_vec());
        o.n(self.local.map.len());
        for (k, v) in &self.local.map {
            o.b(k.as_bytes());
            o.b(v.as_bytes());
        }
        o.n(self.databases.len());
        for (name, d) in &self.databases {
            o.b(name.as_bytes());
            o.n(d.version as usize);
            o.n(d.stores.len());
            for (name, s) in &d.stores {
                o.b(name.as_bytes());
                o.b(s.key_path.as_bytes());
                o.n(s.auto_increment as usize);
                o.0.extend_from_slice(&s.next.to_bits().to_le_bytes());
                o.n(s.indexes.len());
                for (name, x) in &s.indexes {
                    o.b(name.as_bytes());
                    o.b(x.key_path.as_bytes());
                    o.n(x.unique as usize | (x.multi as usize) << 1);
                }
                o.n(s.rows.len());
                for (k, r) in &s.rows {
                    o.b(k);
                    o.b(&r.value);
                    o.n(r.entries.len());
                    for (ix, ik) in &r.entries {
                        o.b(ix.as_bytes());
                        o.b(ik);
                    }
                }
            }
        }
        o.0
    }

    /// What [`SiteData::save`] wrote; None if it's damaged.
    pub fn load(bytes: &[u8]) -> Option<SiteData> {
        let mut i = In(bytes.strip_prefix(b"VSD1")?);
        let mut d = SiteData::default();
        for _ in 0..i.n()? {
            let (k, v) = (i.s()?, i.s()?);
            d.local.set(&k, &v);
        }
        for _ in 0..i.n()? {
            let name = i.s()?;
            let mut db = Database { version: i.n()? as u64, ..Default::default() };
            for _ in 0..i.n()? {
                let name = i.s()?;
                let mut s = Store::new(&i.s()?, i.n()? != 0);
                s.next = f64::from_bits(u64::from_le_bytes(i.take(8)?.try_into().ok()?));
                for _ in 0..i.n()? {
                    let (name, key_path, flags) = (i.s()?, i.s()?, i.n()?);
                    s.indexes.insert(name, Index { key_path, unique: flags & 1 != 0, multi: flags & 2 != 0, rows: BTreeSet::new() });
                }
                for _ in 0..i.n()? {
                    let (k, value) = (i.b()?.to_vec(), Arc::from(i.b()?));
                    let mut entries = Vec::new();
                    for _ in 0..i.n()? {
                        entries.push((i.s()?, i.b()?.to_vec()));
                    }
                    s.place(k, Row { value, entries });
                }
                db.stores.insert(name, s);
            }
            d.databases.insert(name, db);
        }
        i.0.is_empty().then_some(d)
    }
}

struct Out(Vec<u8>);

impl Out {
    fn n(&mut self, mut n: usize) {
        while n >= 0x80 {
            self.0.push(n as u8 | 0x80);
            n >>= 7;
        }
        self.0.push(n as u8);
    }
    fn b(&mut self, b: &[u8]) {
        self.n(b.len());
        self.0.extend_from_slice(b);
    }
}

struct In<'a>(&'a [u8]);

impl<'a> In<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn n(&mut self) -> Option<usize> {
        let (mut n, mut shift) = (0usize, 0);
        loop {
            let b = self.take(1)?[0];
            n |= ((b & 0x7f) as usize).checked_shl(shift)?;
            if b & 0x80 == 0 {
                return Some(n);
            }
            shift += 7;
        }
    }
    fn b(&mut self) -> Option<&'a [u8]> {
        let n = self.n()?;
        self.take(n)
    }
    fn s(&mut self) -> Option<String> {
        String::from_utf8(self.b()?.to_vec()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(s: &Store, ix: Option<&str>, w: Walk) -> String {
        s.walk(ix, &w).iter().map(|(k, p, v)| format!("{}{}{}", String::from_utf8_lossy(k), String::from_utf8_lossy(p), String::from_utf8_lossy(v))).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn rows_indexes_and_undo() {
        let mut d = SiteData::default();
        let mut s = Store::new("null", true);
        s.indexes.insert("c".into(), Index { key_path: "\"c\"".into(), unique: false, ..Default::default() });
        s.indexes.insert("u".into(), Index { key_path: "\"u\"".into(), unique: true, ..Default::default() });
        d.databases.entry("db".into()).or_default().stores.insert("s".into(), s);
        let mut undo = Vec::new();
        let put = |d: &mut SiteData, k: &str, v: &str, c: &str, u: &str, add: bool, undo: &mut Vec<Undo>| {
            d.put("db", "s", k.into(), v.into(), vec![("c".into(), c.into()), ("u".into(), u.into())], add, undo)
        };
        for (k, v, c, u) in [("1", "x", "b", "p"), ("2", "y", "a", "q"), ("3", "z", "b", "r")] {
            put(&mut d, k, v, c, u, true, &mut undo).unwrap();
        }
        assert_eq!(put(&mut d, "2", "n", "a", "s", true, &mut undo), Err(Refused::Exists));
        assert_eq!(put(&mut d, "4", "n", "a", "p", false, &mut undo), Err(Refused::Exists), "unique");
        let any = Range::default();
        let w = |backwards, unique, after: Option<(&str, &str)>| Walk { range: &any, backwards, unique, after: after.map(|(a, b)| (a.into(), b.into())), limit: 9 };
        {
            let s = &d.databases["db"].stores["s"];
            assert_eq!(all(s, None, w(false, false, None)), "11x 22y 33z");
            assert_eq!(all(s, None, w(true, false, Some(("3", "3")))), "22y 11x");
            assert_eq!(all(s, Some("c"), w(false, false, None)), "a2y b1x b3z");
            assert_eq!(all(s, Some("c"), w(false, false, Some(("b", "1")))), "b3z");
            assert_eq!(all(s, Some("c"), w(true, false, None)), "b3z b1x a2y");
            assert_eq!(all(s, Some("c"), w(true, true, None)), "b1x a2y");
            assert_eq!(all(s, Some("c"), w(false, true, Some(("a", "2")))), "b1x");
            let r = Range { lower: Some(("1".into(), true)), upper: Some(("3".into(), false)) };
            assert_eq!((s.count(None, &r), s.count(Some("c"), &Range { lower: Some(("b".into(), false)), upper: None }), s.count(None, &any)), (2, 2, 3));
            let none = Range { lower: Some(("3".into(), false)), upper: Some(("1".into(), false)) };
            assert_eq!((s.count(None, &none), all(s, None, Walk { range: &none, ..w(false, false, None) })), (0, String::new()));
        }
        // Saved and read back the same.
        d.local.set("a", "1");
        let back = SiteData::load(&d.save()).unwrap();
        assert_eq!((&back.databases, &back.local), (&d.databases, &d.local));
        assert!(SiteData::load(&d.save()[..40]).is_none());
        // A transaction taken back.
        let before = d.databases.clone();
        let mut undo = Vec::new();
        put(&mut d, "1", "changed", "z", "q2", false, &mut undo).unwrap();
        d.delete("db", "s", &Range { lower: Some(("2".into(), false)), upper: None }, &mut undo);
        d.set_next("db", "s", 9.0, &mut undo);
        assert_eq!(all(&d.databases["db"].stores["s"], Some("c"), w(false, false, None)), "z1changed");
        d.undo("db", undo);
        assert_eq!(d.databases, before);
    }

    #[test]
    fn local_quota() {
        let mut l = Local::default();
        assert!(l.set("k", &"x".repeat(LOCAL_QUOTA - 1)) && !l.set("j", "y") && l.set("k", "small") && l.set("j", "y"));
        assert!(l.remove("k") && !l.remove("k") && l.key(0) == Some("j") && l.key(1).is_none());
        l.clear();
        assert_eq!((l.bytes, l.len()), (0, 0));
    }
}
