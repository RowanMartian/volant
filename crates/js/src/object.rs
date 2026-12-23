//! Objects: how their properties are laid out, and finding them fast.
//!
//! Objects with the same properties, added in the same order to the same
//! prototype, share a [`Shape`]: the names, their places and their flags. An
//! object itself holds only the values. Each shape has a number, so code that
//! has read a property once (an [`Ic`]) finds it again by comparing one number.
//!
//! Shapes grow from a root kept with each prototype, so an object's shape says
//! what its prototype is too. Where a name is found up the chain, the
//! cache also holds an epoch: it moves on whenever an object that such a cache
//! went through (as a prototype) gains, loses or redefines a property.
//!
//! An object that's used as a table (many names, or names taken away) has a
//! shape of its own, changed in place. Its number is new after each change
//! and given only when a cache asks.

use crate::interp::{is_index, key_eq, FxBuild, Kind, Obj, Value};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

const _: () = assert!(std::mem::size_of::<Value>() == 16);
const _: () = assert!(std::mem::size_of::<Slot>() == 16);

#[derive(Clone)]
pub enum Slot {
    Data(Value),
    Accessor(Rc<Accessor>),
}

/// A getter and a setter (functions, so objects).
pub struct Accessor {
    pub get: Option<Obj>,
    pub set: Option<Obj>,
}

impl Slot {
    /// An accessor from getter and setter values (anything but an object counts as none).
    pub fn accessor(get: Option<Value>, set: Option<Value>) -> Slot {
        let obj = |v: Option<Value>| match v {
            Some(Value::Obj(o)) => Some(o),
            _ => None,
        };
        Slot::Accessor(Rc::new(Accessor { get: obj(get), set: obj(set) }))
    }
}

/// Left out of `Object.keys` and `for in` (defineProperty's default).
pub(crate) const HIDDEN: u8 = 1;
/// Can't be assigned to (a global `const`, or a frozen property).
pub(crate) const READONLY: u8 = 2;
/// Can't be deleted or redefined (defineProperty's default, and sealed objects').
pub(crate) const NOCONFIG: u8 = 4;
/// A place whose property was deleted (skipped, and cleared out in time).
const DEAD: u8 = 8;

/// [`Object::lock`]: how far an object has been locked down.
pub const NON_EXTENSIBLE: u8 = 1;
pub const SEALED: u8 = 2;
pub const FROZEN: u8 = 3;

/// Shapes with more names than this find them by hash.
const LINEAR: usize = 8;
/// Objects with more properties than this have a shape of their own.
const MAX_SHARED: usize = 64;
/// So does the next object once this many shapes have grown from one.
const MAX_NEXT: usize = 48;
/// How many shared shapes a thread makes in all (pages that use objects as
/// tables would make them without end).
const MAX_SHAPES: u32 = 150_000;
/// A prototype that has changed this often under caches isn't cached through any more.
const MAX_CHURN: u8 = 100;

struct Name {
    name: Rc<str>,
    flags: u8,
}

type Index = HashMap<Rc<str>, u32, FxBuild>;

pub struct Shape {
    id: u32,
    names: Vec<Name>,
    /// By name, once there are more than a few and one is looked for.
    index: OnceCell<Index>,
    /// The shapes with one more name, for the objects that got it next.
    next: RefCell<Vec<(Rc<str>, u8, Rc<Shape>)>>,
}

impl Shape {
    fn new(id: u32, names: Vec<Name>) -> Shape {
        Shape { id, names, index: OnceCell::new(), next: RefCell::new(Vec::new()) }
    }

    fn find(&self, k: &str) -> Option<usize> {
        if self.names.len() <= LINEAR {
            // (Mostly the very same string, so all are tried for that first.)
            return self
                .names
                .iter()
                .position(|e| std::ptr::eq(e.name.as_ptr(), k.as_ptr()) && e.name.len() == k.len() && e.flags & DEAD == 0)
                .or_else(|| self.names.iter().position(|e| key_eq(&e.name, k) && e.flags & DEAD == 0));
        }
        let index = self.index.get_or_init(|| {
            let mut ix = Index::with_capacity_and_hasher(self.names.len() * 2, FxBuild);
            ix.extend(self.names.iter().enumerate().filter(|(_, e)| e.flags & DEAD == 0).map(|(i, e)| (e.name.clone(), i as u32)));
            ix
        });
        index.get(k).map(|&i| i as usize)
    }

    /// The shape with `name` added, if it's shared (None: the object should have its own).
    fn with(&self, name: &Rc<str>, flags: u8) -> Option<Rc<Shape>> {
        let mut next = self.next.borrow_mut();
        let same = |n: &Rc<str>, f: u8| f == flags && key_eq(n, name);
        if let Some(k) = next.iter().position(|(n, f, _)| same(n, *f)) {
            return Some(next[k].2.clone());
        }
        if self.names.len() >= MAX_SHARED || next.len() >= MAX_NEXT {
            return None;
        }
        let made = SHAPES.with(|s| s.replace(s.get() + 1));
        if made > MAX_SHAPES {
            return None;
        }
        let mut names = Vec::with_capacity(self.names.len() + 1);
        names.extend(self.names.iter().map(|e| Name { name: e.name.clone(), flags: e.flags }));
        names.push(Name { name: name.clone(), flags });
        let s = Rc::new(Shape::new(new_id(), names));
        next.push((name.clone(), flags, s.clone()));
        Some(s)
    }

    /// How many properties objects of this shape have.
    pub fn len(&self) -> usize {
        self.names.len()
    }
}

thread_local! {
    static IDS: Cell<u32> = const { Cell::new(1) };
    static SHAPES: Cell<u32> = const { Cell::new(0) };
    static EPOCH: Cell<u32> = const { Cell::new(1) };
    static WATCHED: Cell<u32> = const { Cell::new(1) };
    static WRITTEN: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    /// The root shapes of objects with no prototype.
    static NO_PROTO: Roots = Roots::default();
}

fn new_id() -> u32 {
    IDS.with(|i| {
        let id = i.get();
        // (0 and MAX mean something else; after four billion the numbers start over.)
        i.set(if id >= u32::MAX - 1 { 1 } else { id + 1 });
        id
    })
}

/// The numbers of the watched objects written to since they were last taken, those that
/// `mine` says are the caller's; the others stay for whoever watches them.
pub fn take_written(mut mine: impl FnMut(u32) -> bool) -> Vec<u32> {
    WRITTEN.with(|w| {
        let mut w = w.borrow_mut();
        if w.is_empty() {
            return Vec::new();
        }
        let (mut out, rest): (Vec<u32>, Vec<u32>) = std::mem::take(&mut *w).into_iter().partition(|&n| mine(n));
        *w = rest;
        out.sort_unstable();
        out.dedup();
        out
    })
}

pub(crate) fn epoch() -> u32 {
    EPOCH.with(Cell::get)
}

/// This thread's epoch, for code that checks it often (see the module's notes).
pub(crate) fn epoch_cell() -> *const Cell<u32> {
    EPOCH.with(|e| e as *const Cell<u32>)
}

/// The root shapes for objects with some prototype: ordinary ones', and those of arrays
/// and the like (whose `length` isn't among their properties, so no cache may mix them up).
#[derive(Default)]
struct Roots([OnceCell<Rc<Shape>>; 2]);

impl Roots {
    fn get(&self, exotic: bool) -> Rc<Shape> {
        self.0[exotic as usize].get_or_init(|| Rc::new(Shape::new(new_id(), Vec::new()))).clone()
    }
}

/// What an object keeps once it's a prototype.
#[derive(Default)]
struct AsProto {
    roots: Roots,
    /// How often it changed while caches went through it.
    churn: Cell<u8>,
}

pub struct Object {
    /// The number of its shape (0: a shape of its own that hasn't been given one).
    id: Cell<u32>,
    /// Not 0: its host wants to know of changes to its properties ([`Object::watch`]).
    watched: u32,
    shape: Rc<Shape>,
    /// The properties' values, in the shape's order.
    slots: Vec<Slot>,
    proto: Option<Obj>,
    as_proto: OnceCell<Box<AsProto>>,
    pub kind: Kind,
    /// 0, or [`NON_EXTENSIBLE`], [`SEALED`] or [`FROZEN`] (`Object.freeze` and
    /// friends); for an array, its elements are locked to the same degree.
    pub lock: u8,
    /// An array whose `length` was made read-only: it can't grow or shrink.
    pub fixed_len: bool,
    /// A function's `arguments`: kept as an array inside (so indexing and the
    /// array methods stay fast), but not an Array to scripts (`Array.isArray`,
    /// `concat`, JSON and `Object.prototype.toString` see an ordinary object).
    pub arguments: bool,
    /// An array the host keeps up to date with something else (a DOM list):
    /// [`Interp::freshen`](crate::Interp) is called before it's read.
    pub live: bool,
    /// Its shape is its own, to change in place.
    own: bool,
    /// Caches go through it, as a prototype.
    cached: Cell<bool>,
    /// How many of its places are [`DEAD`].
    dead: u32,
}

fn exotic(kind: &Kind) -> bool {
    !matches!(kind, Kind::Plain | Kind::Function(_) | Kind::Error)
}

fn root(proto: &Option<Obj>, exotic: bool) -> Option<Rc<Shape>> {
    match proto {
        None => Some(NO_PROTO.with(|r| r.get(exotic))),
        Some(p) => p.try_borrow().ok().map(|p| p.as_proto.get_or_init(Default::default).roots.get(exotic)),
    }
}

impl Object {
    pub fn new(proto: Option<Obj>, kind: Kind) -> Self {
        let shared = root(&proto, exotic(&kind));
        // (A prototype being changed right now can't be asked for its root.)
        let own = shared.is_none();
        let shape = shared.unwrap_or_else(|| Rc::new(Shape::new(0, Vec::new())));
        Object {
            id: Cell::new(shape.id),
            watched: 0,
            shape,
            slots: Vec::new(),
            proto,
            as_proto: OnceCell::new(),
            kind,
            lock: 0,
            fixed_len: false,
            arguments: false,
            live: false,
            own,
            cached: Cell::new(false),
            dead: 0,
        }
    }

    /// Asks for changes to its properties to be listed (as they are from the start) by the
    /// number this returns, in what [`take_written`] gives.
    pub fn watch(&mut self) -> u32 {
        if self.watched == 0 {
            self.watched = WATCHED.with(|w| w.replace(w.get() + 1));
        }
        self.wrote();
        self.watched
    }

    /// The number [`watch`](Self::watch) gave it (0 if it wasn't asked).
    pub fn watched(&self) -> u32 {
        self.watched
    }

    #[inline(always)]
    fn wrote(&mut self) {
        if self.watched != 0 {
            self.note_written();
        }
    }

    #[cold]
    fn note_written(&mut self) {
        WRITTEN.with(|w| {
            let mut w = w.borrow_mut();
            if w.last() != Some(&self.watched) {
                w.push(self.watched);
            }
        });
    }

    #[inline]
    pub fn proto(&self) -> &Option<Obj> {
        &self.proto
    }

    pub fn set_proto(&mut self, p: Option<Obj>) {
        let same = match (&self.proto, &p) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.proto = p;
        self.restructured();
        if self.own {
            self.id.set(0);
            return;
        }
        // The same names, from the new prototype's root.
        let mut s = root(&self.proto, exotic(&self.kind));
        for n in &self.shape.names {
            s = s.and_then(|s| s.with(&n.name, n.flags));
        }
        match s {
            Some(s) => {
                self.id.set(s.id);
                self.shape = s;
            }
            None => {
                self.make_own();
            }
        }
    }

    /// Makes room for `n` properties.
    pub(crate) fn expect(&mut self, n: usize) {
        self.slots.reserve_exact(n);
    }

    /// Its shape's number, for a cache to go by; 0 if there may be none.
    pub(crate) fn cache_id(&self) -> u32 {
        if matches!(self.kind, Kind::Proxy(..)) {
            return 0;
        }
        if self.id.get() == 0 {
            self.id.set(new_id());
        }
        self.id.get()
    }

    /// Marks it as a prototype caches go through; false if it changes too often for that.
    fn cache_through(&self) -> bool {
        if matches!(self.kind, Kind::Proxy(..)) || self.as_proto.get().is_some_and(|p| p.churn.get() >= MAX_CHURN) {
            return false;
        }
        self.cached.set(true);
        true
    }

    /// Its properties' names, places or flags are changing: caches that go through it end.
    #[inline]
    fn restructured(&mut self) {
        if self.cached.get() {
            self.end_caches();
        }
    }

    #[cold]
    fn end_caches(&mut self) {
        self.cached.set(false);
        let p = self.as_proto.get_or_init(Default::default);
        p.churn.set(p.churn.get().saturating_add(1));
        EPOCH.with(|e| e.set(e.get().wrapping_add(1)));
    }

    /// Its shape, to change: a copy of its own if it was shared.
    fn make_own(&mut self) -> &mut Shape {
        if !self.own {
            let names = self.shape.names.iter().map(|e| Name { name: e.name.clone(), flags: e.flags }).collect();
            self.shape = Rc::new(Shape::new(0, names));
            self.own = true;
        }
        self.id.set(0);
        Rc::get_mut(&mut self.shape).expect("an object's own shape is held by nothing else")
    }

    /// An Array exotic object (what `Array.isArray` answers).
    #[inline]
    pub fn is_array(&self) -> bool {
        matches!(self.kind, Kind::Array(_)) && !self.arguments
    }

    fn flags(&self, i: usize) -> u8 {
        self.shape.names[i].flags
    }
    fn set_flag(&mut self, k: &str, flag: u8, on: bool) {
        if let Some(i) = self.find(k) {
            let was = self.flags(i);
            let now = if on { was | flag } else { was & !flag };
            if was != now {
                self.restructured();
                self.make_own().names[i].flags = now;
            }
        }
    }

    /// Own property `k` and whether it's read-only (one lookup).
    pub fn get_own_flagged(&self, k: &str) -> Option<(&Slot, bool)> {
        self.find(k).map(|i| (&self.slots[i], self.flags(i) & READONLY != 0))
    }
    /// Whether own property `k` (if there is one) can't be assigned to.
    pub fn is_readonly(&self, k: &str) -> bool {
        self.find(k).map(|i| self.flags(i) & READONLY != 0).unwrap_or(false)
    }
    /// Whether own property `k` (if there is one) can be deleted and redefined.
    pub fn is_configurable(&self, k: &str) -> bool {
        self.find(k).map(|i| self.flags(i) & NOCONFIG == 0).unwrap_or(true)
    }
    pub fn set_configurable(&mut self, k: &str, yes: bool) {
        self.set_flag(k, NOCONFIG, !yes);
    }
    pub fn set_readonly(&mut self, k: &str, yes: bool) {
        self.set_flag(k, READONLY, yes);
    }
    /// Marks an own property enumerable or not.
    pub fn set_enumerable(&mut self, k: &str, yes: bool) {
        self.set_flag(k, HIDDEN, !yes);
    }
    /// Makes every own property non-enumerable (as built-ins' all are).
    pub fn hide_all_props(&mut self) {
        if self.shape.names.iter().all(|e| e.flags & HIDDEN != 0) {
            return;
        }
        self.restructured();
        for e in &mut self.make_own().names {
            e.flags |= HIDDEN;
        }
    }
    pub fn is_enumerable(&self, k: &str) -> bool {
        self.find(k).map(|i| self.flags(i) & HIDDEN == 0).unwrap_or(true)
    }
    /// `Object.preventExtensions`, `seal` or `freeze` (by `level`). Internal
    /// slots (keys starting with a NUL, symbols aside) stay as they are.
    pub fn lock_down(&mut self, level: u8) {
        self.lock = self.lock.max(level);
        if level < SEALED {
            return;
        }
        self.restructured();
        let data: Vec<bool> = self.slots.iter().map(|s| matches!(s, Slot::Data(_))).collect();
        for (e, data) in self.make_own().names.iter_mut().zip(data) {
            if e.name.starts_with('\0') && !e.name.starts_with("\0@") {
                continue;
            }
            e.flags |= NOCONFIG;
            if level >= FROZEN && data {
                e.flags |= READONLY;
            }
        }
    }
    /// `Object.isSealed` (`level` [`SEALED`]) or `isFrozen` ([`FROZEN`]).
    pub fn is_locked(&self, level: u8) -> bool {
        if self.lock == 0 {
            return false;
        }
        let elements = match &self.kind {
            // An array's length stays writable until it is frozen.
            Kind::Array(_) if level >= FROZEN => self.lock >= FROZEN,
            Kind::Array(a) => a.is_empty() || self.lock >= level,
            Kind::Typed(t) if !t.data_view => t.len == 0 || level < FROZEN,
            _ => true,
        };
        elements
            && self.each().filter(|(e, _)| !e.name.starts_with('\0') || e.name.starts_with("\0@")).all(|(e, s)| {
                e.flags & NOCONFIG != 0 && (level < FROZEN || e.flags & READONLY != 0 || !matches!(s, Slot::Data(_)))
            })
    }

    /// Where the own property `k` is.
    #[inline]
    pub fn find(&self, k: &str) -> Option<usize> {
        if self.shape.names.is_empty() {
            return None;
        }
        self.shape.find(k)
    }
    #[inline]
    pub fn slot_at(&self, i: usize) -> &Slot {
        &self.slots[i]
    }
    #[inline]
    pub fn slot_at_mut(&mut self, i: usize) -> &mut Slot {
        self.wrote();
        &mut self.slots[i]
    }
    pub fn readonly_at(&self, i: usize) -> bool {
        self.flags(i) & READONLY != 0
    }
    pub fn len(&self) -> usize {
        self.slots.len() - self.dead as usize
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Its properties, less the deleted ones' places.
    fn each(&self) -> impl Iterator<Item = (&Name, &Slot)> {
        self.shape.names.iter().zip(&self.slots).filter(|(e, _)| e.flags & DEAD == 0)
    }
    /// Every own property key in order, internals (`\0…`) included.
    pub fn raw_keys(&self) -> Vec<Rc<str>> {
        self.each().map(|(e, _)| e.name.clone()).collect()
    }
    /// Every own key, enumerable or not (hidden internals excepted).
    pub fn all_keys(&self) -> Vec<Rc<str>> {
        let mut out: Vec<Rc<str>> = match &self.kind {
            Kind::Array(a) => (0..a.len()).map(|i| i.to_string().into()).collect(),
            Kind::Typed(t) if !t.data_view => (0..t.len).map(|i| i.to_string().into()).collect(),
            _ => Vec::new(),
        };
        let start = out.len();
        out.extend(self.each().filter(|(e, _)| !e.name.starts_with('\0')).map(|(e, _)| e.name.clone()));
        indices_first(&mut out, start);
        if matches!(self.kind, Kind::Array(_)) {
            out.push("length".into());
        }
        out
    }
    pub fn get_own(&self, k: &str) -> Option<&Slot> {
        self.find(k).map(|i| &self.slots[i])
    }
    fn push(&mut self, name: Rc<str>, slot: Slot, flags: u8) -> usize {
        self.wrote();
        self.restructured();
        let at = self.slots.len();
        if !self.own {
            if let Some(s) = self.shape.with(&name, flags) {
                self.id.set(s.id);
                self.shape = s;
                self.slots.push(slot);
                return at;
            }
        }
        let shape = self.make_own();
        if let Some(ix) = shape.index.get_mut() {
            ix.insert(name.clone(), at as u32);
        }
        shape.names.push(Name { name, flags });
        self.slots.push(slot);
        at
    }
    /// Adds a data property the object is known not to have.
    pub fn append(&mut self, k: Rc<str>, v: Value) {
        debug_assert!(self.find(&k).is_none());
        self.push(k, Slot::Data(v), 0);
    }
    pub fn set_own(&mut self, k: &str, v: Value) {
        self.wrote();
        match self.find(k) {
            Some(i) => self.slots[i] = Slot::Data(v),
            None => {
                let flags = self.lazy_hidden(k);
                self.push(k.into(), Slot::Data(v), flags);
            }
        }
    }
    /// A function's `prototype`, `name` and `length` are made lazily, but
    /// they're never enumerable, even when assigned before first read.
    fn lazy_hidden(&self, k: &str) -> u8 {
        if matches!(self.kind, Kind::Function(_)) && matches!(k, "prototype" | "name" | "length") { HIDDEN } else { 0 }
    }
    /// Like [`set_own`](Self::set_own) with a key already shared; where it went.
    pub fn set_own_rc(&mut self, k: &Rc<str>, v: Value) -> usize {
        self.wrote();
        match self.find(k) {
            Some(i) => {
                self.slots[i] = Slot::Data(v);
                i
            }
            None => {
                let flags = self.lazy_hidden(k);
                self.push(k.clone(), Slot::Data(v), flags)
            }
        }
    }
    /// A non-enumerable own data property (methods, internals).
    pub fn set_hidden(&mut self, k: &str, v: Value) {
        match self.find(k) {
            Some(i) => {
                self.slots[i] = Slot::Data(v);
                self.set_flag(k, HIDDEN, true);
            }
            None => {
                self.push(k.into(), Slot::Data(v), HIDDEN);
            }
        }
    }
    pub fn set_slot(&mut self, k: &str, s: Slot) {
        self.wrote();
        match self.find(k) {
            Some(i) => {
                if matches!(s, Slot::Accessor(_)) {
                    // (A setter takes over writes that a cache may think add a property.)
                    self.restructured();
                }
                self.slots[i] = s
            }
            None => {
                self.push(k.into(), s, 0);
            }
        }
    }
    pub fn delete(&mut self, k: &str) -> bool {
        self.wrote();
        if let Some(i) = self.find(k) {
            self.restructured();
            let last = i + 1 == self.slots.len();
            let shape = self.make_own();
            if let Some(ix) = shape.index.get_mut() {
                ix.remove(k);
            }
            if last {
                shape.names.pop();
                self.slots.pop();
                return true;
            }
            // Its place stays, empty, so the others keep theirs; many such are cleared out together.
            shape.names[i] = Name { name: "".into(), flags: DEAD };
            self.slots[i] = Slot::Data(Value::Undefined);
            self.dead += 1;
            if self.dead as usize > 16 && self.dead as usize * 2 > self.slots.len() {
                let keep: Vec<bool> = self.shape.names.iter().map(|e| e.flags & DEAD == 0).collect();
                let mut k = keep.iter();
                self.slots.retain(|_| *k.next().expect("a flag each"));
                let shape = self.make_own();
                shape.names.retain(|e| e.flags & DEAD == 0);
                shape.index.take();
                self.dead = 0;
            }
        }
        true
    }
    /// Own enumerable keys, in order (array indices first).
    pub fn own_keys(&self) -> Vec<Rc<str>> {
        let mut out: Vec<Rc<str>> = match &self.kind {
            Kind::Array(a) => (0..a.len()).map(|i| i.to_string().into()).collect(),
            Kind::Boxed(Value::Str(s)) => (0..s.chars().count()).map(|i| i.to_string().into()).collect(),
            Kind::Typed(t) if !t.data_view => (0..t.len).map(|i| i.to_string().into()).collect(),
            _ => Vec::new(),
        };
        let start = out.len();
        out.reserve(self.slots.len());
        out.extend(self.each().filter(|(e, _)| e.flags & HIDDEN == 0 && !e.name.starts_with('\0')).map(|(e, _)| e.name.clone()));
        indices_first(&mut out, start);
        out
    }
    /// Its enumerable own keys as values, in order.
    pub(crate) fn key_values(&self) -> Vec<Value> {
        if exotic(&self.kind) || self.shape.names.iter().any(|e| is_index(&e.name)) {
            return self.own_keys().into_iter().map(|k| Value::Str(k.into())).collect();
        }
        self.shape.names.iter().filter(|e| e.flags & (HIDDEN | DEAD) == 0 && !e.name.starts_with('\0')).map(|e| Value::Str(e.name.clone().into())).collect()
    }

    /// Whether assigning to it is just putting values in it, as long as its prototype
    /// has no say.
    pub(crate) fn assignable(&self) -> bool {
        matches!(self.kind, Kind::Plain) && self.lock == 0 && self.all_data() && !self.shape.names.iter().any(|e| e.flags & READONLY != 0)
    }

    /// Its enumerable own keys, each with its place in the object (for [`value_at`](Self::value_at)).
    pub(crate) fn placed_keys(&self) -> Vec<(Rc<str>, usize)> {
        if exotic(&self.kind) {
            return self.own_keys().into_iter().map(|k| (k, usize::MAX)).collect();
        }
        let shown = |e: &Name| e.flags & (HIDDEN | DEAD) == 0 && !e.name.starts_with('\0');
        let mut out: Vec<(Rc<str>, usize)> = self.shape.names.iter().enumerate().filter(|(_, e)| shown(e)).map(|(at, e)| (e.name.clone(), at)).collect();
        if out.iter().any(|(k, _)| is_index(k)) {
            out.sort_by_key(|(k, _)| if is_index(k) { (0, k.parse::<u64>().unwrap_or(0)) } else { (1, 0) });
        }
        out
    }

    /// Whether none of its properties has a getter or a setter.
    pub(crate) fn all_data(&self) -> bool {
        !self.slots.iter().any(|s| matches!(s, Slot::Accessor(_)))
    }

    /// The value of `k` if it's still at the place [`placed_keys`](Self::placed_keys) gave.
    #[inline]
    pub(crate) fn value_at(&self, at: usize, k: &Rc<str>) -> Option<&Value> {
        match (self.shape.names.get(at), self.slots.get(at)) {
            (Some(e), Some(Slot::Data(v))) if e.flags & DEAD == 0 && Rc::ptr_eq(&e.name, k) => Some(v),
            _ => None,
        }
    }

    /// Copies the enumerable properties of `src` (symbols too) that aren't in `except`;
    /// false, having done nothing, if that takes calling getters or the like.
    pub(crate) fn copy_from(&mut self, src: &Object, except: &[&str]) -> bool {
        if exotic(&src.kind) || exotic(&self.kind) || src.slots.iter().any(|s| matches!(s, Slot::Accessor(_))) {
            return false;
        }
        let fresh = self.slots.is_empty() && !self.own && !src.own && except.is_empty() && self.lock == 0;
        let same_root = match (&self.proto, &src.proto) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            _ => false,
        };
        self.wrote();
        if fresh && same_root && src.shape.names.iter().all(|e| e.flags == 0) && !self.cached.get() {
            self.shape = src.shape.clone();
            self.id.set(self.shape.id);
            self.slots = src.slots.clone();
            return true;
        }
        self.slots.reserve(src.slots.len());
        for (e, s) in src.each() {
            let Slot::Data(v) = s else { continue };
            let internal = e.name.starts_with('\0') && !e.name.starts_with("\0@");
            if e.flags & HIDDEN == 0 && !internal && !except.contains(&&*e.name) {
                self.set_own_rc(&e.name, v.clone());
            }
        }
        true
    }

    /// The own properties, in order (for copying).
    pub fn entries(&self) -> impl Iterator<Item = (&Rc<str>, &Slot, bool)> {
        self.each().map(|(e, s)| (&e.name, s, e.flags & HIDDEN == 0))
    }
}

/// Puts integer keys first, ascending, as OrdinaryOwnPropertyKeys does.
fn indices_first(keys: &mut [Rc<str>], start: usize) {
    let tail = &mut keys[start..];
    if tail.iter().any(|k| is_index(k)) {
        tail.sort_by_key(|k| if is_index(k) { (0, k.parse::<u64>().unwrap_or(0)) } else { (1, 0) });
    }
}

// ------------------------------------------------------------------ caches

/// Remembers, at one place in the code, where a property was found last time.
pub struct Ic {
    /// The shape it was found from; `u32::MAX` for none yet.
    id: Cell<u32>,
    epoch: Cell<u32>,
    /// The object up the chain that has it (null: the object itself). It's alive as long as
    /// the epoch is the one above: the shape leads to it.
    holder: Cell<*const RefCell<Object>>,
    at: Cell<u32>,
    what: Cell<u8>,
    /// For a write that adds the property: the shape it leads to.
    grown: RefCell<Option<Rc<Shape>>>,
}

/// [`Ic::what`]: a read; a write to a property that's there; a write that adds it.
const READ: u8 = 0;
const WRITE: u8 = 1;
const ADD: u8 = 2;

impl Default for Ic {
    fn default() -> Self {
        Ic { id: Cell::new(u32::MAX), epoch: Cell::new(0), holder: Cell::new(std::ptr::null()), at: Cell::new(0), what: Cell::new(READ), grown: RefCell::new(None) }
    }
}

/// [`Ic`]'s like for a global variable: `let`s and `const`s first, then the global object.
pub struct GlobalIc {
    /// The shape of the lexical globals then: they had the name, or didn't.
    lex: Cell<u32>,
    /// The global object's shape, if it's there that the name was; or [`LEX`].
    obj: Cell<u32>,
    at: Cell<u32>,
}

const LEX: u32 = u32::MAX;

impl Default for GlobalIc {
    fn default() -> Self {
        GlobalIc { lex: Cell::new(u32::MAX), obj: Cell::new(0), at: Cell::new(0) }
    }
}

impl GlobalIc {
    /// The variable's value, if the cache is good (and it isn't behind a getter).
    #[inline(always)]
    pub(crate) fn read(&self, lex: &Obj, global: &Obj) -> Option<Value> {
        // SAFETY: nothing changes objects while the slot is copied.
        let l = unsafe { lex.try_borrow_unguarded() }.ok()?;
        if l.id.get() != self.lex.get() {
            return None;
        }
        let of = if self.obj.get() == LEX {
            l
        } else {
            // SAFETY: as above.
            let g = unsafe { global.try_borrow_unguarded() }.ok()?;
            if g.id.get() != self.obj.get() {
                return None;
            }
            g
        };
        match of.slots.get(self.at.get() as usize) {
            Some(Slot::Data(v)) => Some(v.clone()),
            _ => None,
        }
    }

    pub(crate) fn fill_lex(&self, lex: &Object, at: usize) {
        self.lex.set(lex.cache_id());
        self.obj.set(LEX);
        self.at.set(at as u32);
    }

    pub(crate) fn fill_global(&self, lex: &Object, global: &Object, at: usize) {
        self.lex.set(lex.cache_id());
        self.obj.set(global.cache_id());
        self.at.set(at as u32);
    }
}

/// What a cached write did.
pub(crate) enum Wrote {
    Done,
    /// Nothing: the value, to write the long way.
    Missed(Value),
}

impl Ic {
    /// The property's slot in `o` (or up its chain), if the cache is good for `o`.
    #[inline(always)]
    pub(crate) fn read<'a>(&self, o: &'a Obj, epoch: u32) -> Option<&'a Slot> {
        // SAFETY: nothing changes objects while the slot is looked at (the caller copies what it needs at once).
        let b = unsafe { o.try_borrow_unguarded() }.ok()?;
        if b.id.get() != self.id.get() {
            return None;
        }
        let holder = self.holder.get();
        if holder.is_null() {
            return b.slots.get(self.at.get() as usize);
        }
        if self.epoch.get() != epoch {
            return None;
        }
        // SAFETY: see `holder`.
        unsafe { (*holder).try_borrow_unguarded() }.ok()?.slots.get(self.at.get() as usize)
    }

    /// Writes `v` to the property of `o`, if the cache is good for that.
    #[inline(always)]
    pub(crate) fn write(&self, o: &Obj, v: Value, epoch: u32) -> Wrote {
        let Ok(mut b) = o.try_borrow_mut() else { return Wrote::Missed(v) };
        if b.id.get() != self.id.get() {
            return Wrote::Missed(v);
        }
        if self.what.get() == WRITE {
            b.wrote();
            if let Some(Slot::Data(d)) = b.slots.get_mut(self.at.get() as usize) {
                let old = std::mem::replace(d, v);
                // (Dropped once the object is let go: it could be the last hold on something that refers back.)
                drop(b);
                drop(old);
                return Wrote::Done;
            }
            return Wrote::Missed(v);
        }
        if self.epoch.get() != epoch || b.lock != 0 || b.cached.get() {
            return Wrote::Missed(v);
        }
        let grown = self.grown.borrow();
        let Some(s) = &*grown else { return Wrote::Missed(v) };
        b.wrote();
        b.id.set(s.id);
        b.shape = s.clone();
        if b.slots.capacity() == 0 {
            // (Most objects get a few more after their first.)
            b.slots.reserve_exact(4);
        }
        b.slots.push(Slot::Data(v));
        Wrote::Done
    }

    /// Adds `k` to `o`, an object that a literal is making and that hasn't got it.
    #[inline(always)]
    pub(crate) fn append(&self, o: &Obj, k: &Rc<str>, v: Value) {
        let mut b = o.borrow_mut();
        if b.id.get() == self.id.get() {
            if let Some(s) = &*self.grown.borrow() {
                b.id.set(s.id);
                b.shape = s.clone();
                b.slots.push(Slot::Data(v));
                return;
            }
        }
        let was = if b.own { 0 } else { b.id.get() };
        b.append(k.clone(), v);
        if was != 0 && !b.own {
            self.fill(was, std::ptr::null(), b.slots.len() - 1, ADD);
            *self.grown.borrow_mut() = Some(b.shape.clone());
        }
    }

    fn fill(&self, id: u32, holder: *const RefCell<Object>, at: usize, what: u8) {
        self.id.set(id);
        self.epoch.set(EPOCH.with(Cell::get));
        self.holder.set(holder);
        self.at.set(at as u32);
        self.what.set(what);
    }
}

/// What [`look_up`] found.
pub(crate) enum Found {
    At(Obj, usize),
    /// This function might have it, but its `name`, `length` and `prototype` are made when asked for.
    Lazy(Obj),
    Nowhere,
}

/// Where `k` is, from `o` up; filling `ic` if it can be found there again. The caller has dealt
/// with what isn't a property at all (an array's `length`, a string's characters, a proxy).
pub(crate) fn look_up(o: &Obj, k: &str, ic: Option<&Ic>) -> Found {
    let mut cur = o.clone();
    let first = if ic.is_some() { o.borrow().cache_id() } else { 0 };
    let mut cacheable = first != 0;
    for _ in 0..1000 {
        let next = {
            let b = cur.borrow();
            let own = Rc::ptr_eq(o, &cur);
            if let Some(i) = b.find(k) {
                if let Some(ic) = ic.filter(|_| cacheable && (own || b.cache_through())) {
                    ic.fill(first, if own { std::ptr::null() } else { Rc::as_ptr(&cur) }, i, READ);
                }
                drop(b);
                return Found::At(cur, i);
            }
            if matches!(b.kind, Kind::Function(_)) && matches!(k, "name" | "length" | "prototype") {
                drop(b);
                return Found::Lazy(cur);
            }
            cacheable = cacheable && (own || b.cache_through());
            b.proto.clone()
        };
        match next {
            Some(n) => cur = n,
            None => break,
        }
    }
    Found::Nowhere
}

/// Remembers that `k` is at `at` in `o`, to be written to.
pub(crate) fn cache_write(o: &Object, at: usize, ic: &Ic) {
    let id = o.cache_id();
    if id != 0 && !o.readonly_at(at) {
        ic.fill(id, std::ptr::null(), at, WRITE);
    }
}

/// Adds `k` to `o` (which has no such property, nor a setter or read-only one up its chain),
/// remembering how for the next object of the same shape.
pub(crate) fn add(o: &Obj, k: &Rc<str>, v: Value, ic: Option<&Ic>) {
    let was = {
        let b = o.borrow();
        if b.own || b.lazy_hidden(k) != 0 { 0 } else { b.id.get() }
    };
    let i = o.borrow_mut().set_own_rc(k, v);
    let Some(ic) = ic.filter(|_| was != 0) else { return };
    let b = o.borrow();
    if b.own || i + 1 != b.slots.len() {
        return;
    }
    // Good for as long as nothing up the chain gets a say about the name.
    let mut up = b.proto.clone();
    while let Some(p) = up {
        let p = p.borrow();
        if !p.cache_through() {
            return;
        }
        up = p.proto.clone();
    }
    ic.fill(was, std::ptr::null(), i, ADD);
    *ic.grown.borrow_mut() = Some(b.shape.clone());
}

