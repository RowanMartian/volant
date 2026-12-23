//! The standard library: Object, Function, Array, String, Number, Boolean,
//! Math, JSON, Error types, Map, Set, Date, console and the global functions.

use crate::interp::{GROWTH, num_to_string, str_to_number, to_i32, to_u32, Callable, Interp, Kind, Obj, Res, Slot, Value};
use std::cell::RefCell;
use std::rc::Rc;

pub(crate) fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or(Value::Undefined)
}

pub(crate) fn def(i: &Interp, o: &Obj, name: &str, f: impl Fn(&mut Interp, Value, Vec<Value>) -> Res<Value> + 'static) {
    let fv = i.native(f);
    if let Value::Obj(fo) = &fv {
        fo.borrow_mut().set_own("name", Value::Str(name.into()));
    }
    o.borrow_mut().set_own(name, fv);
}

fn global(i: &mut Interp, name: &str, v: Value) {
    i.global_obj.borrow_mut().set_own(name, v);
}

/// Built-in properties are all non-enumerable (`Object.keys(Array.prototype)`
/// is empty): run once after install, over everything reachable from the
/// global object, which at that point is all built-in.
pub fn hide_builtins(i: &Interp) {
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![i.global_obj.clone()];
    while let Some(o) = stack.pop() {
        if !seen.insert(Rc::as_ptr(&o)) {
            continue;
        }
        let mut b = o.borrow_mut();
        b.hide_all_props();
        for (_, slot, _) in b.entries() {
            match slot {
                Slot::Data(Value::Obj(c)) => stack.push(c.clone()),
                Slot::Accessor(a) => stack.extend(a.get.iter().chain(a.set.iter()).cloned()),
                _ => {}
            }
        }
        if let Some(p) = b.proto() {
            stack.push(p.clone());
        }
    }
}

/// `Object.defineProperty`: an own data property or accessor, set directly
/// (an inherited setter isn't run), enumerable only if the descriptor says so.
/// [[GetOwnProperty]] as a descriptor object (or undefined): a proxy's
/// `getOwnPropertyDescriptor` trap answers for it.
pub(crate) fn own_descriptor(i: &mut Interp, o: &Value, k: &str) -> Res<Value> {
    if let Some((target, handler)) = Interp::proxy_parts(o) {
        if matches!(handler, Value::Null | Value::Undefined) {
            return i.throw("TypeError", "the proxy was revoked");
        }
        let t = i.get(&handler, "getOwnPropertyDescriptor")?;
        if !Interp::is_callable(&t) {
            return own_descriptor(i, &target, k);
        }
        let r = i.call(&t, handler, vec![target, Value::Str(k.into())])?;
        return match r {
            Value::Undefined => Ok(Value::Undefined),
            Value::Obj(_) => complete_descriptor(i, &r),
            _ => i.throw("TypeError", "a proxy's getOwnPropertyDescriptor trap must return an object or undefined"),
        };
    }
    let k: Rc<str> = k.into();
    if !i.has_own(o, &k)? {
        return Ok(Value::Undefined);
    }
    let o = o.clone();
    // The window's `document` and such are getters to scripts that ask, plain values
    // inside (they're read all the time).
    if let Value::Obj(g) = &o {
        if Rc::ptr_eq(g, &i.global_obj) && matches!(&*k, "document" | "window" | "top" | "location") {
            let getter = g.borrow().get_own(&format!("\0get:{k}")).cloned();
            if let Some(Slot::Data(f)) = getter {
                let d = i.obj(Kind::Plain);
                let set = g.borrow().get_own(&format!("\0set:{k}")).cloned();
                if let Value::Obj(d) = &d {
                    let mut d = d.borrow_mut();
                    d.set_own("get", f);
                    d.set_own("set", match set { Some(Slot::Data(f)) => f, _ => Value::Undefined });
                    d.set_own("enumerable", Value::Bool(true));
                    d.set_own("configurable", Value::Bool(false));
                }
                return Ok(d);
            }
        }
    }
    let d = i.obj(Kind::Plain);
    let (slot, enumerable, writable, configurable) = match &o {
        Value::Obj(oo) => {
            let b = oo.borrow();
            let element = matches!(b.kind, Kind::Array(_)) && k.parse::<usize>().is_ok();
            let fn_meta = matches!(b.kind, Kind::Function(_)) && matches!(&*k, "name" | "length");
            let writable = if element { b.lock < crate::interp::FROZEN } else { !b.is_readonly(&k) && !fn_meta && !(matches!(b.kind, Kind::Array(_)) && &*k == "length" && (b.lock >= crate::interp::FROZEN || b.fixed_len)) };
            let configurable = if element { b.lock < crate::interp::SEALED } else { b.is_configurable(&k) && !(matches!(b.kind, Kind::Array(_)) && &*k == "length") };
            (b.get_own(&k).cloned(), b.is_enumerable(&k) && !(matches!(b.kind, Kind::Array(_)) && &*k == "length"), writable, configurable)
        }
        _ => (None, true, false, false),
    };
    match slot {
        Some(Slot::Accessor(a)) => {
            i.set(&d, "get", a.get.clone().map_or(Value::Undefined, Value::Obj))?;
            i.set(&d, "set", a.set.clone().map_or(Value::Undefined, Value::Obj))?;
        }
        _ => {
            let v = i.get(&o, &k)?;
            i.set(&d, "value", v)?;
            i.set(&d, "writable", Value::Bool(writable))?;
        }
    }
    i.set(&d, "enumerable", Value::Bool(enumerable))?;
    i.set(&d, "configurable", Value::Bool(configurable))?;
    Ok(d)
}

/// ToPropertyDescriptor then CompletePropertyDescriptor: a fresh descriptor
/// object with every field a data or accessor descriptor has.
fn complete_descriptor(i: &mut Interp, desc: &Value) -> Res<Value> {
    let d = i.obj(Kind::Plain);
    let field = |i: &mut Interp, name: &str| -> Res<Option<Value>> { Ok(if i.has(desc, name)? { Some(i.get(desc, name)?) } else { None }) };
    let (g, s) = (field(i, "get")?, field(i, "set")?);
    if g.is_some() || s.is_some() {
        i.set(&d, "get", g.unwrap_or(Value::Undefined))?;
        i.set(&d, "set", s.unwrap_or(Value::Undefined))?;
    } else {
        let v = field(i, "value")?.unwrap_or(Value::Undefined);
        i.set(&d, "value", v)?;
        let w = field(i, "writable")?.is_some_and(|w| Interp::truthy(&w));
        i.set(&d, "writable", Value::Bool(w))?;
    }
    let e = field(i, "enumerable")?.is_some_and(|e| Interp::truthy(&e));
    i.set(&d, "enumerable", Value::Bool(e))?;
    let c = field(i, "configurable")?.is_some_and(|c| Interp::truthy(&c));
    i.set(&d, "configurable", Value::Bool(c))?;
    Ok(d)
}

/// [[DefineOwnProperty]], answering whether it was done: a proxy's
/// `defineProperty` trap decides for it; other objects throw when they refuse.
pub(crate) fn define_own(i: &mut Interp, o: &Obj, k: &str, desc: &Value) -> Res<bool> {
    let ov = Value::Obj(o.clone());
    if let Some((target, handler)) = Interp::proxy_parts(&ov) {
        if matches!(handler, Value::Null | Value::Undefined) {
            return i.throw("TypeError", "the proxy was revoked");
        }
        let t = i.get(&handler, "defineProperty")?;
        if Interp::is_callable(&t) {
            let r = i.call(&t, handler, vec![target, Value::Str(k.into()), desc.clone()])?;
            return Ok(Interp::truthy(&r));
        }
        let Value::Obj(to) = &target else { return i.throw("TypeError", "the proxy's target isn't an object") };
        return define_own(i, to, k, desc);
    }
    define_property(i, o, k, desc)?;
    Ok(true)
}

fn define_property(i: &mut Interp, o: &Obj, k: &str, desc: &Value) -> Res<()> {
    let ov = Value::Obj(o.clone());
    if !matches!(desc, Value::Obj(_)) {
        return i.throw("TypeError", "property descriptor must be an object");
    }
    let has = |i: &mut Interp, name: &str| -> Res<bool> { i.has(desc, name) };
    let existed = i.has_own(&ov, k)?;
    let (g, s) = (i.get(desc, "get")?, i.get(desc, "set")?);
    let accessor = Interp::is_callable(&g) || Interp::is_callable(&s);
    let is_array_slot = matches!(o.borrow().kind, Kind::Array(_)) && (k == "length" || k.parse::<usize>().is_ok());
    if !existed && o.borrow().lock != 0 {
        return i.throw("TypeError", &format!("can't define property \"{k}\": the object is not extensible"));
    }
    // A non-configurable property can only have its value changed (if it's
    // writable) or be made read-only.
    if existed && !is_array_slot && !o.borrow().is_configurable(k) {
        let (old, enumerable, readonly) = {
            let b = o.borrow();
            (b.get_own(k).cloned(), b.is_enumerable(k), b.is_readonly(k))
        };
        let want = |i: &mut Interp, name: &str| -> Res<Option<bool>> { Ok(if i.has(desc, name)? { Some(Interp::truthy(&i.get(desc, name)?)) } else { None }) };
        let refused = want(i, "configurable")? == Some(true)
            || want(i, "enumerable")?.is_some_and(|e| e != enumerable)
            || match &old {
                Some(Slot::Data(v)) => {
                    accessor
                        || (readonly && want(i, "writable")? == Some(true))
                        || (readonly && i.has(desc, "value")? && !Interp::same_value(v, &i.get(desc, "value")?))
                }
                Some(Slot::Accessor(was)) => {
                    let (og, os) = (&was.get, &was.set);
                    i.has(desc, "value")?
                        || i.has(desc, "writable")?
                        || (i.has(desc, "get")? && !matches!((og, &g), (Some(a), Value::Obj(b)) if Rc::ptr_eq(a, b)) && !(og.is_none() && matches!(g, Value::Undefined)))
                        || (i.has(desc, "set")? && !matches!((os, &s), (Some(a), Value::Obj(b)) if Rc::ptr_eq(a, b)) && !(os.is_none() && matches!(s, Value::Undefined)))
                }
                None => false,
            };
        if refused {
            return i.throw("TypeError", &format!("can't redefine non-configurable property \"{k}\""));
        }
    }
    if accessor || (!has(i, "value")? && !has(i, "writable")? && (has(i, "get")? || has(i, "set")?)) {
        let old = o.borrow().get_own(k).cloned();
        let (mut og, mut os) = match old {
            Some(Slot::Accessor(a)) => (a.get.clone().map(Value::Obj), a.set.clone().map(Value::Obj)),
            _ => (None, None),
        };
        if has(i, "get")? {
            og = Interp::is_callable(&g).then_some(g);
        }
        if has(i, "set")? {
            os = Interp::is_callable(&s).then_some(s);
        }
        o.borrow_mut().set_slot(k, Slot::accessor(og, os));
    } else if has(i, "value")? || !existed || (has(i, "writable")? && matches!(o.borrow().get_own(k), Some(Slot::Accessor(..)))) {
        let v = i.get(desc, "value")?;
        if is_array_slot {
            i.set(&ov, k, v)?;
        } else {
            o.borrow_mut().set_slot(k, Slot::Data(v));
        }
    }
    if has(i, "enumerable")? {
        let e = i.get(desc, "enumerable")?;
        o.borrow_mut().set_enumerable(k, Interp::truthy(&e));
    } else if !existed {
        o.borrow_mut().set_enumerable(k, false);
    }
    if is_array_slot {
        if k == "length" && has(i, "writable")? && !Interp::truthy(&i.get(desc, "writable")?) {
            o.borrow_mut().fixed_len = true;
        }
        return Ok(());
    }
    // writable and configurable default to false for a new property.
    let is_data = matches!(o.borrow().get_own(k), Some(Slot::Data(_)));
    let strict_defaults = !i.lax_define;
    if has(i, "writable")? {
        let w = i.get(desc, "writable")?;
        o.borrow_mut().set_readonly(k, is_data && !Interp::truthy(&w));
    } else if !existed || !is_data {
        o.borrow_mut().set_readonly(k, false);
        if !existed && is_data && strict_defaults {
            o.borrow_mut().set_readonly(k, true);
        }
    }
    if has(i, "configurable")? {
        let c = i.get(desc, "configurable")?;
        o.borrow_mut().set_configurable(k, Interp::truthy(&c));
    } else if !existed && strict_defaults {
        o.borrow_mut().set_configurable(k, false);
    }
    Ok(())
}

/// A constructor function with a prototype object.
fn ctor(i: &mut Interp, name: &str, proto: &Obj, f: impl Fn(&mut Interp, Value, Vec<Value>) -> Res<Value> + 'static) -> Obj {
    let fv = i.native(f);
    let Value::Obj(fo) = fv.clone() else { unreachable!() };
    fo.borrow_mut().set_own("prototype", Value::Obj(proto.clone()));
    fo.borrow_mut().set_own("name", Value::Str(name.into()));
    proto.borrow_mut().set_own("constructor", fv.clone());
    global(i, name, fv);
    fo
}

/// Runs `f` on the array behind `this`; array-likes (`length` and indices,
/// as jQuery objects are) are read into a vector and written back.
fn with_array<T>(i: &mut Interp, this: &Value, f: impl FnOnce(&mut Vec<Value>) -> T) -> Res<T> {
    let Value::Obj(o) = this else { return i.throw("TypeError", "not an array") };
    if o.borrow().lock != 0 {
        return i.throw("TypeError", "can't change a frozen, sealed or non-extensible array");
    }
    if o.borrow().fixed_len {
        // A read-only length: the change goes through only if it keeps the length.
        let mut copy = match &o.borrow().kind {
            Kind::Array(a) => a.clone(),
            _ => Vec::new(),
        };
        let n = copy.len();
        let r = f(&mut copy);
        if copy.len() != n {
            return i.throw("TypeError", "can't change the length of an array whose length is read-only");
        }
        if let Kind::Array(a) = &mut o.borrow_mut().kind {
            *a = copy;
        }
        return Ok(r);
    }
    if let Kind::Array(a) = &mut o.borrow_mut().kind {
        return Ok(f(a));
    }
    let len = i.get(this, "length")?;
    let n = i.to_number(&len)?;
    if n > GROWTH as f64 {
        return i.throw("RangeError", "the array-like is too long to change");
    }
    let n = if n > 0.0 { n as usize } else { 0 };
    let mut v = Vec::with_capacity(n);
    for k in 0..n {
        i.still(k)?;
        v.push(i.get(this, &k.to_string())?);
    }
    let r = f(&mut v);
    for (k, x) in v.iter().enumerate() {
        put(i, this, &k.to_string(), x.clone())?;
    }
    for k in v.len()..n {
        o.borrow_mut().delete(&k.to_string());
    }
    i.set(this, "length", Value::Num(v.len() as f64))?;
    Ok(r)
}

/// Set(O, k, v, true): an assignment that throws if it's refused (a
/// read-only property, a frozen object), as built-in methods' writes do.
fn put(i: &mut Interp, o: &Value, k: &str, v: Value) -> Res<()> {
    let before = std::mem::replace(&mut i.set_refused, false);
    i.set(o, k, v)?;
    if std::mem::replace(&mut i.set_refused, before) {
        return i.throw("TypeError", &format!("can't assign to read-only property \"{k}\""));
    }
    Ok(())
}

/// ArraySpeciesCreate: for an array whose constructor isn't the intrinsic
/// Array (a subclass, or a `constructor[Symbol.species]`), the object that
/// method results go into; `None` when a plain array will do.
fn species_create(i: &mut Interp, t: &Value, len: usize) -> Res<Option<Value>> {
    if !matches!(t, Value::Obj(o) if o.borrow().is_array()) {
        return Ok(None);
    }
    let mut c = i.get(t, "constructor")?;
    if let Value::Obj(co) = &c {
        if matches!(&i.array_ctor, Value::Obj(a) if Rc::ptr_eq(a, co)) {
            return Ok(None);
        }
        c = i.get(&c, "\0@species")?;
        if matches!(c, Value::Null) {
            c = Value::Undefined;
        }
    }
    match c {
        Value::Undefined => Ok(None),
        c if Interp::is_callable(&c) => Ok(Some(i.construct(&c, vec![Value::Num(len as f64)])?)),
        _ => i.throw("TypeError", "the array's species isn't a constructor"),
    }
}

/// A method's result: `items` as a new array, or written into the species
/// object (and its `length` set, where the method does that).
fn species_result(i: &mut Interp, t: &Value, items: Vec<Value>, create_len: usize, set_len: bool) -> Res<Value> {
    let Some(target) = species_create(i, t, create_len)? else { return Ok(i.array(items)) };
    let n = items.len();
    for (k, x) in items.into_iter().enumerate() {
        i.set(&target, &k.to_string(), x)?;
    }
    if set_len {
        i.set(&target, "length", Value::Num(n as f64))?;
    }
    Ok(target)
}

/// The elements of an array or array-like (`length` and indices), as Array methods see them.
pub fn items(i: &mut Interp, this: &Value) -> Res<Vec<Value>> {
    match this {
        Value::Obj(o) => {
            match &o.borrow().kind {
                Kind::Array(a) => return Ok(a.clone()),
                Kind::Typed(t) if !t.data_view => return Ok(t.value_list()),
                _ => {}
            }
            let len = i.get(this, "length")?;
            let n = i.to_number(&len)?;
            let n = if n.is_finite() && n > 0.0 { (n as usize).min(GROWTH) } else { 0 };
            (0..n).map(|k| i.still(k).and_then(|_| i.get(this, &k.to_string()))).collect()
        }
        Value::Str(s) => Ok(s.chars().map(|c| Value::Str(c.to_string().into())).collect()),
        Value::Undefined | Value::Null => i.throw("TypeError", "Array method called on null or undefined"),
        _ => Ok(Vec::new()),
    }
}

fn int_arg(i: &mut Interp, a: &[Value], k: usize, default: f64) -> Res<f64> {
    match a.get(k) {
        None | Some(Value::Undefined) => Ok(default),
        Some(v) => {
            let n = i.to_number(v)?;
            Ok(if n.is_nan() { 0.0 } else { n.trunc() })
        }
    }
}

/// 2^53 - 1, the longest an array-like can be.
const MAX_SAFE: f64 = 9007199254740991.0;

/// `rel` for lengths past usize-safe f64 ranges (array-likes up to 2^53).
fn rel_big(n: f64, len: usize) -> usize {
    let len_f = len as f64;
    let r = if n < 0.0 { (len_f + n).max(0.0) } else { n.min(len_f) };
    r as usize
}

/// A relative index (negative counts from the end), clamped to 0..=len.
fn rel(n: f64, len: usize) -> usize {
    if n < 0.0 {
        (len as f64 + n).max(0.0) as usize
    } else {
        (n as usize).min(len)
    }
}

/// CreateListFromArrayLike: an array's items, or `length` and the indices of
/// any other object (apply and Reflect.apply take array-likes, not iterables).
pub(crate) fn list_from_array_like(i: &mut Interp, v: &Value) -> Res<Vec<Value>> {
    let Value::Obj(o) = v else {
        return i.throw("TypeError", "the argument list must be an object");
    };
    if Interp::proxy_parts(v).is_none() {
        if let Kind::Array(a) = &o.borrow().kind {
            return Ok(a.clone());
        }
    }
    let n = i.get(v, "length")?;
    let n = i.to_number(&n)?;
    let n = if n.is_nan() || n <= 0.0 { 0 } else { n.min(1e7) as usize };
    let mut out = Vec::with_capacity(n);
    for k in 0..n {
        out.push(i.get(v, &k.to_string())?);
    }
    Ok(out)
}

fn this_str(i: &mut Interp, this: &Value) -> Res<Rc<str>> {
    match this {
        Value::Undefined | Value::Null => i.throw("TypeError", "String method called on null or undefined"),
        v => i.to_str(v),
    }
}

/// How console.log shows a value.
pub fn inspect(i: &mut Interp, v: &Value, top: bool, depth: u32) -> String {
    match v {
        Value::Str(s) if top => s.to_string(),
        Value::Str(s) => format!("'{s}'"),
        Value::Obj(o) => {
            if depth > 3 {
                return "[...]".into();
            }
            let kind = match &o.borrow().kind {
                Kind::Array(a) => Some(a.clone()),
                _ => None,
            };
            if let Some(a) = kind {
                let parts: Vec<String> = a.iter().map(|x| inspect(i, x, false, depth + 1)).collect();
                return format!("[ {} ]", parts.join(", ")).replace("[  ]", "[]");
            }
            if Interp::is_callable(v) {
                let n = i.get(v, "name").ok().and_then(|n| i.to_str(&n).ok()).unwrap_or_default();
                return format!("[Function: {}]", if n.is_empty() { "(anonymous)" } else { &n });
            }
            if matches!(o.borrow().kind, Kind::Error) {
                return i.describe(v);
            }
            if let Kind::RegExp(_, sf) = &o.borrow().kind {
                return format!("/{}/{}", sf.0, sf.1);
            }
            if let Kind::Promise(p) = &o.borrow().kind {
                return match &*p.borrow() {
                    crate::promise::PState::Pending(_) => "Promise { <pending> }".into(),
                    crate::promise::PState::Fulfilled(v) => {
                        let v = v.clone();
                        format!("Promise {{ {} }}", inspect(i, &v, false, depth + 1))
                    }
                    crate::promise::PState::Rejected(v) => {
                        let v = v.clone();
                        format!("Promise {{ <rejected> {} }}", inspect(i, &v, false, depth + 1))
                    }
                };
            }
            if matches!(o.borrow().kind, Kind::Date(_) | Kind::Boxed(_)) {
                return i.to_str(v).map(|s| s.to_string()).unwrap_or_default();
            }
            let keys = o.borrow().own_keys();
            let mut parts = Vec::new();
            for k in keys {
                let val = i.get(v, &k).unwrap_or(Value::Undefined);
                parts.push(format!("{k}: {}", inspect(i, &val, false, depth + 1)));
            }
            if parts.is_empty() {
                "{}".into()
            } else {
                format!("{{ {} }}", parts.join(", "))
            }
        }
        other => i.to_str(other).map(|s| s.to_string()).unwrap_or_default(),
    }
}

/// Where `n` first is in `s`. Scripts mostly look for short text in short
/// text, where preparing a clever search costs more than a simple one takes.
fn find_text(s: &str, n: &str) -> Option<usize> {
    let (h, p) = (s.as_bytes(), n.as_bytes());
    let Some((&first, rest)) = p.split_first() else { return Some(0) };
    if p.len() > h.len() {
        return None;
    }
    if h.len() > 2048 && p.len() > 1 {
        return s.find(n);
    }
    let last = h.len() - p.len();
    let mut at = 0;
    while at <= last {
        at += h[at..=last].iter().position(|&b| b == first)?;
        if &h[at + 1..at + p.len()] == rest {
            return Some(at);
        }
        at += 1;
    }
    None
}

/// What [`structured_clone`] has cloned so far, by the original's address (kept alive meanwhile).
#[derive(Default)]
pub struct CloneMemo(std::collections::HashMap<usize, (Obj, Value)>);

impl CloneMemo {
    fn get(&self, o: &Obj) -> Option<&Value> {
        self.0.get(&(Rc::as_ptr(o) as usize)).map(|c| &c.1)
    }
    fn push(&mut self, (o, c): (Obj, Value)) {
        self.0.insert(Rc::as_ptr(&o) as usize, (o, c));
    }
}

/// The structured clone algorithm (`structuredClone`, `postMessage`):
/// a deep copy keeping shared and cyclic references, Maps, Sets, Dates,
/// RegExps, buffers and errors; functions and symbols cannot be cloned.
pub fn structured_clone(i: &mut Interp, v: &Value, memo: &mut CloneMemo) -> Res<Value> {
    let o = match v {
        Value::Obj(o) => o.clone(),
        Value::Str(s) if s.starts_with("\0@") => return Err(i.error("DataCloneError", "Symbol() could not be cloned.")),
        _ => return Ok(v.clone()),
    };
    if let Some(c) = memo.get(&o) {
        return Ok(c.clone());
    }
    enum Shape {
        Array(usize),
        Plain,
        Error,
        Map(Vec<(Value, Value)>),
        Set(Vec<Value>),
        Done(Value),
        Typed(crate::typed::View),
    }
    // Platform objects the prelude makes serializable carry a hidden cloner.
    if matches!(o.borrow().kind, Kind::Plain) {
        let cloner = i.get(v, "\0clone")?;
        if Interp::is_callable(&cloner) {
            let c = i.call(&cloner, v.clone(), vec![])?;
            memo.push((o, c.clone()));
            return Ok(c);
        }
    }
    let shape = match &o.borrow().kind {
        Kind::Array(a) => Shape::Array(a.len()),
        Kind::Plain => Shape::Plain,
        Kind::Error => Shape::Error,
        Kind::Map(t) => Shape::Map(t.iter().cloned().collect()),
        Kind::Set(t) => Shape::Set(t.keys().cloned().collect()),
        Kind::Date(t) => Shape::Done(i.obj(Kind::Date(*t))),
        Kind::Boxed(p) => Shape::Done(i.obj(Kind::Boxed(p.clone()))),
        Kind::RegExp(re, sf) => Shape::Done(i.obj(Kind::RegExp(re.clone(), sf.clone()))),
        Kind::Buffer(b) => Shape::Done(crate::typed::new_buffer(i, b.clone())),
        Kind::Typed(view) => Shape::Typed(view.clone()),
        Kind::Function(_) => return Err(i.error("DataCloneError", "function could not be cloned.")),
        _ => return Err(i.error("DataCloneError", "The object could not be cloned.")),
    };
    let out = match shape {
        Shape::Done(c) => {
            memo.push((o, c.clone()));
            return Ok(c);
        }
        Shape::Typed(view) => {
            let buffer = structured_clone(i, &Value::Obj(view.buffer.clone()), memo)?;
            let Value::Obj(buffer) = buffer else { return Ok(Value::Undefined) };
            let proto = o.borrow().proto().clone();
            let c = i.obj(Kind::Typed(crate::typed::View { buffer, ..view }));
            if let Value::Obj(co) = &c {
                co.borrow_mut().set_proto(proto);
            }
            memo.push((o, c.clone()));
            return Ok(c);
        }
        Shape::Array(n) => {
            let c = i.array(Vec::with_capacity(n));
            memo.push((o.clone(), c.clone()));
            let items = items(i, v)?;
            let mut out = Vec::with_capacity(items.len());
            for x in &items {
                out.push(structured_clone(i, x, memo)?);
            }
            if let Value::Obj(co) = &c {
                co.borrow_mut().kind = Kind::Array(out);
            }
            c
        }
        Shape::Map(entries) => {
            let c = i.obj(Kind::Map(Default::default()));
            memo.push((o.clone(), c.clone()));
            let mut cloned = Vec::with_capacity(entries.len());
            for (k, x) in &entries {
                cloned.push((structured_clone(i, k, memo)?, structured_clone(i, x, memo)?));
            }
            if let Value::Obj(co) = &c {
                if let Kind::Map(t) = &mut co.borrow_mut().kind {
                    for (k, x) in cloned {
                        t.set(k, x);
                    }
                }
            }
            return Ok(c);
        }
        Shape::Set(keys) => {
            let c = i.obj(Kind::Set(Default::default()));
            memo.push((o.clone(), c.clone()));
            let mut cloned = Vec::with_capacity(keys.len());
            for k in &keys {
                cloned.push(structured_clone(i, k, memo)?);
            }
            if let Value::Obj(co) = &c {
                if let Kind::Set(t) = &mut co.borrow_mut().kind {
                    for k in cloned {
                        t.set(k.clone(), k);
                    }
                }
            }
            return Ok(c);
        }
        Shape::Error => {
            let c = i.obj(Kind::Error);
            memo.push((o.clone(), c.clone()));
            let name = i.get(v, "name")?;
            let name = i.to_str(&name)?;
            // The clone keeps the standard error type.
            let proto = ["EvalError", "RangeError", "ReferenceError", "SyntaxError", "TypeError", "URIError"]
                .contains(&&*name)
                .then(|| i.realms[0].0.borrow().get_own(&name).cloned())
                .flatten();
            if let (Value::Obj(co), Some(Slot::Data(ctor))) = (&c, proto) {
                let p = i.get(&ctor, "prototype")?;
                if let Value::Obj(p) = p {
                    co.borrow_mut().set_proto(Some(p));
                }
            }
            for k in ["message", "stack", "cause"] {
                if o.borrow().get_own(k).is_some() {
                    let x = i.get(v, k)?;
                    let x = structured_clone(i, &x, memo)?;
                    i.set(&c, k, x)?;
                }
            }
            return Ok(c);
        }
        Shape::Plain => {
            let c = i.obj(Kind::Plain);
            memo.push((o.clone(), c.clone()));
            c
        }
    };
    // Own enumerable string-keyed properties (arrays' too, past their items).
    let is_array = matches!(o.borrow().kind, Kind::Array(_));
    for k in i.enumerable_keys_of(v)? {
        if is_array && k.parse::<usize>().is_ok() {
            continue;
        }
        let x = i.get(v, &k)?;
        if Interp::is_callable(&x) && !is_array {
            return Err(i.error("DataCloneError", &format!("{k} could not be cloned.")));
        }
        let x = structured_clone(i, &x, memo)?;
        i.set(&out, &k, x)?;
    }
    Ok(out)
}

/// Browser-style text, in local time: "Fri Nov 13 2026 10:00:00 GMT-0500
/// (Eastern Standard Time)"; part 1 the date, 2 the time, 3 the UTC form.
pub fn human(ms: f64, part: u8) -> String {
    if ms.is_nan() {
        return "Invalid Date".into();
    }
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let off = if part == 3 { 0.0 } else { crate::tz::local_offset(ms) };
    let f = fields(ms + off);
    let y = f[0] as i64;
    let year = if y < 0 { format!("-{:06}", -y) } else { format!("{y:04}") };
    let (day, month, date) = (DAYS[f[7] as usize], MONTHS[f[1] as usize], f[2] as i64);
    let time = format!("{:02}:{:02}:{:02}", f[3] as i64, f[4] as i64, f[5] as i64);
    let mins = (off / 60_000.0) as i64;
    let zone = || {
        let abbr = crate::tz::local_abbr(ms);
        let name = match abbr.as_str() {
            "UTC" | "GMT" if mins == 0 => "Coordinated Universal Time".to_string(),
            "PST" => "Pacific Standard Time".into(),
            "PDT" => "Pacific Daylight Time".into(),
            "MST" => "Mountain Standard Time".into(),
            "MDT" => "Mountain Daylight Time".into(),
            "CST" => "Central Standard Time".into(),
            "CDT" => "Central Daylight Time".into(),
            "EST" => "Eastern Standard Time".into(),
            "EDT" => "Eastern Daylight Time".into(),
            "AKST" => "Alaska Standard Time".into(),
            "AKDT" => "Alaska Daylight Time".into(),
            "HST" => "Hawaii-Aleutian Standard Time".into(),
            "AST" => "Atlantic Standard Time".into(),
            "ADT" => "Atlantic Daylight Time".into(),
            "NST" => "Newfoundland Standard Time".into(),
            "NDT" => "Newfoundland Daylight Time".into(),
            "GMT" => "Greenwich Mean Time".into(),
            "BST" => "British Summer Time".into(),
            "IST" if mins == 60 => "Irish Standard Time".into(),
            "IST" => "India Standard Time".into(),
            "WET" => "Western European Standard Time".into(),
            "WEST" => "Western European Summer Time".into(),
            "CET" => "Central European Standard Time".into(),
            "CEST" => "Central European Summer Time".into(),
            "EET" => "Eastern European Standard Time".into(),
            "EEST" => "Eastern European Summer Time".into(),
            "MSK" => "Moscow Standard Time".into(),
            "JST" => "Japan Standard Time".into(),
            "KST" => "Korean Standard Time".into(),
            "AEST" => "Australian Eastern Standard Time".into(),
            "AEDT" => "Australian Eastern Daylight Time".into(),
            "ACST" => "Australian Central Standard Time".into(),
            "AWST" => "Australian Western Standard Time".into(),
            "NZST" => "New Zealand Standard Time".into(),
            "NZDT" => "New Zealand Daylight Time".into(),
            _ => format!("GMT{}{:02}:{:02}", if mins < 0 { '-' } else { '+' }, mins.abs() / 60, mins.abs() % 60),
        };
        format!("GMT{}{:02}{:02} ({name})", if mins < 0 { '-' } else { '+' }, mins.abs() / 60, mins.abs() % 60)
    };
    match part {
        0 => format!("{day} {month} {date:02} {year} {time} {}", zone()),
        1 => format!("{day} {month} {date:02} {year}"),
        2 => format!("{time} {}", zone()),
        _ => format!("{day}, {date:02} {month} {year} {time} GMT"),
    }
}

/// The ISO 8601 form of a time in ms since the epoch (UTC), as `toISOString` gives.
pub fn date_string(t: f64) -> String {
    if !t.is_finite() {
        return "Invalid Date".into();
    }
    let f = fields(t);
    let y = f[0] as i64;
    let year = if (0..=9999).contains(&y) { format!("{y:04}") } else if y < 0 { format!("-{:06}", -y) } else { format!("+{y:06}") };
    format!("{year}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", f[1] as i64 + 1, f[2] as i64, f[3] as i64, f[4] as i64, f[5] as i64, f[6] as i64)
}

/// (year, month 0–11, day, hours, minutes, seconds, ms, weekday) of a time, in UTC.
pub fn fields(t: f64) -> [f64; 8] {
    if !t.is_finite() {
        return [f64::NAN; 8];
    }
    let ms_total = t.floor() as i64;
    let days = ms_total.div_euclid(86_400_000);
    let rem = ms_total.rem_euclid(86_400_000);
    let (y, m, d) = civil(days);
    let secs = rem / 1000;
    [y as f64, (m - 1) as f64, d as f64, (secs / 3600) as f64, (secs % 3600 / 60) as f64, (secs % 60) as f64, (rem % 1000) as f64, (days + 4).rem_euclid(7) as f64]
}

/// The civil date (year, month 1–12, day) of a day count from 1970-01-01.
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

/// The year a time (seconds since 1970, UTC) falls in.
pub fn year_of_secs(t: i64) -> i64 {
    civil(t.div_euclid(86_400)).0
}

/// [`days_from_civil`] for the time-zone rules.
pub fn days_from_civil_pub(y: i64, m: i64, d: i64) -> i64 {
    days_from_civil(y, m, d)
}

/// Times past ±100,000,000 days are invalid (TimeClip).
fn clip(t: f64) -> f64 {
    if t.is_finite() && t.abs() <= 8.64e15 {
        t.trunc() + 0.0
    } else {
        f64::NAN
    }
}

fn from_json(i: &Interp, v: &volant_core::json::Value) -> Value {
    use volant_core::json::Value as J;
    match v {
        J::Null => Value::Null,
        J::Bool(b) => Value::Bool(*b),
        J::Num(n) => Value::Num(*n),
        J::Str(s) => Value::Str(s.as_str().into()),
        J::Arr(a) => i.array(a.iter().map(|x| from_json(i, x)).collect()),
        J::Obj(kv) => {
            let o = i.obj(Kind::Plain);
            if let Value::Obj(oo) = &o {
                for (k, x) in kv {
                    oo.borrow_mut().set_own(k, from_json(i, x));
                }
            }
            o
        }
    }
}

fn sort_values(i: &mut Interp, v: &mut [Value], cmp: &Value) -> Res<()> {
    // Insertion sort into a merge sort: stable, and the comparator may throw.
    let mut err = None;
    let mut work = v.to_vec();
    let mut buf = work.clone();
    let n = work.len();
    let mut width = 1;
    let mut compare = |i: &mut Interp, a: &Value, b: &Value| -> std::cmp::Ordering {
        if err.is_some() {
            return std::cmp::Ordering::Equal;
        }
        // undefined sorts last.
        match (a, b) {
            (Value::Undefined, Value::Undefined) => return std::cmp::Ordering::Equal,
            (Value::Undefined, _) => return std::cmp::Ordering::Greater,
            (_, Value::Undefined) => return std::cmp::Ordering::Less,
            _ => {}
        }
        if Interp::is_callable(cmp) {
            match i.call_with(cmp, &Value::Undefined, [a.clone(), b.clone()]).and_then(|r| i.to_number(&r)) {
                Ok(n) if n < 0.0 => std::cmp::Ordering::Less,
                Ok(n) if n > 0.0 => std::cmp::Ordering::Greater,
                Ok(_) => std::cmp::Ordering::Equal,
                Err(e) => {
                    err = Some(e);
                    std::cmp::Ordering::Equal
                }
            }
        } else {
            let (x, y) = (i.to_str(a).unwrap_or_default(), i.to_str(b).unwrap_or_default());
            x.encode_utf16().cmp(y.encode_utf16())
        }
    };
    while width < n {
        let mut lo = 0;
        while lo < n {
            let mid = (lo + width).min(n);
            let hi = (lo + 2 * width).min(n);
            let (mut a, mut b, mut k) = (lo, mid, lo);
            while a < mid && b < hi {
                if compare(i, &work[b], &work[a]).is_lt() {
                    buf[k] = work[b].clone();
                    b += 1;
                } else {
                    buf[k] = work[a].clone();
                    a += 1;
                }
                k += 1;
            }
            while a < mid {
                buf[k] = work[a].clone();
                a += 1;
                k += 1;
            }
            while b < hi {
                buf[k] = work[b].clone();
                b += 1;
                k += 1;
            }
            lo = hi;
        }
        std::mem::swap(&mut work, &mut buf);
        width *= 2;
    }
    if let Some(e) = err {
        return Err(e);
    }
    v.clone_from_slice(&work);
    Ok(())
}

pub fn install(i: &mut Interp) {
    let g = Value::Obj(i.global_obj.clone());
    for n in ["globalThis", "window", "self"] {
        global(i, n, g.clone());
    }
    global(i, "NaN", Value::Num(f64::NAN));
    global(i, "Infinity", Value::Num(f64::INFINITY));

    // ---------------------------------------------------------- console
    let console = i.obj(Kind::Plain);
    let Value::Obj(co) = &console else { unreachable!() };
    for name in ["log", "info", "warn", "error", "debug"] {
        def(i, co, name, |i, _t, a| {
            let parts: Vec<String> = a.iter().map(|v| inspect(i, v, true, 0)).collect();
            i.output.push(parts.join(" "));
            Ok(Value::Undefined)
        });
    }
    global(i, "console", console.clone());

    // ---------------------------------------------------------- Object
    let op = i.object_proto.clone();
    let object = ctor(i, "Object", &op, |i, _t, a| Ok(match arg(&a, 0) {
        Value::Undefined | Value::Null => i.obj(Kind::Plain),
        v => i.to_object(&v)?,
    }));
    def(i, &op, "hasOwnProperty", |i, t, a| {
        let k = i.key(&arg(&a, 0))?;
        Ok(Value::Bool(i.has_own(&t, &k)?))
    });
    def(i, &op, "toString", |i, t, _a| {
        let tag: String = match &t {
            Value::Undefined => "Undefined".into(),
            Value::Null => "Null".into(),
            Value::Bool(_) => "Boolean".into(),
            Value::Num(_) => "Number".into(),
            Value::Str(_) => "String".into(),
            Value::BigInt(_) => "BigInt".into(),
            Value::Obj(o) => {
                // An explicit [Symbol.toStringTag] wins (DOM objects, window, Math, JSON…).
                if let Ok(Value::Str(tag)) = i.get(&t, "\0@toStringTag") {
                    tag.to_string()
                } else {
                    let b = o.borrow();
                    match &b.kind {
                        Kind::Array(_) if b.arguments => "Arguments".into(),
                        Kind::Array(_) => "Array".into(),
                        Kind::Function(_) => "Function".into(),
                        Kind::Error => "Error".into(),
                        Kind::Date(_) => "Date".into(),
                        Kind::RegExp(..) => "RegExp".into(),
                        Kind::Map(_) => "Map".into(),
                        Kind::Set(_) => "Set".into(),
                        Kind::Promise(_) => "Promise".into(),
                        Kind::Proxy(t, _) if matches!(&**t, Value::Obj(x) if matches!(x.borrow().kind, Kind::Array(_))) => "Array".into(),
                        Kind::Boxed(Value::Num(_)) => "Number".into(),
                        Kind::Boxed(Value::Str(s)) if s.starts_with("\0@") => "Symbol".into(),
                        Kind::Boxed(Value::Str(_)) => "String".into(),
                        Kind::Boxed(Value::Bool(_)) => "Boolean".into(),
                        _ => "Object".into(),
                    }
                }
            }
        };
        Ok(Value::Str(format!("[object {tag}]").into()))
    });
    def(i, &op, "valueOf", |_i, t, _a| Ok(t));
    def(i, &op, "isPrototypeOf", |_i, t, a| {
        let (Value::Obj(p), Value::Obj(o)) = (&t, &arg(&a, 0)) else { return Ok(Value::Bool(false)) };
        let mut cur = o.borrow().proto().clone();
        while let Some(c) = cur {
            if Rc::ptr_eq(&c, p) {
                return Ok(Value::Bool(true));
            }
            cur = c.borrow().proto().clone();
        }
        Ok(Value::Bool(false))
    });
    def(i, &object, "is", |_i, _t, a| {
        // SameValue: NaN is NaN, and 0 isn't -0.
        Ok(Value::Bool(match (arg(&a, 0), arg(&a, 1)) {
            (Value::Num(x), Value::Num(y)) => (x.is_nan() && y.is_nan()) || (x == y && x.is_sign_negative() == y.is_sign_negative()),
            (x, y) => Interp::strict_eq(&x, &y),
        }))
    });
    def(i, &object, "keys", |i, _t, a| {
        let v = arg(&a, 0);
        if let Value::Obj(o) = &v {
            if matches!(o.borrow().kind, Kind::Plain) {
                let keys = o.borrow().key_values();
                return Ok(i.array(keys));
            }
        }
        let keys = i.enumerable_keys_of(&v)?;
        Ok(i.array(keys.into_iter().map(|s| Value::Str(s.into())).collect()))
    });
    /// The own keys a copy reads, each checked as it comes up (a getter
    /// may add, remove or hide later ones): strings, then symbols if asked.
    fn live_entries(i: &mut Interp, v: &Value, symbols: bool, mut f: impl FnMut(&mut Interp, Rc<str>, Value) -> Res<()>) -> Res<()> {
        let Value::Obj(o) = v else {
            if let Value::Str(s) = v {
                if !s.starts_with("\0@") {
                    for (k, c) in s.encode_utf16().enumerate() {
                        f(i, k.to_string().into(), Value::Str(String::from_utf16_lossy(&[c]).into()))?;
                    }
                }
            }
            return Ok(());
        };
        if Interp::proxy_parts(v).is_some() || !matches!(o.borrow().kind, Kind::Plain | Kind::Function(_) | Kind::Error) {
            for k in i.enumerable_keys_of(v)? {
                let x = i.get(v, &k)?;
                f(i, k, x)?;
            }
            if symbols {
                let syms: Vec<Rc<str>> = o.borrow().entries().filter(|(k, _, _)| k.starts_with("\0@")).map(|(k, _, _)| k.clone()).collect();
                for k in syms {
                    if o.borrow().is_enumerable(&k) {
                        let x = i.get(v, &k)?;
                        f(i, k, x)?;
                    }
                }
            }
            return Ok(());
        }
        if o.borrow().all_data() {
            // No getter to change anything on the way (though a setter of the copy may).
            let mut keys = o.borrow().placed_keys();
            if symbols {
                keys.extend(o.borrow().entries().filter(|(k, _, shown)| *shown && k.starts_with("\0@")).map(|(k, _, _)| (k.clone(), usize::MAX)));
            }
            for (k, at) in keys {
                let here = o.borrow().value_at(at, &k).cloned();
                let x = match here {
                    Some(x) => x,
                    None if o.borrow().is_enumerable(&k) && o.borrow().get_own(&k).is_some() => i.get(v, &k)?,
                    None => continue,
                };
                f(i, k, x)?;
            }
            return Ok(());
        }
        let mut keys = o.borrow().all_keys();
        if symbols {
            keys.extend(o.borrow().entries().filter(|(k, _, _)| k.starts_with("\0@")).map(|(k, _, _)| k.clone()));
        }
        for k in keys {
            let live = {
                let b = o.borrow();
                b.get_own(&k).is_some() && b.is_enumerable(&k)
            };
            if live {
                let x = i.get(v, &k)?;
                f(i, k, x)?;
            }
        }
        Ok(())
    }
    def(i, &object, "values", |i, _t, a| {
        let v = arg(&a, 0);
        if matches!(v, Value::Undefined | Value::Null) {
            return i.throw("TypeError", "can't convert undefined or null to an object");
        }
        let mut vals = Vec::new();
        live_entries(i, &v, false, |_, _, x| {
            vals.push(x);
            Ok(())
        })?;
        Ok(i.array(vals))
    });
    def(i, &object, "entries", |i, _t, a| {
        let v = arg(&a, 0);
        if matches!(v, Value::Undefined | Value::Null) {
            return i.throw("TypeError", "can't convert undefined or null to an object");
        }
        let mut out = Vec::new();
        live_entries(i, &v, false, |i, k, x| {
            out.push(i.array(vec![Value::Str(k.into()), x]));
            Ok(())
        })?;
        Ok(i.array(out))
    });
    def(i, &object, "assign", |i, _t, a| {
        let target = i.to_object(&arg(&a, 0))?;
        for src in a.iter().skip(1) {
            // Plain data onto a plain object: straight across.
            if let (Value::Obj(t), Value::Obj(s)) = (&target, src) {
                if !Rc::ptr_eq(t, s) {
                    let (mut t, s) = (t.borrow_mut(), s.borrow());
                    let base = match t.proto() {
                        None => true,
                        Some(p) => Rc::ptr_eq(p, &i.object_proto) && p.borrow().lock == 0,
                    };
                    if base && t.assignable() && s.get_own("__proto__").is_none() && t.copy_from(&s, &[]) {
                        continue;
                    }
                }
            }
            live_entries(i, src, true, |i, k, x| {
                i.set(&target, &k, x)?;
                if std::mem::take(&mut i.set_refused) {
                    return i.throw("TypeError", &format!("can't assign to read-only property \"{k}\""));
                }
                Ok(())
            })?;
        }
        Ok(target)
    });
    def(i, &object, "fromEntries", |i, _t, a| {
        let o = i.obj(Kind::Plain);
        i.iterate_each(&arg(&a, 0), &mut |i, pair| {
            if !matches!(pair, Value::Obj(_)) {
                return i.throw("TypeError", "Object.fromEntries needs [key, value] pairs");
            }
            let k = i.get(&pair, "0")?;
            let v = i.get(&pair, "1")?;
            let k = i.key(&k)?;
            if let Value::Obj(o) = &o {
                o.borrow_mut().set_own(&k, v);
            }
            Ok(())
        })?;
        Ok(o)
    });
    /// `Object.defineProperties(o, props)`: each own enumerable key of `props` is a descriptor.
    fn define_all(i: &mut Interp, o: &Obj, props: &Value) -> Res<()> {
        if matches!(props, Value::Undefined) {
            return Ok(());
        }
        let Value::Obj(po) = props else { return i.throw("TypeError", "Property description must be an object") };
        let mut keys = i.keys_of(props)?;
        keys.extend(po.borrow().entries().filter(|(k, _, shown)| *shown && k.starts_with("\0@")).map(|(k, _, _)| k.clone()));
        for k in keys {
            let d = i.get(props, &k)?;
            if !matches!(d, Value::Obj(_)) {
                return i.throw("TypeError", "Property description must be an object");
            }
            define_property(i, o, &k, &d)?;
        }
        Ok(())
    }
    def(i, &object, "create", |i, _t, a| {
        let proto = match arg(&a, 0) {
            Value::Obj(p) => Some(p),
            Value::Null => None,
            _ => return i.throw("TypeError", "Object prototype may only be an Object or null"),
        };
        let o = i.obj(Kind::Plain);
        if let Value::Obj(oo) = &o {
            oo.borrow_mut().set_proto(proto);
            define_all(i, oo, &arg(&a, 1))?;
        }
        Ok(o)
    });
    def(i, &object, "defineProperties", |i, _t, a| {
        let o = arg(&a, 0);
        let Value::Obj(oo) = &o else { return i.throw("TypeError", "Object.defineProperties called on non-object") };
        define_all(i, oo, &arg(&a, 1))?;
        Ok(o)
    });
    def(i, &object, "hasOwn", |i, _t, a| {
        let k = i.key(&arg(&a, 1))?;
        Ok(Value::Bool(i.has_own(&arg(&a, 0), &k)?))
    });
    def(i, &object, "getPrototypeOf", |i, _t, a| i.prototype_of(&arg(&a, 0)));
    def(i, &object, "setPrototypeOf", |i, _t, a| {
        let o = arg(&a, 0);
        let p = arg(&a, 1);
        if matches!(o, Value::Undefined | Value::Null) || !matches!(p, Value::Obj(_) | Value::Null) {
            return i.throw("TypeError", "Object.setPrototypeOf needs an object, and an object or null for its prototype");
        }
        if !i.set_prototype(&o, &p)? {
            return i.throw("TypeError", "the object's prototype can't be changed to that");
        }
        Ok(o)
    });
    for (name, level) in [("freeze", crate::interp::FROZEN), ("seal", crate::interp::SEALED), ("preventExtensions", crate::interp::NON_EXTENSIBLE)] {
        def(i, &object, name, move |_i, _t, a| {
            let o = arg(&a, 0);
            if let Value::Obj(oo) = &o {
                if Interp::proxy_parts(&o).is_none() {
                    oo.borrow_mut().lock_down(level);
                }
            }
            Ok(o)
        });
    }
    // Primitives count as frozen, sealed and not extensible.
    for (name, level) in [("isFrozen", crate::interp::FROZEN), ("isSealed", crate::interp::SEALED)] {
        def(i, &object, name, move |_i, _t, a| Ok(Value::Bool(match &arg(&a, 0) {
            Value::Obj(o) => o.borrow().is_locked(level),
            _ => true,
        })));
    }
    def(i, &object, "isExtensible", |_i, _t, a| Ok(Value::Bool(match &arg(&a, 0) {
        Value::Obj(o) => o.borrow().lock == 0,
        _ => false,
    })));
    def(i, &object, "defineProperty", |i, _t, a| {
        let (o, desc) = (arg(&a, 0), arg(&a, 2));
        let k = i.key(&arg(&a, 1))?;
        let Value::Obj(oo) = &o else { return i.throw("TypeError", "defineProperty on a non-object") };
        if !define_own(i, oo, &k, &desc)? {
            return i.throw("TypeError", &format!("can't define property \"{k}\": the proxy refused"));
        }
        Ok(o)
    });
    def(i, &object, "getOwnPropertyNames", |i, _t, a| {
        let o = i.to_object(&arg(&a, 0))?;
        let keys: Vec<Value> = i.own_property_keys(&o)?.into_iter().filter(|k| !matches!(k, Value::Str(s) if s.starts_with("\0@"))).collect();
        Ok(i.array(keys))
    });
    def(i, &object, "getOwnPropertySymbols", |i, _t, a| {
        let keys: Vec<Value> = match &arg(&a, 0) {
            Value::Obj(o) => o.borrow().entries().filter(|(k, _, _)| k.starts_with("\0@")).map(|(k, _, _)| Value::Str(k.clone().into())).collect(),
            _ => Vec::new(),
        };
        Ok(i.array(keys))
    });
    def(i, &object, "getOwnPropertyDescriptor", |i, _t, a| {
        let o = arg(&a, 0);
        let k = i.key(&arg(&a, 1))?;
        own_descriptor(i, &o, &k)
    });
    def(i, &op, "propertyIsEnumerable", |i, t, a| {
        let k = i.key(&arg(&a, 0))?;
        let t = i.to_object(&t)?;
        let own = i.has_own(&t, &k)?;
        let Value::Obj(o) = &t else { return Ok(Value::Bool(false)) };
        let b = o.borrow();
        // A string's indices and an array's elements are enumerable; `length` isn't.
        let indexed = matches!(&b.kind, Kind::Boxed(Value::Str(_)) | Kind::Array(_)) && k.parse::<usize>().is_ok();
        let length = matches!(&b.kind, Kind::Boxed(Value::Str(_)) | Kind::Array(_)) && &*k == "length";
        Ok(Value::Bool(own && !length && (indexed || b.is_enumerable(&k))))
    });

    // ---------------------------------------------------------- Function
    let fp = i.function_proto.clone();
    fp.borrow_mut().set_hidden("name", Value::Str("".into()));
    def(i, &fp, "\0@hasInstance", |i, t, a| Ok(Value::Bool(i.ordinary_has_instance(&arg(&a, 0), &t)?)));
    if let Some(Slot::Data(Value::Obj(f))) = fp.borrow().get_own("\0@hasInstance") {
        f.borrow_mut().set_hidden("name", Value::Str("[Symbol.hasInstance]".into()));
        f.borrow_mut().set_hidden("length", Value::Num(1.0));
    }
    fp.borrow_mut().set_enumerable("\0@hasInstance", false);
    fp.borrow_mut().set_readonly("\0@hasInstance", true);
    fp.borrow_mut().set_configurable("\0@hasInstance", false);
    def(i, &fp, "call", |i, t, a| i.call(&t, arg(&a, 0), a.into_iter().skip(1).collect()));
    def(i, &fp, "apply", |i, t, a| {
        let args = match arg(&a, 1) {
            Value::Undefined | Value::Null => Vec::new(),
            v => list_from_array_like(i, &v)?,
        };
        i.call(&t, arg(&a, 0), args)
    });
    for (name, slot) in [("call", 0), ("apply", 1)] {
        if let Some(Slot::Data(Value::Obj(f))) = fp.borrow().get_own(name) {
            if slot == 0 { i.fn_call = Some(f.clone()) } else { i.fn_apply = Some(f.clone()) }
        }
    }
    def(i, &fp, "bind", |i, t, a| {
        let (f, this) = (t, arg(&a, 0));
        let bound: Vec<Value> = a.into_iter().skip(1).collect();
        let name = match i.get(&f, "name")? {
            Value::Str(s) => format!("bound {s}"),
            _ => "bound ".into(),
        };
        let length = match i.get(&f, "length")? {
            Value::Num(n) => (n - bound.len() as f64).max(0.0),
            _ => 0.0,
        };
        let target = f.clone();
        let g = i.native(move |i, t, more| {
            let mut all = bound.clone();
            all.extend(more);
            // `new` on a bound function constructs the function it's bound to.
            if matches!(&t, Value::Obj(o) if o.borrow().get_own("__new__").is_some()) {
                return i.construct(&f, all);
            }
            i.call(&f, this.clone(), all)
        });
        if let Value::Obj(o) = &g {
            let mut b = o.borrow_mut();
            b.set_hidden("\0bound_target", target);
            b.set_hidden("name", Value::Str(name.into()));
            b.set_hidden("length", Value::Num(length));
        }
        Ok(g)
    });
    def(i, &fp, "toString", |i, t, _a| {
        let (src, class_ctor) = match &t {
            Value::Obj(o) => match &o.borrow().kind {
                Kind::Function(Callable::Closure(c)) => (c.code.src.clone(), c.code.class_ctor),
                Kind::Function(_) => (None, false),
                // A callable proxy reads as a built-in function.
                Kind::Proxy(..) if Interp::is_callable(&t) => return Ok(Value::Str("function () { [native code] }".into())),
                _ => return i.throw("TypeError", "Function.prototype.toString requires that 'this' be a Function"),
            },
            _ => return i.throw("TypeError", "Function.prototype.toString requires that 'this' be a Function"),
        };
        if let Some(src) = src {
            return Ok(Value::Str(src.text().into()));
        }
        let n = i.get(&t, "name")?;
        let n = i.to_str(&n)?;
        Ok(Value::Str(if class_ctor { format!("class {n} {{ }}") } else { format!("function {n}() {{ [native code] }}") }.into()))
    });
    // new Function(a, b, body): compiled from source, in the global scope.
    let maker = |i: &Interp, word: &'static str| {
        i.native(move |i, _t, a| {
            let mut parts = Vec::new();
            for v in &a {
                parts.push(i.to_str(v)?.to_string());
            }
            let body = parts.pop().unwrap_or_default();
            let src = format!("({word} anonymous({}\n) {{\n{body}\n}})", parts.join(","));
            let realm = i.realm;
            i.eval_in_realm(realm, &src, None)
        })
    };
    let fv = maker(i, "function");
    // The same for what waits; these are only reached through a function's `constructor`.
    let made = [None, Some(i.generator_proto.clone()), Some(i.async_generator_proto.clone())];
    for (n, (word, name)) in [("async function", "AsyncFunction"), ("function*", "GeneratorFunction"), ("async function*", "AsyncGeneratorFunction")].into_iter().enumerate() {
        let proto = i.waiting_protos[n].clone();
        let c = maker(i, word);
        if let Value::Obj(co) = &c {
            let mut co = co.borrow_mut();
            co.set_hidden("prototype", Value::Obj(proto.clone()));
            co.set_hidden("name", Value::Str(name.into()));
            co.set_hidden("length", Value::Num(1.0));
            if let Value::Obj(f) = &fv {
                co.set_proto(Some(f.clone()));
            }
        }
        let mut p = proto.borrow_mut();
        p.set_hidden("constructor", c);
        p.set_hidden("\0@toStringTag", Value::Str(name.into()));
        if let Some(g) = &made[n] {
            p.set_hidden("prototype", Value::Obj(g.clone()));
            g.borrow_mut().set_hidden("constructor", Value::Obj(proto.clone()));
        }
    }
    if let Value::Obj(fo) = &fv {
        fo.borrow_mut().set_own("prototype", Value::Obj(fp.clone()));
    }
    // (Class helpers copy members whose `constructor` is Object as plain objects.)
    fp.borrow_mut().set_hidden("constructor", fv.clone());
    global(i, "Function", fv);
    // eval: indirect (global) eval, which is what most code needs.
    // What the code throws comes out unchanged; promise reactions wait for the caller's turn to end.
    let eval = i.native(|i, _t, a| match arg(&a, 0) {
        Value::Str(src) => {
            let realm = i.realm;
            i.eval_in_realm(realm, &src, None)
        }
        other => Ok(other),
    });
    global(i, "eval", eval);

    // ---------------------------------------------------------- Array
    let ap = i.array_proto.clone();
    let array = ctor(i, "Array", &ap, |i, _t, a| {
        Ok(match a.as_slice() {
            [Value::Num(n)] if *n < 0.0 || n.fract() != 0.0 || *n > 4294967295.0 => return i.throw("RangeError", "invalid array length"),
            [Value::Num(n)] => i.array(vec![Value::Undefined; (*n as usize).min(GROWTH)]),
            _ => i.array(a),
        })
    });
    i.array_ctor = Value::Obj(array.clone());
    // Array.prototype[Symbol.unscopables]: the names `with` statements skip.
    let unscopables = Rc::new(RefCell::new(crate::interp::Object::new(None, Kind::Plain)));
    for k in ["at", "copyWithin", "entries", "fill", "find", "findIndex", "findLast", "findLastIndex", "flat", "flatMap", "includes", "keys", "toReversed", "toSorted", "toSpliced", "values"] {
        unscopables.borrow_mut().set_own(k, Value::Bool(true));
    }
    ap.borrow_mut().set_hidden("\0@unscopables", Value::Obj(unscopables));
    def(i, &array, "isArray", |_i, _t, a| {
        let mut v = arg(&a, 0);
        while let Some((t, _)) = Interp::proxy_parts(&v) {
            v = t;
        }
        Ok(Value::Bool(matches!(v, Value::Obj(o) if o.borrow().is_array())))
    });
    def(i, &array, "from", |i, t, a| {
        let f = arg(&a, 1);
        if !matches!(f, Value::Undefined) && !Interp::is_callable(&f) {
            return i.throw("TypeError", "Array.from: the map function isn't callable");
        }
        let this = arg(&a, 2);
        let mut v = Vec::new();
        let src = arg(&a, 0);
        if matches!(src, Value::Undefined | Value::Null) {
            return i.throw("TypeError", "Array.from: can't convert undefined or null to an object");
        }
        let mut each = |i: &mut Interp, x: Value| {
            let x = if matches!(f, Value::Undefined) { x } else { i.call(&f, this.clone(), vec![x, Value::Num(v.len() as f64)])? };
            v.push(x);
            Ok(())
        };
        let iterable = matches!(src, Value::Str(_)) || {
            let it = i.get(&src, crate::promise::SYM_ITERATOR)?;
            !matches!(it, Value::Undefined | Value::Null)
        };
        if iterable {
            i.iterate_each(&src, &mut each)?;
        } else {
            // An array-like: `length`, then each index.
            let n = like_len(i, &src)?;
            for k in 0..n.min(GROWTH) {
                i.still(k)?;
                let x = i.get(&src, &k.to_string())?;
                each(i, x)?;
            }
        }
        construct_from(i, &t, v)
    });
    // On another constructor (Array.of.call(C, ...)), the result is a new C.
    fn construct_from(i: &mut Interp, t: &Value, items: Vec<Value>) -> Res<Value> {
        let is_array = matches!((t, &i.array_ctor), (Value::Obj(a), Value::Obj(b)) if Rc::ptr_eq(a, b));
        let ctor = matches!(t, Value::Obj(o) if matches!(o.borrow().kind, Kind::Function(_)));
        if is_array || !ctor {
            return Ok(i.array(items));
        }
        let n = items.len();
        let target = i.construct(t, vec![Value::Num(n as f64)])?;
        for (k, x) in items.into_iter().enumerate() {
            i.set(&target, &k.to_string(), x)?;
        }
        i.set(&target, "length", Value::Num(n as f64))?;
        Ok(target)
    }
    def(i, &array, "of", |i, t, a| construct_from(i, &t, a));
    /// An array-like's `length` (for the generic push and pop).
    fn like_len(i: &mut Interp, t: &Value) -> Res<usize> {
        let len = i.get(t, "length")?;
        let n = i.to_number(&len)?;
        Ok(if n.is_finite() && n > 0.0 { (n as usize).min(1 << 53) } else { 0 })
    }
    fn is_array(t: &Value) -> bool {
        matches!(t, Value::Obj(o) if matches!(o.borrow().kind, Kind::Array(_)))
    }
    // On array-likes these touch only the end (copying the whole object each
    // time made building one with push.apply quadratic).
    def(i, &ap, "push", |i, t, a| {
        if matches!(&t, Value::Obj(o) if o.borrow().fixed_len) {
            return i.throw("TypeError", "can't push to an array whose length is read-only");
        }
        if is_array(&t) {
            return with_array(i, &t, |arr| {
                arr.extend(a);
                Value::Num(arr.len() as f64)
            });
        }
        let n = like_len(i, &t)?;
        let total = n + a.len();
        if total > (1usize << 53) - 1 {
            return i.throw("TypeError", "pushing past the largest array length");
        }
        for (k, x) in a.into_iter().enumerate() {
            put(i, &t, &(n + k).to_string(), x)?;
        }
        put(i, &t, "length", Value::Num(total as f64))?;
        Ok(Value::Num(total as f64))
    });
    def(i, &ap, "pop", |i, t, _a| {
        if is_array(&t) {
            return with_array(i, &t, |arr| arr.pop().unwrap_or(Value::Undefined));
        }
        let n = like_len(i, &t)?;
        if n == 0 {
            i.set(&t, "length", Value::Num(0.0))?;
            return Ok(Value::Undefined);
        }
        let k = (n - 1).to_string();
        let v = i.get(&t, &k)?;
        i.delete_property(&t, &k)?;
        i.set(&t, "length", Value::Num((n - 1) as f64))?;
        Ok(v)
    });
    def(i, &ap, "shift", |i, t, _a| with_array(i, &t, |arr| if arr.is_empty() { Value::Undefined } else { arr.remove(0) }));
    def(i, &ap, "unshift", |i, t, a| {
        if matches!(&t, Value::Obj(o) if o.borrow().fixed_len) {
            return i.throw("TypeError", "can't unshift onto an array whose length is read-only");
        }
        if !is_array(&t) && a.is_empty() {
            // Nothing moves: only the length is written back.
            let t = i.to_object(&t)?;
            let n = like_len(i, &t)?;
            put(i, &t, "length", Value::Num(n as f64))?;
            return Ok(Value::Num(n as f64));
        }
        with_array(i, &t, |arr| {
            arr.splice(0..0, a);
            Value::Num(arr.len() as f64)
        })
    });
    def(i, &ap, "slice", |i, t, a| {
        if matches!(t, Value::Obj(ref o) if matches!(o.borrow().kind, Kind::Plain)) {
            // An array-like: read just the slice (its length can pass 2^32).
            let len = like_len(i, &t)?;
            let s = rel_big(int_arg(i, &a, 0, 0.0)?, len);
            let e = rel_big(int_arg(i, &a, 1, len as f64)?, len);
            let mut out = Vec::new();
            for k in s..e.max(s).min(s + GROWTH) {
                out.push(i.get(&t, &k.to_string())?);
            }
            return Ok(i.array(out));
        }
        let v = items(i, &t)?;
        let s = rel(int_arg(i, &a, 0, 0.0)?, v.len());
        let e = rel(int_arg(i, &a, 1, v.len() as f64)?, v.len());
        let out = if s < e { v[s..e].to_vec() } else { Vec::new() };
        let n = out.len();
        species_result(i, &t, out, n, true)
    });
    def(i, &ap, "splice", |i, t, a| {
        if generic_like(&t) {
            // The new length is checked before anything is read or written.
            let len = like_len(i, &t)?;
            let s = rel_big(int_arg(i, &a, 0, 0.0)?, len);
            let count = match a.len() {
                0 => 0,
                1 => len - s,
                _ => (int_arg(i, &a, 1, 0.0)?.max(0.0) as usize).min(len - s),
            };
            if (len - count) as f64 + a.len().saturating_sub(2) as f64 > MAX_SAFE {
                return i.throw("TypeError", "the result would be longer than the largest array-like");
            }
        }
        let len = items(i, &t)?.len();
        let s = rel(int_arg(i, &a, 0, 0.0)?, len);
        let count = if a.len() < 2 { len - s } else { (int_arg(i, &a, 1, 0.0)?.max(0.0) as usize).min(len - s) };
        let insert: Vec<Value> = a.into_iter().skip(2).collect();
        let removed = with_array(i, &t, |arr| arr.splice(s..s + count, insert).collect::<Vec<_>>())?;
        species_result(i, &t, removed, count, true)
    });
    def(i, &ap, "concat", |i, t, a| {
        let mut v = Vec::new();
        let this = match &t {
            Value::Undefined | Value::Null => return i.throw("TypeError", "Array.prototype.concat called on null or undefined"),
            Value::Obj(_) => t.clone(),
            p => i.to_object(p)?,
        };
        for x in std::iter::once(this).chain(a) {
            // Spread when [Symbol.isConcatSpreadable] says so, else when it's an array.
            let spread = match &x {
                Value::Obj(o) => {
                    let s = i.get(&x, "\0@isConcatSpreadable")?;
                    if matches!(s, Value::Undefined) {
                        o.borrow().is_array() || matches!(Interp::proxy_parts(&x), Some((Value::Obj(p), _)) if p.borrow().is_array())
                    } else {
                        Interp::truthy(&s)
                    }
                }
                _ => false,
            };
            if spread {
                v.extend(items(i, &x)?);
            } else {
                v.push(x);
            }
        }
        species_result(i, &t, v, 0, true)
    });
    def(i, &ap, "join", |i, t, a| {
        let sep = match arg(&a, 0) {
            Value::Undefined => ",".into(),
            s => i.to_str(&s)?,
        };
        let v = items(i, &t)?;
        let parts = v.iter().map(|x| if matches!(x, Value::Undefined | Value::Null) { Ok("".into()) } else { i.to_str(x) }).collect::<Res<Vec<Rc<str>>>>()?;
        Ok(Value::Str(parts.join(&sep).into()))
    });
    def(i, &ap, "toString", |i, t, _a| {
        let join = i.get(&t, "join")?;
        i.call(&join, t, vec![])
    });
    def(i, &ap, "reverse", |i, t, _a| {
        with_array(i, &t, |arr| arr.reverse())?;
        Ok(t)
    });
    // indexOf, lastIndexOf and includes: on an array-like, look at just the
    // indices asked about; an empty one never reads `fromIndex`.
    fn generic_like(t: &Value) -> bool {
        matches!(t, Value::Obj(o) if matches!(o.borrow().kind, Kind::Plain))
    }
    def(i, &ap, "indexOf", |i, t, a| {
        let x = arg(&a, 0);
        if generic_like(&t) {
            let len = like_len(i, &t)?;
            if len == 0 {
                return Ok(Value::Num(-1.0));
            }
            let s = rel_big(int_arg(i, &a, 1, 0.0)?, len);
            for k in s..len.min(s + GROWTH) {
                let key = k.to_string();
                if i.has(&t, &key)? && Interp::strict_eq(&i.get(&t, &key)?, &x) {
                    return Ok(Value::Num(k as f64));
                }
            }
            return Ok(Value::Num(-1.0));
        }
        let v = items(i, &t)?;
        if v.is_empty() {
            return Ok(Value::Num(-1.0));
        }
        let s = rel(int_arg(i, &a, 1, 0.0)?, v.len());
        Ok(Value::Num(v[s..].iter().position(|y| Interp::strict_eq(&x, y)).map(|p| (p + s) as f64).unwrap_or(-1.0)))
    });
    def(i, &ap, "lastIndexOf", |i, t, a| {
        if generic_like(&t) {
            let x = arg(&a, 0);
            let len = like_len(i, &t)?;
            if len == 0 {
                return Ok(Value::Num(-1.0));
            }
            let n = if a.len() > 1 { int_arg(i, &a, 1, 0.0)? } else { len as f64 - 1.0 };
            let start = if n < 0.0 { len as f64 + n } else { n.min(len as f64 - 1.0) };
            if start < 0.0 {
                return Ok(Value::Num(-1.0));
            }
            let start = start as usize;
            for k in (start.saturating_sub(GROWTH)..=start).rev() {
                let key = k.to_string();
                if i.has(&t, &key)? && Interp::strict_eq(&i.get(&t, &key)?, &x) {
                    return Ok(Value::Num(k as f64));
                }
            }
            return Ok(Value::Num(-1.0));
        }
        let v = items(i, &t)?;
        if v.is_empty() {
            return Ok(Value::Num(-1.0));
        }
        let x = arg(&a, 0);
        let n = if a.len() > 1 { int_arg(i, &a, 1, 0.0)? } else { v.len() as f64 - 1.0 };
        let k = if n < 0.0 { v.len() as f64 + n } else { n.min(v.len() as f64 - 1.0) };
        if k < 0.0 {
            return Ok(Value::Num(-1.0));
        }
        Ok(Value::Num(v[..=k as usize].iter().rposition(|y| Interp::strict_eq(&x, y)).map(|p| p as f64).unwrap_or(-1.0)))
    });
    def(i, &ap, "includes", |i, t, a| {
        let x = arg(&a, 0);
        if generic_like(&t) {
            let len = like_len(i, &t)?;
            if len == 0 {
                return Ok(Value::Bool(false));
            }
            let s = rel_big(int_arg(i, &a, 1, 0.0)?, len);
            for k in s..len.min(s + GROWTH) {
                if Interp::same_value_zero(&i.get(&t, &k.to_string())?, &x) {
                    return Ok(Value::Bool(true));
                }
            }
            return Ok(Value::Bool(false));
        }
        let v = items(i, &t)?;
        if v.is_empty() {
            return Ok(Value::Bool(false));
        }
        let s = rel(int_arg(i, &a, 1, 0.0)?, v.len());
        Ok(Value::Bool(v[s..].iter().any(|y| Interp::same_value_zero(&x, y))))
    });
    def(i, &ap, "copyWithin", |i, t, a| {
        let len = items(i, &t)?.len();
        let to = rel(int_arg(i, &a, 0, 0.0)?, len);
        let from = rel(int_arg(i, &a, 1, 0.0)?, len);
        let end = rel(int_arg(i, &a, 2, len as f64)?, len);
        let count = end.saturating_sub(from).min(len - to);
        if count > 0 {
            with_array(i, &t, |arr| {
                let part: Vec<Value> = arr[from..from + count].to_vec();
                arr[to..to + count].clone_from_slice(&part);
            })?;
        }
        Ok(t)
    });
    def(i, &ap, "toReversed", |i, t, _a| {
        let mut v = items(i, &t)?;
        v.reverse();
        Ok(i.array(v))
    });
    def(i, &ap, "toSorted", |i, t, a| {
        let cmp = arg(&a, 0);
        if !matches!(cmp, Value::Undefined) && !Interp::is_callable(&cmp) {
            return i.throw("TypeError", "The comparison function must be either a function or undefined");
        }
        let mut v = items(i, &t)?;
        sort_values(i, &mut v, &cmp)?;
        Ok(i.array(v))
    });
    def(i, &ap, "toSpliced", |i, t, a| {
        if generic_like(&t) {
            // An array-like: lengths are checked first, then only the kept
            // elements are read.
            let len = like_len(i, &t)?;
            let s = rel_big(int_arg(i, &a, 0, 0.0)?, len);
            let count = match a.len() {
                0 => 0,
                1 => len - s,
                _ => (int_arg(i, &a, 1, 0.0)?.max(0.0) as usize).min(len - s),
            };
            let insert: Vec<Value> = a.into_iter().skip(2).collect();
            let new_len = (len - count) as f64 + insert.len() as f64;
            if new_len > MAX_SAFE {
                return i.throw("TypeError", "the result would be longer than the largest array-like");
            }
            if new_len > GROWTH as f64 {
                return i.throw("RangeError", "invalid array length");
            }
            let mut out = Vec::with_capacity(new_len as usize);
            for k in 0..s {
                out.push(i.get(&t, &k.to_string())?);
            }
            out.extend(insert);
            for k in s + count..len {
                out.push(i.get(&t, &k.to_string())?);
            }
            return Ok(i.array(out));
        }
        let mut v = items(i, &t)?;
        let len = v.len();
        let s = rel(int_arg(i, &a, 0, 0.0)?, len);
        let count = match a.len() {
            0 => 0,
            1 => len - s,
            _ => (int_arg(i, &a, 1, 0.0)?.max(0.0) as usize).min(len - s),
        };
        v.splice(s..s + count, a.into_iter().skip(2));
        Ok(i.array(v))
    });
    def(i, &ap, "with", |i, t, a| {
        let mut v = items(i, &t)?;
        let n = int_arg(i, &a, 0, 0.0)?;
        let k = if n < 0.0 { v.len() as f64 + n } else { n };
        if k < 0.0 || k >= v.len() as f64 {
            return i.throw("RangeError", "Invalid index");
        }
        v[k as usize] = arg(&a, 1);
        Ok(i.array(v))
    });
    def(i, &ap, "toLocaleString", |i, t, _a| {
        let v = items(i, &t)?;
        let mut parts = Vec::with_capacity(v.len());
        for x in v {
            if matches!(x, Value::Undefined | Value::Null) {
                parts.push(String::new());
                continue;
            }
            let f = i.get(&x, "toLocaleString")?;
            let r = if Interp::is_callable(&f) { i.call(&f, x, vec![])? } else { x };
            parts.push(i.to_str(&r)?.to_string());
        }
        Ok(Value::Str(parts.join(",").into()))
    });
    def(i, &ap, "at", |i, t, a| {
        let v = items(i, &t)?;
        let n = int_arg(i, &a, 0, 0.0)?;
        let k = if n < 0.0 { v.len() as f64 + n } else { n };
        Ok(if k >= 0.0 { v.get(k as usize).cloned().unwrap_or(Value::Undefined) } else { Value::Undefined })
    });
    // The callback methods.
    fn each(i: &mut Interp, t: &Value, a: &[Value], mut f: impl FnMut(&mut Interp, usize, &Value, Value) -> Res<bool>) -> Res<()> {
        // An array is read as it goes: callbacks can change it.
        if let Value::Obj(o) = t {
            let len = match &o.borrow().kind {
                Kind::Array(v) => Some(v.len()),
                _ => None,
            };
            if let Some(len) = len {
                let cb = arg(a, 0);
                if !Interp::is_callable(&cb) {
                    return i.throw("TypeError", "callback is not a function");
                }
                let this = arg(a, 1);
                for k in 0..len {
                    let x = match &o.borrow().kind {
                        Kind::Array(v) => v.get(k).cloned(),
                        _ => None,
                    };
                    let Some(x) = x else { break };
                    let r = i.call_with(&cb, &this, [x.clone(), Value::Num(k as f64), t.clone()])?;
                    if !f(i, k, &x, r)? {
                        break;
                    }
                }
                return Ok(());
            }
        }
        let v = items(i, t)?;
        let cb = arg(a, 0);
        if !Interp::is_callable(&cb) {
            return i.throw("TypeError", "callback is not a function");
        }
        let this = arg(a, 1);
        for (k, x) in v.iter().enumerate() {
            let r = i.call_with(&cb, &this, [x.clone(), Value::Num(k as f64), t.clone()])?;
            if !f(i, k, x, r)? {
                break;
            }
        }
        Ok(())
    }
    def(i, &ap, "forEach", |i, t, a| {
        each(i, &t, &a, |_, _, _, _| Ok(true))?;
        Ok(Value::Undefined)
    });
    def(i, &ap, "map", |i, t, a| {
        let mut out = Vec::new();
        each(i, &t, &a, |_, _, _, r| {
            out.push(r);
            Ok(true)
        })?;
        let n = out.len();
        species_result(i, &t, out, n, false)
    });
    def(i, &ap, "filter", |i, t, a| {
        let mut out = Vec::new();
        each(i, &t, &a, |_, _, x, r| {
            if Interp::truthy(&r) {
                out.push(x.clone());
            }
            Ok(true)
        })?;
        species_result(i, &t, out, 0, false)
    });
    def(i, &ap, "find", |i, t, a| {
        let mut found = Value::Undefined;
        each(i, &t, &a, |_, _, x, r| {
            if Interp::truthy(&r) {
                found = x.clone();
                return Ok(false);
            }
            Ok(true)
        })?;
        Ok(found)
    });
    for (name, want_index) in [("findLast", false), ("findLastIndex", true)] {
        def(i, &ap, name, move |i, t, a| {
            let v = items(i, &t)?;
            let cb = arg(&a, 0);
            if !Interp::is_callable(&cb) {
                return i.throw("TypeError", "callback is not a function");
            }
            let this = arg(&a, 1);
            for (k, x) in v.iter().enumerate().rev() {
                let r = i.call_with(&cb, &this, [x.clone(), Value::Num(k as f64), t.clone()])?;
                if Interp::truthy(&r) {
                    return Ok(if want_index { Value::Num(k as f64) } else { x.clone() });
                }
            }
            Ok(if want_index { Value::Num(-1.0) } else { Value::Undefined })
        });
    }
    def(i, &ap, "findIndex", |i, t, a| {
        let mut found = -1.0;
        each(i, &t, &a, |_, k, _, r| {
            if Interp::truthy(&r) {
                found = k as f64;
                return Ok(false);
            }
            Ok(true)
        })?;
        Ok(Value::Num(found))
    });
    def(i, &ap, "some", |i, t, a| {
        let mut any = false;
        each(i, &t, &a, |_, _, _, r| {
            any = Interp::truthy(&r);
            Ok(!any)
        })?;
        Ok(Value::Bool(any))
    });
    def(i, &ap, "every", |i, t, a| {
        let mut all = true;
        each(i, &t, &a, |_, _, _, r| {
            all = Interp::truthy(&r);
            Ok(all)
        })?;
        Ok(Value::Bool(all))
    });
    for (name, right) in [("reduce", false), ("reduceRight", true)] {
        def(i, &ap, name, move |i, t, a| {
            let mut v = items(i, &t)?;
            if right {
                v.reverse();
            }
            let cb = arg(&a, 0);
            let n = v.len();
            let mut it = v.into_iter().enumerate();
            let mut acc = if a.len() > 1 {
                arg(&a, 1)
            } else {
                match it.next() {
                    Some((_, x)) => x,
                    None => return i.throw("TypeError", "reduce of an empty array with no initial value"),
                }
            };
            for (k, x) in it {
                // (Each element's own index: from the end, for reduceRight.)
                let at = if right { n - 1 - k } else { k };
                acc = i.call_with(&cb, &Value::Undefined, [acc, x, Value::Num(at as f64), t.clone()])?;
            }
            Ok(acc)
        });
    }
    def(i, &ap, "sort", |i, t, a| {
        let cmp = arg(&a, 0);
        if !matches!(cmp, Value::Undefined) && !Interp::is_callable(&cmp) {
            return i.throw("TypeError", "The comparison function must be either a function or undefined");
        }
        let t = match &t {
            Value::Undefined | Value::Null => return i.throw("TypeError", "Array.prototype.sort called on null or undefined"),
            Value::Obj(_) => t.clone(),
            p => i.to_object(p)?,
        };
        // Fewer than two elements: nothing to compare, nothing read.
        let len = match &t {
            Value::Obj(o) => match &o.borrow().kind {
                Kind::Array(v) => Some(v.len()),
                _ => None,
            },
            _ => None,
        };
        let len = match len {
            Some(n) => n,
            None => like_len(i, &t)?,
        };
        if len < 2 {
            return Ok(t);
        }
        let mut v = items(i, &t)?;
        sort_values(i, &mut v, &arg(&a, 0))?;
        with_array(i, &t, |arr| *arr = v)?;
        Ok(t)
    });
    def(i, &ap, "fill", |i, t, a| {
        let x = arg(&a, 0);
        if generic_like(&t) {
            let len = like_len(i, &t)?;
            let s = rel_big(int_arg(i, &a, 1, 0.0)?, len);
            let e = rel_big(int_arg(i, &a, 2, len as f64)?, len);
            for k in s..e.max(s).min(s + GROWTH) {
                put(i, &t, &k.to_string(), x.clone())?;
            }
            return Ok(t);
        }
        let len = items(i, &t)?.len();
        let s = rel(int_arg(i, &a, 1, 0.0)?, len);
        let e = rel(int_arg(i, &a, 2, len as f64)?, len);
        with_array(i, &t, |arr| {
            for k in s..e.max(s) {
                arr[k] = x.clone();
            }
        })?;
        Ok(t)
    });
    def(i, &ap, "flat", |i, t, a| {
        fn flat(i: &mut Interp, v: Vec<Value>, depth: f64, out: &mut Vec<Value>) -> Res<()> {
            for x in v {
                let inner = match &x {
                    Value::Obj(o) if depth >= 1.0 => match &o.borrow().kind {
                        Kind::Array(a) if !o.borrow().arguments => Some(a.clone()),
                        _ => None,
                    },
                    _ => None,
                };
                match inner {
                    Some(a) => flat(i, a, depth - 1.0, out)?,
                    None => out.push(x),
                }
            }
            Ok(())
        }
        let v = items(i, &t)?;
        let d = int_arg(i, &a, 0, 1.0)?;
        let mut out = Vec::new();
        flat(i, v, d, &mut out)?;
        species_result(i, &t, out, 0, false)
    });
    def(i, &ap, "flatMap", |i, t, a| {
        let mut out = Vec::new();
        each(i, &t, &a, |i, _, _, r| {
            match &r {
                Value::Obj(o) if o.borrow().is_array() => out.extend(items(i, &r)?),
                _ => out.push(r),
            }
            Ok(true)
        })?;
        species_result(i, &t, out, 0, false)
    });
    def(i, &ap, "keys", |i, t, _a| {
        let n = items(i, &t)?.len();
        Ok(i.array((0..n).map(|k| Value::Num(k as f64)).collect()))
    });
    def(i, &ap, "values", |i, t, _a| {
        let v = items(i, &t)?;
        Ok(i.array(v))
    });
    def(i, &ap, "entries", |i, t, _a| {
        let v = items(i, &t)?;
        let out = v.into_iter().enumerate().map(|(k, x)| i.array(vec![Value::Num(k as f64), x])).collect();
        Ok(i.array(out))
    });

    // ---------------------------------------------------------- String
    let sp = i.string_proto.clone();
    // String(symbol) describes it (the one conversion of a symbol to a string that doesn't throw).
    let string = ctor(i, "String", &sp, |i, t, a| {
        let is_new = matches!(&t, Value::Obj(o) if o.borrow().get_own("__new__").is_some());
        let s = Value::Str(match a.first() {
            None => "".into(),
            Some(Value::Str(s)) if s.starts_with("\0@") && !is_new => format!("Symbol({})", crate::promise::symbol_description(s).unwrap_or_default()).into(),
            Some(v) => i.to_str(v)?.into(),
        });
        // `new String(x)` is a wrapper object; String(x) the primitive.
        if is_new { i.to_object(&s) } else { Ok(s) }
    });
    // Annex B's HTML methods ("a".bold() and the like).
    for (name, tag, attr) in [("anchor", "a", "name"), ("big", "big", ""), ("blink", "blink", ""), ("bold", "b", ""), ("fixed", "tt", ""), ("fontcolor", "font", "color"), ("fontsize", "font", "size"), ("italics", "i", ""), ("link", "a", "href"), ("small", "small", ""), ("strike", "strike", ""), ("sub", "sub", ""), ("sup", "sup", "")] {
        def(i, &sp, name, move |i, t, a| {
            if matches!(t, Value::Undefined | Value::Null) {
                return i.throw("TypeError", &format!("String.prototype.{name} called on null or undefined"));
            }
            let s = i.to_str(&t)?;
            let open = if attr.is_empty() {
                format!("<{tag}>")
            } else {
                let v = i.to_str(&arg(&a, 0))?;
                format!("<{tag} {attr}=\"{}\">", v.replace('"', "&quot;"))
            };
            Ok(Value::Str(format!("{open}{s}</{tag}>").into()))
        });
        sp.borrow_mut().set_enumerable(name, false);
    }
    def(i, &string, "fromCharCode", |i, _t, a| {
        let units: Vec<u16> = a.iter().map(|v| i.to_number(v).map(|n| n as u32 as u16)).collect::<Res<_>>()?;
        Ok(Value::Str(String::from_utf16_lossy(&units).into()))
    });
    def(i, &string, "fromCodePoint", |i, _t, a| {
        let mut out = String::new();
        for v in &a {
            let n = i.to_number(v)?;
            match (n.fract() == 0.0 && (0.0..=1_114_111.0).contains(&n)).then(|| char::from_u32(n as u32)) {
                Some(Some(c)) => out.push(c),
                Some(None) => out.push('\u{FFFD}'),
                None => {
                    let shown = i.to_str(v)?;
                    return i.throw("RangeError", &format!("Invalid code point {shown}"));
                }
            }
        }
        Ok(Value::Str(out.into()))
    });
    def(i, &string, "raw", |i, _t, a| {
        let strs = arg(&a, 0);
        let raw = i.get(&strs, "raw")?;
        let pieces = items(i, &raw)?;
        let mut out = String::new();
        for (k, p) in pieces.iter().enumerate() {
            out.push_str(&i.to_str(p)?);
            if k + 1 < pieces.len() {
                if let Some(v) = a.get(k + 1) {
                    out.push_str(&i.to_str(v)?);
                }
            }
        }
        Ok(Value::Str(out.into()))
    });
    def(i, &sp, "toString", |i, t, _a| Ok(Value::Str((this_str(i, &t)?).into())));
    def(i, &sp, "valueOf", |i, t, _a| Ok(Value::Str((this_str(i, &t)?).into())));
    def(i, &sp, "charAt", |i, t, a| {
        let s = this_str(i, &t)?;
        let k = int_arg(i, &a, 0, 0.0)?;
        Ok(if k < 0.0 {
            Value::Str("".into())
        } else {
            match crate::interp::string_at(&s, k as usize) {
                Value::Undefined => Value::Str("".into()),
                v => v,
            }
        })
    });
    def(i, &sp, "charCodeAt", |i, t, a| {
        let s = this_str(i, &t)?;
        let k = int_arg(i, &a, 0, 0.0)?;
        Ok(Value::Num(if k < 0.0 { f64::NAN } else { crate::interp::utf16_unit(&s, k as usize).map(|u| u as f64).unwrap_or(f64::NAN) }))
    });
    def(i, &sp, "codePointAt", |i, t, a| {
        let s = this_str(i, &t)?;
        let k = int_arg(i, &a, 0, 0.0)?;
        // The code point starting at UTF-16 unit k (a lone low half gives itself).
        let k = k.max(0.0) as usize;
        Ok(match crate::interp::utf16_unit(&s, k) {
            Some(hi @ 0xD800..=0xDBFF) => match crate::interp::utf16_unit(&s, k + 1) {
                Some(lo @ 0xDC00..=0xDFFF) => Value::Num((0x10000 + ((hi as u32 - 0xD800) << 10) + (lo as u32 - 0xDC00)) as f64),
                _ => Value::Num(hi as f64),
            },
            Some(u) => Value::Num(u as f64),
            None => Value::Undefined,
        })
    });
    // Positions are UTF-16 indexes, as JavaScript counts them.
    use crate::interp::{byte_at16, index16, slice16, utf16_len};
    let pos_arg = |i: &mut Interp, a: &[Value], k: usize, dflt: f64, len: usize| -> Res<usize> { Ok(int_arg(i, a, k, dflt)?.clamp(0.0, len as f64) as usize) };
    def(i, &sp, "indexOf", move |i, t, a| {
        let s = this_str(i, &t)?;
        let n = i.to_str(&arg(&a, 0))?;
        let start = if a.len() < 2 { 0 } else { byte_at16(&s, pos_arg(i, &a, 1, 0.0, utf16_len(&s))?) };
        Ok(Value::Num(find_text(&s[start..], &n).map(|p| index16(&s, start + p) as f64).unwrap_or(-1.0)))
    });
    def(i, &sp, "lastIndexOf", move |i, t, a| {
        let s = this_str(i, &t)?;
        let n = i.to_str(&arg(&a, 0))?;
        let len = utf16_len(&s);
        let from = match arg(&a, 1) {
            Value::Undefined => len,
            v => {
                let f = i.to_number(&v)?;
                if f.is_nan() { len } else { f.clamp(0.0, len as f64) as usize }
            }
        };
        // The last match starting at or before `from`.
        let end = (crate::interp::place16(&s, from).0 + n.len()).min(s.len());
        let end = (0..=end).rev().find(|&b| s.is_char_boundary(b)).unwrap_or(0);
        Ok(Value::Num(s[..end].rfind(&*n).map(|p| index16(&s, p) as f64).unwrap_or(-1.0)))
    });
    def(i, &sp, "includes", move |i, t, a| {
        let s = this_str(i, &t)?;
        let nv = arg(&a, 0);
        if crate::regexp::is_regexp(i, &nv)? {
            return i.throw("TypeError", "the first argument to includes can't be a regular expression");
        }
        let n = i.to_str(&nv)?;
        let start = if a.len() < 2 { 0 } else { byte_at16(&s, pos_arg(i, &a, 1, 0.0, utf16_len(&s))?) };
        Ok(Value::Bool(find_text(&s[start..], &n).is_some()))
    });
    def(i, &sp, "startsWith", move |i, t, a| {
        let s = this_str(i, &t)?;
        if crate::regexp::is_regexp(i, &arg(&a, 0))? {
            return i.throw("TypeError", "the first argument to startsWith can't be a regular expression");
        }
        let n = i.to_str(&arg(&a, 0))?;
        let from = pos_arg(i, &a, 1, 0.0, utf16_len(&s))?;
        Ok(Value::Bool(s[byte_at16(&s, from)..].starts_with(&*n)))
    });
    def(i, &sp, "endsWith", move |i, t, a| {
        let s = this_str(i, &t)?;
        if crate::regexp::is_regexp(i, &arg(&a, 0))? {
            return i.throw("TypeError", "the first argument to endsWith can't be a regular expression");
        }
        let n = i.to_str(&arg(&a, 0))?;
        let len = utf16_len(&s);
        let end = pos_arg(i, &a, 1, len as f64, len)?;
        Ok(Value::Bool(s[..byte_at16(&s, end)].ends_with(&*n)))
    });
    for name in ["slice", "substring", "substr"] {
        def(i, &sp, name, move |i, t, a| {
            let s = this_str(i, &t)?;
            let len = utf16_len(&s);
            let (start, end) = match name {
                "slice" => (rel(int_arg(i, &a, 0, 0.0)?, len), rel(int_arg(i, &a, 1, len as f64)?, len)),
                "substring" => {
                    let x = int_arg(i, &a, 0, 0.0)?.clamp(0.0, len as f64) as usize;
                    let y = int_arg(i, &a, 1, len as f64)?.clamp(0.0, len as f64) as usize;
                    (x.min(y), x.max(y))
                }
                _ => {
                    let x = rel(int_arg(i, &a, 0, 0.0)?, len);
                    let n = int_arg(i, &a, 1, (len - x) as f64)?.max(0.0) as usize;
                    (x, (x + n).min(len))
                }
            };
            Ok(Value::Str((slice16(&s, start, end)).into()))
        });
    }
    def(i, &sp, "toUpperCase", |i, t, _a| Ok(Value::Str(this_str(i, &t)?.to_uppercase().into())));
    def(i, &sp, "toLowerCase", |i, t, _a| Ok(Value::Str(this_str(i, &t)?.to_lowercase().into())));
    def(i, &sp, "toLocaleUpperCase", |i, t, _a| Ok(Value::Str(this_str(i, &t)?.to_uppercase().into())));
    def(i, &sp, "toLocaleLowerCase", |i, t, _a| Ok(Value::Str(this_str(i, &t)?.to_lowercase().into())));
    def(i, &sp, "trim", |i, t, _a| Ok(Value::Str(crate::interp::js_trim(&this_str(i, &t)?).into())));
    def(i, &sp, "trimStart", |i, t, _a| Ok(Value::Str(this_str(i, &t)?.trim_start_matches(crate::interp::is_js_space).into())));
    def(i, &sp, "normalize", |i, t, a| {
        let s = this_str(i, &t)?;
        let form = if matches!(arg(&a, 0), Value::Undefined) { "NFC".into() } else { i.to_str(&arg(&a, 0))? };
        let (compose, compat) = match &*form {
            "NFC" => (true, false),
            "NFKC" => (true, true),
            "NFD" => (false, false),
            "NFKD" => (false, true),
            _ => return i.throw("RangeError", "The normalization form should be one of NFC, NFD, NFKC, NFKD."),
        };
        if s.is_ascii() {
            return Ok(Value::Str(s.into()));
        }
        Ok(Value::Str(crate::normalize::normalize(&s, compose, compat).into()))
    });
    def(i, &sp, "isWellFormed", |i, t, _a| {
        this_str(i, &t)?;
        Ok(Value::Bool(true))
    });
    def(i, &sp, "toWellFormed", |i, t, _a| Ok(Value::Str((this_str(i, &t)?).into())));
    def(i, &sp, "trimEnd", |i, t, _a| Ok(Value::Str(this_str(i, &t)?.trim_end_matches(crate::interp::is_js_space).into())));
    for (name, start) in [("padStart", true), ("padEnd", false)] {
        def(i, &sp, name, move |i, t, a| {
            let s = this_str(i, &t)?;
            let target = int_arg(i, &a, 0, 0.0)?.max(0.0) as usize;
            let fill = match arg(&a, 1) {
                Value::Undefined => " ".into(),
                f => i.to_str(&f)?,
            };
            let len = utf16_len(&s);
            if target <= len || fill.is_empty() {
                return Ok(Value::Str(s.into()));
            }
            if target as f64 > 1e8 {
                return i.throw("RangeError", "invalid string length");
            }
            // The filler repeated to exactly the missing number of UTF-16 units.
            let mut pad = String::new();
            let mut have = 0;
            for c in fill.chars().cycle() {
                let w = c.len_utf16();
                if have + w > target - len {
                    if have < target - len {
                        pad.push('\u{FFFD}');
                    }
                    break;
                }
                pad.push(c);
                have += w;
            }
            Ok(Value::Str(if start { format!("{pad}{s}") } else { format!("{s}{pad}") }.into()))
        });
    }
    def(i, &sp, "repeat", |i, t, a| {
        let s = this_str(i, &t)?;
        let n = int_arg(i, &a, 0, 0.0)?;
        if n < 0.0 || n * s.len() as f64 > 1e8 {
            return i.throw("RangeError", "invalid repeat count");
        }
        Ok(Value::Str(s.repeat(n as usize).into()))
    });
    def(i, &sp, "concat", |i, t, a| {
        let mut s = this_str(i, &t)?.to_string();
        for x in a {
            s.push_str(&i.to_str(&x)?);
        }
        Ok(Value::Str(s.into()))
    });
    def(i, &sp, "at", |i, t, a| {
        let s = this_str(i, &t)?;
        let n = int_arg(i, &a, 0, 0.0)?;
        let k = if n < 0.0 { utf16_len(&s) as f64 + n } else { n };
        Ok(if k >= 0.0 { crate::interp::string_at(&s, k as usize) } else { Value::Undefined })
    });
    def(i, &sp, "split", |i, t, a| {
        let s = this_str(i, &t)?;
        let limit = match arg(&a, 1) {
            Value::Undefined => usize::MAX,
            l => i.to_number(&l)? as usize,
        };
        let parts: Vec<Value> = match arg(&a, 0) {
            Value::Undefined => vec![Value::Str(s.clone().into())],
            sep => {
                let sep = i.to_str(&sep)?;
                if sep.is_empty() {
                    s.chars().map(|c| Value::Str(c.to_string().into())).collect()
                } else {
                    s.split(&*sep).map(|p| Value::Str(p.into())).collect()
                }
            }
        };
        Ok(i.array(parts.into_iter().take(limit).collect()))
    });
    for (name, all) in [("replace", false), ("replaceAll", true)] {
        def(i, &sp, name, move |i, t, a| {
            let s = this_str(i, &t)?;
            let pat = i.to_str(&arg(&a, 0))?;
            let with = arg(&a, 1);
            let mut out = String::new();
            let mut rest: &str = &s;
            let mut offset = 0;
            loop {
                let Some(p) = rest.find(&*pat) else { break };
                out.push_str(&rest[..p]);
                let rep = if Interp::is_callable(&with) {
                    let r = i.call(&with, Value::Undefined, vec![Value::Str(pat.clone().into()), Value::Num(index16(&s, offset + p) as f64), Value::Str(s.clone().into())])?;
                    i.to_str(&r)?
                } else {
                    i.to_str(&with)?.replace("$&", &pat).into()
                };
                out.push_str(&rep);
                let adv = p + pat.len().max(1);
                if pat.is_empty() {
                    out.push_str(&rest[p..adv.min(rest.len())]);
                }
                offset += adv;
                rest = &rest[adv.min(rest.len())..];
                if !all || rest.is_empty() {
                    break;
                }
            }
            out.push_str(rest);
            Ok(Value::Str(out.into()))
        });
    }
    def(i, &sp, "localeCompare", |i, t, a| {
        let s = this_str(i, &t)?;
        let o = i.to_str(&arg(&a, 0))?;
        use crate::collate::{How, Tell};
        let mut how = How::default();
        let locale = match arg(&a, 1) {
            Value::Undefined => String::new(),
            Value::Obj(l) => {
                let first = i.get(&Value::Obj(l), "0")?;
                if matches!(first, Value::Undefined) { String::new() } else { i.to_str(&first)?.to_string() }
            }
            l => i.to_str(&l)?.to_string(),
        };
        how.locale = locale.split(['-', '_']).next().unwrap_or("");
        // "de-u-kn-true": options in the locale's name.
        how.numeric = locale.contains("-kn") && !locale.contains("-kn-false");
        let opts = arg(&a, 2);
        if let Value::Obj(_) = &opts {
            let word = |i: &mut Interp, k: &str| -> Res<Option<Rc<str>>> {
                Ok(match i.get(&opts, k)? {
                    Value::Undefined => None,
                    v => Some(i.to_str(&v)?.to_string().into()),
                })
            };
            match word(i, "sensitivity")?.as_deref() {
                Some("base") => how.tell = Tell::Base,
                Some("accent") => how.tell = Tell::Accent,
                Some("case") => how.tell = Tell::Case,
                None | Some("variant") => {}
                Some(_) => return i.throw("RangeError", "Value out of range for Intl.Collator options property sensitivity"),
            }
            how.upper_first = word(i, "caseFirst")?.as_deref() == Some("upper");
            if let Some(n) = word(i, "numeric")? {
                how.numeric = &*n != "false";
            }
            how.ignore_punctuation = Interp::truthy(&i.get(&opts, "ignorePunctuation")?);
        }
        Ok(Value::Num(match crate::collate::compare(&s, &o, &how) {
            std::cmp::Ordering::Less => -1.0,
            std::cmp::Ordering::Equal => 0.0,
            std::cmp::Ordering::Greater => 1.0,
        }))
    });

    // ---------------------------------------------------------- Number, Boolean
    let np = i.number_proto.clone();
    let number = ctor(i, "Number", &np, |i, t, a| {
        let n = Value::Num(match a.first() {
            None => 0.0,
            Some(v) => match i.to_numeric(v)? {
                Value::BigInt(b) => b.to_f64(),
                v => i.to_number(&v)?,
            },
        });
        if matches!(&t, Value::Obj(o) if o.borrow().get_own("__new__").is_some()) { i.to_object(&n) } else { Ok(n) }
    });
    number.borrow_mut().set_own("MAX_SAFE_INTEGER", Value::Num(9007199254740991.0));
    number.borrow_mut().set_own("MIN_SAFE_INTEGER", Value::Num(-9007199254740991.0));
    number.borrow_mut().set_own("EPSILON", Value::Num(f64::EPSILON));
    number.borrow_mut().set_own("MAX_VALUE", Value::Num(f64::MAX));
    number.borrow_mut().set_own("MIN_VALUE", Value::Num(5e-324));
    number.borrow_mut().set_own("POSITIVE_INFINITY", Value::Num(f64::INFINITY));
    number.borrow_mut().set_own("NEGATIVE_INFINITY", Value::Num(f64::NEG_INFINITY));
    number.borrow_mut().set_own("NaN", Value::Num(f64::NAN));
    def(i, &number, "isInteger", |_i, _t, a| Ok(Value::Bool(matches!(arg(&a, 0), Value::Num(n) if n.is_finite() && n.fract() == 0.0))));
    def(i, &number, "isSafeInteger", |_i, _t, a| Ok(Value::Bool(matches!(arg(&a, 0), Value::Num(n) if n.fract() == 0.0 && n.abs() <= 9007199254740991.0))));
    def(i, &number, "isFinite", |_i, _t, a| Ok(Value::Bool(matches!(arg(&a, 0), Value::Num(n) if n.is_finite()))));
    def(i, &number, "isNaN", |_i, _t, a| Ok(Value::Bool(matches!(arg(&a, 0), Value::Num(n) if n.is_nan()))));
    let this_num = |i: &mut Interp, t: &Value| -> Res<f64> {
        match t {
            Value::Num(n) => Ok(*n),
            Value::Obj(o) => match &o.borrow().kind {
                Kind::Boxed(Value::Num(n)) => Ok(*n),
                _ => Err(i.error("TypeError", "not a number")),
            },
            _ => Err(i.error("TypeError", "not a number")),
        }
    };
    def(i, &np, "toFixed", move |i, t, a| {
        let n = this_num(i, &t)?;
        let d = int_arg(i, &a, 0, 0.0)?;
        if !(0.0..=100.0).contains(&d) {
            return i.throw("RangeError", "toFixed() digits argument must be between 0 and 100");
        }
        Ok(Value::Str(if n.abs() >= 1e21 || !n.is_finite() { num_to_string(n) } else { to_fixed(n, d as usize) }.into()))
    });
    def(i, &np, "toExponential", move |i, t, a| {
        let n = this_num(i, &t)?;
        let f = int_arg(i, &a, 0, 0.0)?;
        if !n.is_finite() {
            return Ok(Value::Str(num_to_string(n).into()));
        }
        if !(0.0..=100.0).contains(&f) {
            return i.throw("RangeError", "toExponential() argument must be between 0 and 100");
        }
        let (digits, e) = if matches!(arg(&a, 0), Value::Undefined) { shortest_digits(n) } else { sig_digits(n, f as usize + 1) };
        Ok(Value::Str(exponential(n, &digits, e).into()))
    });
    def(i, &np, "toPrecision", move |i, t, a| {
        let n = this_num(i, &t)?;
        if matches!(arg(&a, 0), Value::Undefined) {
            return Ok(Value::Str(num_to_string(n).into()));
        }
        let p = int_arg(i, &a, 0, 0.0)?;
        if !n.is_finite() {
            return Ok(Value::Str(num_to_string(n).into()));
        }
        if !(1.0..=100.0).contains(&p) {
            return i.throw("RangeError", "toPrecision() argument must be between 1 and 100");
        }
        let p = p as usize;
        let (digits, e) = sig_digits(n, p);
        if e < -6 || e >= p as i32 {
            return Ok(Value::Str(exponential(n, &digits, e).into()));
        }
        let ds: String = digits.iter().map(|d| (b'0' + d) as char).collect();
        let body = if e >= 0 {
            let (int, frac) = ds.split_at(e as usize + 1);
            if frac.is_empty() { int.to_string() } else { format!("{int}.{frac}") }
        } else {
            format!("0.{}{ds}", "0".repeat((-(e + 1)) as usize))
        };
        Ok(Value::Str(if n < 0.0 { format!("-{body}") } else { body }.into()))
    });
    def(i, &np, "toString", move |i, t, a| {
        let n = this_num(i, &t)?;
        let radix = int_arg(i, &a, 0, 10.0)? as u32;
        if !(2..=36).contains(&radix) {
            return i.throw("RangeError", "toString() radix must be between 2 and 36");
        }
        if radix == 10 || !n.is_finite() {
            return Ok(Value::Str(num_to_string(n).into()));
        }
        if n.fract() != 0.0 || n.abs() >= 1e30 {
            return Ok(Value::Str(radix_string(n, radix).into()));
        }
        let mut x = n.abs() as u128;
        let mut digits = Vec::new();
        loop {
            digits.push(std::char::from_digit((x % radix as u128) as u32, radix).unwrap_or('0'));
            x /= radix as u128;
            if x == 0 {
                break;
            }
        }
        if n < 0.0 {
            digits.push('-');
        }
        Ok(Value::Str(digits.into_iter().rev().collect::<String>().into()))
    });
    def(i, &np, "valueOf", move |i, t, _a| Ok(Value::Num(this_num(i, &t)?)));
    def(i, &np, "toLocaleString", move |i, t, _a| {
        let n = this_num(i, &t)?;
        if n.fract() != 0.0 || !n.is_finite() {
            return Ok(Value::Str(num_to_string(n).into()));
        }
        // Thousands separators.
        let s = format!("{}", n.abs() as u128);
        let mut out = String::new();
        for (k, c) in s.chars().enumerate() {
            if k > 0 && (s.len() - k) % 3 == 0 {
                out.push(',');
            }
            out.push(c);
        }
        Ok(Value::Str(if n < 0.0 { format!("-{out}") } else { out }.into()))
    });
    // ---------------------------------------------------------- BigInt
    let gp = i.bigint_proto.clone();
    let bigint = ctor(i, "BigInt", &gp, |i, _t, a| {
        let v = i.to_primitive(&arg(&a, 0), true)?;
        match v {
            Value::Num(n) => match crate::bigint::BigInt::from_f64(n) {
                Some(b) => Ok(Value::BigInt(Rc::new(b))),
                None => i.throw("RangeError", &format!("{} can't be converted to BigInt because it isn't an integer", num_to_string(n))),
            },
            v => Ok(Value::BigInt(i.to_bigint(&v)?)),
        }
    });
    fn this_bigint(i: &mut Interp, t: &Value) -> Res<Rc<crate::bigint::BigInt>> {
        match t {
            Value::BigInt(b) => Ok(b.clone()),
            Value::Obj(o) => match &o.borrow().kind {
                Kind::Boxed(Value::BigInt(b)) => Ok(b.clone()),
                _ => i.throw("TypeError", "BigInt.prototype method called on a non-BigInt"),
            },
            _ => i.throw("TypeError", "BigInt.prototype method called on a non-BigInt"),
        }
    }
    def(i, &gp, "toString", |i, t, a| {
        let b = this_bigint(i, &t)?;
        let radix = if matches!(arg(&a, 0), Value::Undefined) { 10.0 } else { i.to_number(&arg(&a, 0))?.trunc() };
        if !(2.0..=36.0).contains(&radix) {
            return i.throw("RangeError", "toString() radix must be between 2 and 36");
        }
        Ok(Value::Str(b.to_string_radix(radix as u32).into()))
    });
    def(i, &gp, "toLocaleString", |i, t, _a| {
        let b = this_bigint(i, &t)?;
        let s = b.to_string_radix(10);
        let (sign, digits) = s.split_at(if b.is_negative() { 1 } else { 0 });
        let mut out = String::from(sign);
        for (k, c) in digits.chars().enumerate() {
            if k > 0 && (digits.len() - k) % 3 == 0 {
                out.push(',');
            }
            out.push(c);
        }
        Ok(Value::Str(out.into()))
    });
    def(i, &gp, "valueOf", |i, t, _a| Ok(Value::BigInt(this_bigint(i, &t)?)));
    gp.borrow_mut().set_own("\0@toStringTag", Value::Str("BigInt".into()));
    for (name, signed) in [("asIntN", true), ("asUintN", false)] {
        let f = i.native(move |i, _t, a| {
            let bits = i.to_number(&arg(&a, 0))?;
            let bits = if bits.is_nan() { 0.0 } else { bits.trunc() };
            if !(0.0..=9007199254740991.0).contains(&bits) {
                return i.throw("RangeError", "invalid bit count");
            }
            let b = i.to_bigint(&arg(&a, 1))?;
            let r = if signed { b.as_int_n(bits as u64) } else { b.as_uint_n(bits as u64) };
            match r {
                Ok(v) => Ok(Value::BigInt(Rc::new(v))),
                Err(e) => i.throw("RangeError", e),
            }
        });
        bigint.borrow_mut().set_own(name, f);
    }

    let bp = i.boolean_proto.clone();
    ctor(i, "Boolean", &bp, |i, t, a| {
        let b = Value::Bool(Interp::truthy(&arg(&a, 0)));
        if matches!(&t, Value::Obj(o) if o.borrow().get_own("__new__").is_some()) { i.to_object(&b) } else { Ok(b) }
    });
    fn this_boolean(i: &mut Interp, t: &Value, name: &str) -> Res<bool> {
        match t {
            Value::Bool(b) => Ok(*b),
            Value::Obj(o) if matches!(o.borrow().kind, Kind::Boxed(Value::Bool(_))) => match &o.borrow().kind {
                Kind::Boxed(Value::Bool(b)) => Ok(*b),
                _ => unreachable!(),
            },
            _ => i.throw("TypeError", &format!("Boolean.prototype.{name} needs a boolean")),
        }
    }
    def(i, &bp, "toString", |i, t, _a| Ok(Value::Str(if this_boolean(i, &t, "toString")? { "true" } else { "false" }.into())));
    def(i, &bp, "valueOf", |i, t, _a| Ok(Value::Bool(this_boolean(i, &t, "valueOf")?)));

    let parse_int = i.native(|i, _t, a| {
        let s = i.to_str(&arg(&a, 0))?;
        let mut t = crate::interp::js_trim(&s);
        let neg = t.starts_with('-');
        if t.starts_with(['-', '+']) {
            t = &t[1..];
        }
        let mut radix = int_arg(i, &a, 1, 0.0)? as u32;
        if (radix == 0 || radix == 16) && (t.starts_with("0x") || t.starts_with("0X")) {
            t = &t[2..];
            radix = 16;
        }
        if radix == 0 {
            radix = 10;
        }
        if !(2..=36).contains(&radix) {
            return Ok(Value::Num(f64::NAN));
        }
        let digits: String = t.chars().take_while(|c| c.is_digit(radix)).collect();
        if digits.is_empty() {
            return Ok(Value::Num(f64::NAN));
        }
        let mut n = 0f64;
        for c in digits.chars() {
            n = n * radix as f64 + c.to_digit(radix).unwrap_or(0) as f64;
        }
        Ok(Value::Num(if neg { -n } else { n }))
    });
    let parse_float = i.native(|i, _t, a| {
        let s = i.to_str(&arg(&a, 0))?;
        let t = s.trim_start_matches(crate::interp::is_js_space);
        if t.starts_with("Infinity") || t.starts_with("+Infinity") {
            return Ok(Value::Num(f64::INFINITY));
        }
        if t.starts_with("-Infinity") {
            return Ok(Value::Num(f64::NEG_INFINITY));
        }
        // The longest prefix that parses.
        let mut best = f64::NAN;
        let mut end = 0;
        for (k, c) in t.char_indices() {
            if !(c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-')) {
                break;
            }
            end = k + c.len_utf8();
            if let Ok(v) = t[..end].parse::<f64>() {
                best = v;
            }
        }
        let _ = end;
        Ok(Value::Num(best))
    });
    global(i, "parseInt", parse_int.clone());
    global(i, "parseFloat", parse_float.clone());
    number.borrow_mut().set_own("parseInt", parse_int);
    number.borrow_mut().set_own("parseFloat", parse_float);
    let is_nan = i.native(|i, _t, a| Ok(Value::Bool(i.to_number(&arg(&a, 0))?.is_nan())));
    global(i, "isNaN", is_nan);
    let is_finite = i.native(|i, _t, a| Ok(Value::Bool(i.to_number(&arg(&a, 0))?.is_finite())));
    global(i, "isFinite", is_finite);

    // ---------------------------------------------------------- Math
    let math = i.obj(Kind::Plain);
    let Value::Obj(mo) = &math else { unreachable!() };
    mo.borrow_mut().set_own("PI", Value::Num(std::f64::consts::PI));
    mo.borrow_mut().set_own("E", Value::Num(std::f64::consts::E));
    mo.borrow_mut().set_own("LN2", Value::Num(std::f64::consts::LN_2));
    mo.borrow_mut().set_own("LN10", Value::Num(std::f64::consts::LN_10));
    mo.borrow_mut().set_own("SQRT2", Value::Num(std::f64::consts::SQRT_2));
    let unary: &[(&str, fn(f64) -> f64)] = &[
        ("abs", f64::abs),
        ("floor", f64::floor),
        ("ceil", f64::ceil),
        ("trunc", f64::trunc),
        ("sqrt", f64::sqrt),
        ("cbrt", f64::cbrt),
        ("sin", f64::sin),
        ("cos", f64::cos),
        ("tan", f64::tan),
        ("asin", f64::asin),
        ("acos", f64::acos),
        ("atan", f64::atan),
        ("log", f64::ln),
        ("log2", f64::log2),
        ("log10", f64::log10),
        ("exp", f64::exp),
        ("sign", |x: f64| if x.is_nan() || x == 0.0 { x } else { x.signum() }),
        ("round", |x: f64| (x + 0.5).floor()),
        ("fround", |x: f64| x as f32 as f64),
        ("sinh", f64::sinh),
        ("cosh", f64::cosh),
        ("tanh", f64::tanh),
        ("asinh", f64::asinh),
        ("acosh", f64::acosh),
        ("atanh", f64::atanh),
        ("expm1", f64::exp_m1),
        ("log1p", f64::ln_1p),
        ("clz32", |x: f64| to_u32(x).leading_zeros() as f64),
    ];
    for &(name, f) in unary {
        def(i, mo, name, move |i, _t, a| Ok(Value::Num(f(i.to_number(&arg(&a, 0))?))));
    }
    def(i, mo, "pow", |i, _t, a| Ok(Value::Num(i.to_number(&arg(&a, 0))?.powf(i.to_number(&arg(&a, 1))?))));
    def(i, mo, "imul", |i, _t, a| {
        let x = to_u32(i.to_number(&arg(&a, 0))?);
        let y = to_u32(i.to_number(&arg(&a, 1))?);
        Ok(Value::Num(x.wrapping_mul(y) as i32 as f64))
    });
    def(i, mo, "atan2", |i, _t, a| Ok(Value::Num(i.to_number(&arg(&a, 0))?.atan2(i.to_number(&arg(&a, 1))?))));
    def(i, mo, "max", |i, _t, a| {
        let mut m = f64::NEG_INFINITY;
        for v in &a {
            let n = i.to_number(v)?;
            if n.is_nan() {
                return Ok(Value::Num(f64::NAN));
            }
            m = m.max(n);
        }
        Ok(Value::Num(m))
    });
    def(i, mo, "min", |i, _t, a| {
        let mut m = f64::INFINITY;
        for v in &a {
            let n = i.to_number(v)?;
            if n.is_nan() {
                return Ok(Value::Num(f64::NAN));
            }
            m = m.min(n);
        }
        Ok(Value::Num(m))
    });
    def(i, mo, "hypot", |i, _t, a| {
        // Infinity wins over NaN; scaled by the largest so big values don't overflow.
        let ns = a.iter().map(|v| i.to_number(v)).collect::<Res<Vec<f64>>>()?;
        if ns.iter().any(|n| n.is_infinite()) {
            return Ok(Value::Num(f64::INFINITY));
        }
        if ns.iter().any(|n| n.is_nan()) {
            return Ok(Value::Num(f64::NAN));
        }
        let big = ns.iter().fold(0.0f64, |m, n| m.max(n.abs()));
        if big == 0.0 {
            return Ok(Value::Num(0.0));
        }
        let s: f64 = ns.iter().map(|n| (n / big) * (n / big)).sum();
        Ok(Value::Num(big * s.sqrt()))
    });
    let seed = Rc::new(std::cell::Cell::new(
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(88172645463325252) | 1,
    ));
    def(i, mo, "random", move |_i, _t, _a| {
        let mut x = seed.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        seed.set(x);
        Ok(Value::Num((x >> 11) as f64 / (1u64 << 53) as f64))
    });
    mo.borrow_mut().set_own("\0@toStringTag", Value::Str("Math".into()));
    global(i, "Math", math);

    // ---------------------------------------------------------- JSON
    let json = i.obj(Kind::Plain);
    let Value::Obj(jo) = &json else { unreachable!() };
    def(i, jo, "stringify", |i, _t, a| crate::json::stringify(i, arg(&a, 0), &arg(&a, 1), &arg(&a, 2)));
    def(i, jo, "parse", |i, _t, a| {
        let s = i.to_str(&arg(&a, 0))?;
        let v = match crate::json::parse(i, &s) {
            Ok(v) => v,
            Err(at) => {
                let found = s.get(at..).and_then(|r| r.chars().next()).map_or("the end".to_string(), |c| format!("'{c}'"));
                return i.throw("SyntaxError", &format!("JSON.parse: unexpected {found} at position {at}"));
            }
        };
        let reviver = arg(&a, 1);
        if !Interp::is_callable(&reviver) {
            return Ok(v);
        }
        use volant_core::json::Source;
        /// The reviver walk: children first, then the holder's own key. Each
        /// call gets a context whose `source` is a primitive's text, while
        /// the value is still the one parsed from it.
        fn walk(i: &mut Interp, reviver: &Value, holder: &Value, key: Rc<str>, src: Option<&Source>, text: &str) -> Res<Value> {
            let v = i.get(holder, &key)?;
            if let Value::Obj(o) = &v {
                let len = match &o.borrow().kind {
                    Kind::Array(a) if !o.borrow().arguments => Some(a.len()),
                    _ => None,
                };
                let keys: Vec<Rc<str>> = match len {
                    Some(n) => (0..n).map(|k| k.to_string().into()).collect(),
                    None => i.keys_of(&v)?,
                };
                for k in keys {
                    let child = match (src, len) {
                        (Some(Source::Arr(a)), Some(_)) => k.parse::<usize>().ok().and_then(|n| a.get(n)),
                        (Some(Source::Obj(kv)), None) => kv.iter().rev().find(|(name, _)| **name == *k).map(|(_, s)| s),
                        _ => None,
                    };
                    let nv = walk(i, reviver, &v, k.clone(), child, text)?;
                    if matches!(nv, Value::Undefined) {
                        i.delete_property(&v, &k)?;
                    } else {
                        i.set(&v, &k, nv)?;
                    }
                }
            }
            let context = i.obj(Kind::Plain);
            if let Some(Source::Prim(r)) = src {
                if !matches!(v, Value::Obj(_)) {
                    let slice = &text[r.clone()];
                    let same = volant_core::json::parse(slice).is_some_and(|p| {
                        let parsed = from_json(i, &p);
                        Interp::same_value(&parsed, &v)
                    });
                    if same {
                        i.set(&context, "source", Value::Str(slice.into()))?;
                    }
                }
            }
            i.call(reviver, holder.clone(), vec![Value::Str(key.into()), v, context])
        }
        let sources = volant_core::json::parse_sources(&s);
        let root = i.obj(Kind::Plain);
        i.set(&root, "", v)?;
        walk(i, &reviver, &root, "".into(), sources.as_ref(), &s)
    });
    jo.borrow_mut().set_own("\0@toStringTag", Value::Str("JSON".into()));
    global(i, "JSON", json);

    // ---------------------------------------------------------- errors
    let ep = i.error_proto.clone();
    ep.borrow_mut().set_own("name", Value::Str("Error".into()));
    ep.borrow_mut().set_own("message", Value::Str("".into()));
    def(i, &ep, "toString", |i, t, _a| {
        if !matches!(t, Value::Obj(_)) {
            return i.throw("TypeError", "Error.prototype.toString called on a non-object");
        }
        let n = i.get(&t, "name")?;
        let n: Rc<str> = if matches!(n, Value::Undefined) { "Error".into() } else { i.to_str(&n)? };
        let m = i.get(&t, "message")?;
        let m: Rc<str> = if matches!(m, Value::Undefined) { "".into() } else { i.to_str(&m)? };
        Ok(Value::Str(if m.is_empty() { n.to_string() } else if n.is_empty() { m.to_string() } else { format!("{n}: {m}") }.into()))
    });
    let mut error_ctor: Option<Obj> = None;
    for name in ["Error", "TypeError", "RangeError", "SyntaxError", "ReferenceError", "EvalError", "URIError"] {
        let proto = if name == "Error" {
            ep.clone()
        } else {
            let p = Rc::new(RefCell::new(crate::interp::Object::new(Some(ep.clone()), Kind::Plain)));
            p.borrow_mut().set_own("name", Value::Str(name.into()));
            p
        };
        proto.borrow_mut().hide_all_props();
        let proto2 = proto.clone();
        let made = ctor(i, name, &proto, move |i, _t, a| {
            let e = i.obj(Kind::Error);
            if let Value::Obj(o) = &e {
                o.borrow_mut().set_proto(Some(proto2.clone()));
                if !matches!(arg(&a, 0), Value::Undefined) {
                    let m = i.to_str(&arg(&a, 0))?;
                    o.borrow_mut().set_hidden("message", Value::Str(m.into()));
                }
                if let Value::Obj(opts) = arg(&a, 1) {
                    if opts.borrow().get_own("cause").is_some() {
                        let c = i.get(&Value::Obj(opts.clone()), "cause")?;
                        o.borrow_mut().set_hidden("cause", c);
                    }
                }
                let stack = i.stack_of(&e);
                o.borrow_mut().set_hidden("stack", stack);
            }
            Ok(e)
        });
        // TypeError and the rest inherit from Error, as constructors too.
        match &error_ctor {
            None => error_ctor = Some(made),
            Some(base) => made.borrow_mut().set_proto(Some(base.clone())),
        }
    }
    // Error.isError(v): whether v was made as an error (not just inherits from one).
    if let Some(base) = &error_ctor {
        def(i, base, "captureStackTrace", |i, _t, a| {
            let v = arg(&a, 0);
            let Value::Obj(o) = &v else { return i.throw("TypeError", "Error.captureStackTrace needs an object") };
            let stack = i.stack_of(&v);
            o.borrow_mut().set_hidden("stack", stack);
            Ok(Value::Undefined)
        });
        base.borrow_mut().set_own("stackTraceLimit", Value::Num(10.0));
        def(i, base, "isError", |_i, _t, a| Ok(Value::Bool(matches!(arg(&a, 0), Value::Obj(o) if matches!(o.borrow().kind, Kind::Error)))));
    }

    // ---------------------------------------------------------- Map, Set
    let mp = i.map_proto.clone();
    ctor(i, "Map", &mp, |i, _t, a| {
        let m = i.obj(Kind::Map(Default::default()));
        if !matches!(arg(&a, 0), Value::Undefined | Value::Null) {
            let set = i.get(&m, "set")?;
            let plain = crate::quick::is(&set, crate::quick::map_set);
            i.iterate_each(&arg(&a, 0), &mut |i, pair| {
                let kv = match &pair {
                    Value::Obj(p) if plain => match &p.borrow().kind {
                        Kind::Array(kv) if kv.len() >= 2 => Some((kv[0].clone(), kv[1].clone())),
                        _ => None,
                    },
                    Value::Obj(_) => None,
                    _ => return i.throw("TypeError", "Map needs [key, value] pairs"),
                };
                if let (Some((k, v)), Value::Obj(mo)) = (kv, &m) {
                    if let Kind::Map(t) = &mut mo.borrow_mut().kind {
                        t.set(k, v);
                    }
                    return Ok(());
                }
                let k = i.get(&pair, "0")?;
                let v = i.get(&pair, "1")?;
                i.call(&set, m.clone(), vec![k, v])?;
                Ok(())
            })?;
        }
        Ok(m)
    });
    fn map_op<T>(i: &Interp, t: &Value, f: impl FnOnce(&mut crate::table::Table) -> T) -> Res<T> {
        if let Value::Obj(o) = t {
            if let Kind::Map(m) = &mut o.borrow_mut().kind {
                return Ok(f(m));
            }
        }
        i.throw("TypeError", "not a Map")
    }
    def(i, &mp, "get", |i, t, a| {
        let k = arg(&a, 0);
        map_op(i, &t, |m| m.get(&k).cloned().unwrap_or(Value::Undefined))
    });
    def(i, &mp, "set", |i, t, a| {
        let (k, v) = (arg(&a, 0), arg(&a, 1));
        map_op(i, &t, |m| m.set(k, v))?;
        Ok(t)
    });
    def(i, &mp, "has", |i, t, a| {
        let k = arg(&a, 0);
        map_op(i, &t, |m| Value::Bool(m.has(&k)))
    });
    def(i, &mp, "delete", |i, t, a| {
        let k = arg(&a, 0);
        map_op(i, &t, |m| Value::Bool(m.delete(&k)))
    });
    def(i, &mp, "clear", |i, t, _a| map_op(i, &t, |m| {
        m.clear();
        Value::Undefined
    }));
    // Goes through a Map or Set as it stands at each step, as browsers do.
    fn each_entry(i: &mut Interp, t: &Value, a: &[Value]) -> Res<Value> {
        let cb = arg(a, 0);
        if !Interp::is_callable(&cb) {
            return i.throw("TypeError", "callback is not a function");
        }
        let Value::Obj(o) = t else { unreachable!() };
        let at = match &mut o.borrow_mut().kind {
            Kind::Map(m) | Kind::Set(m) => m.cursor(),
            _ => unreachable!(),
        };
        let this = arg(a, 1);
        loop {
            let (k, v) = match &o.borrow().kind {
                Kind::Map(m) => match m.next(&at) {
                    Some((k, v)) => (k.clone(), v.clone()),
                    None => break,
                },
                Kind::Set(s) => match s.next(&at) {
                    Some((k, _)) => (k.clone(), k.clone()),
                    None => break,
                },
                _ => break,
            };
            i.call_with(&cb, &this, [v, k, t.clone()])?;
        }
        Ok(Value::Undefined)
    }
    def(i, &mp, "forEach", |i, t, a| {
        map_op(i, &t, |_| ())?;
        each_entry(i, &t, &a)
    });
    let setp = i.set_proto.clone();
    ctor(i, "Set", &setp, |i, _t, a| {
        let mut items = crate::table::Table::default();
        if !matches!(arg(&a, 0), Value::Undefined | Value::Null) {
            i.iterate_each(&arg(&a, 0), &mut |_i, v| {
                items.set(v, Value::Undefined);
                Ok(())
            })?;
        }
        Ok(i.obj(Kind::Set(Box::new(items))))
    });
    fn set_op<T>(i: &Interp, t: &Value, f: impl FnOnce(&mut crate::table::Table) -> T) -> Res<T> {
        if let Value::Obj(o) = t {
            if let Kind::Set(s) = &mut o.borrow_mut().kind {
                return Ok(f(s));
            }
        }
        i.throw("TypeError", "not a Set")
    }
    def(i, &setp, "add", |i, t, a| {
        let v = arg(&a, 0);
        set_op(i, &t, |s| {
            if !s.has(&v) {
                s.set(v, Value::Undefined)
            }
        })?;
        Ok(t)
    });
    def(i, &setp, "has", |i, t, a| {
        let v = arg(&a, 0);
        set_op(i, &t, |s| Value::Bool(s.has(&v)))
    });
    def(i, &setp, "delete", |i, t, a| {
        let v = arg(&a, 0);
        set_op(i, &t, |s| Value::Bool(s.delete(&v)))
    });
    def(i, &setp, "clear", |i, t, _a| set_op(i, &t, |s| {
        s.clear();
        Value::Undefined
    }));
    def(i, &setp, "forEach", |i, t, a| {
        set_op(i, &t, |_| ())?;
        each_entry(i, &t, &a)
    });

    // ---------------------------------------------------------- Date
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0);
    let dp = i.date_proto.clone();
    let date = ctor(i, "Date", &dp, move |i, t, a| {
        let is_new = matches!(&t, Value::Obj(o) if o.borrow().get_own("__new__").is_some());
        let ms = match a.first() {
            None => now(),
            // new Date(year, month, day, hours, minutes, seconds, ms)
            Some(_) if a.len() >= 2 => {
                let mut p = [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
                for (k, v) in a.iter().take(7).enumerate() {
                    p[k] = i.to_number(v)?;
                }
                if (0.0..100.0).contains(&p[0].trunc()) {
                    p[0] = p[0].trunc() + 1900.0;
                }
                clip(crate::tz::local_to_utc(make_time(p)))
            }
            Some(Value::Num(n)) => clip(*n),
            Some(Value::Str(s)) => parse_date(s),
            Some(Value::Obj(o)) if matches!(o.borrow().kind, Kind::Date(_)) => match o.borrow().kind {
                Kind::Date(t) => t,
                _ => f64::NAN,
            },
            Some(v) => i.to_number(v)?,
        };
        if !is_new {
            return Ok(Value::Str(human(now(), 0).into()));
        }
        Ok(i.obj(Kind::Date(ms)))
    });
    def(i, &date, "now", move |_i, _t, _a| Ok(Value::Num(now())));
    def(i, &date, "UTC", |i, _t, a| {
        let mut p = [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
        for (k, v) in a.iter().take(7).enumerate() {
            p[k] = i.to_number(v)?;
        }
        Ok(Value::Num(clip(make_time(p))))
    });
    def(i, &date, "parse", |i, _t, a| {
        let s = i.to_str(&arg(&a, 0))?;
        Ok(Value::Num(parse_date(&s)))
    });
    def(i, &dp, "setTime", |i, t, a| {
        let ms = clip(i.to_number(&arg(&a, 0))?);
        if let Value::Obj(o) = &t {
            if let Kind::Date(d) = &mut o.borrow_mut().kind {
                *d = ms;
                return Ok(Value::Num(ms));
            }
        }
        i.throw("TypeError", "not a Date")
    });
    // setFullYear … setMilliseconds, in local time, and their UTC twins.
    for (name, at) in [("FullYear", 0usize), ("Month", 1), ("Date", 2), ("Hours", 3), ("Minutes", 4), ("Seconds", 5), ("Milliseconds", 6)] {
        for (n, utc) in [(format!("set{name}"), false), (format!("setUTC{name}"), true)] {
            let most = match at {
                0 => 3,
                1 => 2,
                2 => 1,
                3 => 4,
                4 => 3,
                5 => 2,
                _ => 1,
            };
            def(i, &dp, &n, move |i, t, a| {
                let Value::Obj(o) = &t else { return i.throw("TypeError", "not a Date") };
                let Kind::Date(ms) = o.borrow().kind else { return i.throw("TypeError", "not a Date") };
                // setFullYear on an invalid date starts from +0.
                let ms = if ms.is_nan() && at == 0 { 0.0 } else { ms };
                let off = if utc { 0.0 } else { crate::tz::local_offset(ms) };
                let mut p = time_parts(ms + off);
                for (k, v) in a.iter().take(most).enumerate() {
                    p[at + k] = i.to_number(v)?;
                }
                if a.is_empty() {
                    p[at] = f64::NAN;
                }
                let new = clip(if utc { make_time(p) } else { crate::tz::local_to_utc(make_time(p)) });
                if let Kind::Date(d) = &mut o.borrow_mut().kind {
                    *d = new;
                }
                Ok(Value::Num(new))
            });
        }
    }
    let this_time = |i: &Interp, t: &Value| -> Res<f64> {
        match t {
            Value::Obj(o) => match &o.borrow().kind {
                Kind::Date(ms) => Ok(*ms),
                _ => i.throw("TypeError", "not a Date"),
            },
            _ => i.throw("TypeError", "not a Date"),
        }
    };
    def(i, &dp, "getTime", move |i, t, _a| Ok(Value::Num(this_time(i, &t)?)));
    def(i, &dp, "valueOf", move |i, t, _a| Ok(Value::Num(this_time(i, &t)?)));
    // Date.prototype[Symbol.toPrimitive](hint): "default" counts as "string" for dates.
    def(i, &dp, "\0@toPrimitive", |i, t, a| {
        if !matches!(t, Value::Obj(_)) {
            return i.throw("TypeError", "Date.prototype[Symbol.toPrimitive] called on a non-object");
        }
        let number = match &arg(&a, 0) {
            Value::Str(h) if &**h == "number" => true,
            Value::Str(h) if &**h == "string" || &**h == "default" => false,
            _ => return i.throw("TypeError", "invalid hint"),
        };
        if let Value::Obj(o) = &t {
            if let Kind::Date(ms) = &o.borrow().kind {
                return Ok(if number { Value::Num(*ms) } else { Value::Str(human(*ms, 0).into()) });
            }
        }
        i.ordinary_to_primitive(&t, number)
    });
    if let Some(Slot::Data(Value::Obj(f))) = dp.borrow().get_own("\0@toPrimitive") {
        f.borrow_mut().set_hidden("name", Value::Str("[Symbol.toPrimitive]".into()));
        f.borrow_mut().set_hidden("length", Value::Num(1.0));
    }
    dp.borrow_mut().set_enumerable("\0@toPrimitive", false);
    def(i, &dp, "toISOString", move |i, t, _a| {
        let ms = this_time(i, &t)?;
        if !ms.is_finite() {
            return i.throw("RangeError", "Invalid time value");
        }
        Ok(Value::Str(date_string(ms).into()))
    });
    def(i, &dp, "getTimezoneOffset", move |i, t, _a| {
        let ms = this_time(i, &t)?;
        Ok(Value::Num(if ms.is_nan() { f64::NAN } else { -crate::tz::local_offset(ms) / 60_000.0 + 0.0 }))
    });
    for (name, part) in [("toString", 0u8), ("toDateString", 1), ("toTimeString", 2), ("toUTCString", 3), ("toGMTString", 3)] {
        def(i, &dp, name, move |i, t, _a| Ok(Value::Str(human(this_time(i, &t)?, part).into())));
    }
    def(i, &dp, "getYear", move |i, t, _a| {
        let f = i.get(&t, "getFullYear")?;
        let y = i.call(&f, t, vec![])?;
        Ok(Value::Num(i.to_number(&y)? - 1900.0))
    });
    def(i, &dp, "setYear", move |i, t, a| {
        let y = i.to_number(&arg(&a, 0))?;
        let y = if (0.0..=99.0).contains(&y.trunc()) { y.trunc() + 1900.0 } else { y };
        let f = i.get(&t, "setFullYear")?;
        i.call(&f, t, vec![Value::Num(y)])
    });
    // Generic: anything with a toISOString, and null for an invalid date.
    def(i, &dp, "toJSON", move |i, t, _a| {
        let o = i.to_object(&t)?;
        let tv = i.to_primitive(&o, true)?;
        if matches!(tv, Value::Num(n) if !n.is_finite()) {
            return Ok(Value::Null);
        }
        let f = i.get(&o, "toISOString")?;
        if !Interp::is_callable(&f) {
            return i.throw("TypeError", "toISOString is not a function");
        }
        i.call(&f, o, vec![])
    });
    for (name, field) in [("FullYear", 0usize), ("Month", 1), ("Date", 2), ("Hours", 3), ("Minutes", 4), ("Seconds", 5), ("Milliseconds", 6), ("Day", 7)] {
        for (n, utc) in [(format!("getUTC{name}"), true), (format!("get{name}"), false)] {
            def(i, &dp, &n, move |i, t, _a| {
                let ms = this_time(i, &t)?;
                let ms = if utc { ms } else { ms + crate::tz::local_offset(ms) };
                Ok(Value::Num(fields(ms)[field]))
            });
        }
    }

    // For Intl.DateTimeFormat: the local zone's name and other zones' offsets.
    let local_zone = i.native(|_i, _t, _a| Ok(Value::Str(crate::tz::local_name().into())));
    i.global_obj.borrow_mut().set_hidden("__localZone", local_zone);
    let zone_offset = i.native(|i, _t, a| {
        let name = i.to_str(&arg(&a, 0))?;
        let t = i.to_number(&arg(&a, 1))?;
        Ok(crate::tz::zone_offset_minutes(&name, t).map(Value::Num).unwrap_or(Value::Null))
    });
    i.global_obj.borrow_mut().set_hidden("__zoneOffset", zone_offset);

    // ---------------------------------------------------------- URIs
    for (name, keep) in [("encodeURIComponent", "-_.!~*'()"), ("encodeURI", "-_.!~*'();/?:@&=+$,#")] {
        let f = i.native(move |i, _t, a| {
            let s = i.to_str(&arg(&a, 0))?;
            let mut out = String::new();
            for b in s.bytes() {
                if b.is_ascii_alphanumeric() || keep.as_bytes().contains(&b) {
                    out.push(b as char);
                } else {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
            Ok(Value::Str(out.into()))
        });
        global(i, name, f);
    }
    for name in ["decodeURIComponent", "decodeURI"] {
        let f = i.native(|i, _t, a| {
            let s = i.to_str(&arg(&a, 0))?;
            let b = s.as_bytes();
            let mut out = Vec::new();
            let mut k = 0;
            while k < b.len() {
                if b[k] == b'%' {
                    let hex = s.get(k + 1..k + 3).and_then(|h| u8::from_str_radix(h, 16).ok());
                    let Some(v) = hex else { return i.throw("URIError", "malformed URI sequence") };
                    out.push(v);
                    k += 3;
                } else {
                    out.push(b[k]);
                    k += 1;
                }
            }
            match String::from_utf8(out) {
                Ok(t) => Ok(Value::Str(t.into())),
                Err(_) => i.throw("URIError", "malformed URI sequence"),
            }
        });
        global(i, name, f);
    }

    // Promises, timers, iterators, Symbols, regular expressions.
    crate::promise::install(i);
    crate::proxy::install(i);
    crate::regexp::install(i);
    crate::typed::install(i);

    // ---------------------------------------------------------- misc
    let structured = i.native(|i, _t, a| {
        let mut memo = CloneMemo::default();
        structured_clone(i, &arg(&a, 0), &mut memo)
    });
    global(i, "structuredClone", structured);
    // WeakMap and WeakSet: their own constructors and prototypes (scripts that
    // patch one mustn't reach Map or Set), keyed by objects and symbols only.
    // Entries are held strongly; nothing can observe the difference.
    fn weak_key(v: &Value) -> bool {
        matches!(v, Value::Obj(_)) || matches!(v, Value::Str(s) if s.starts_with("\0@"))
    }
    fn weak_op<T>(i: &Interp, t: &Value, map: bool, f: impl FnOnce(&mut crate::table::Table) -> T) -> Res<T> {
        if let Value::Obj(o) = t {
            match &mut o.borrow_mut().kind {
                Kind::Map(m) if map => return Ok(f(m)),
                Kind::Set(s) if !map => return Ok(f(s)),
                _ => {}
            }
        }
        i.throw("TypeError", if map { "not a WeakMap" } else { "not a WeakSet" })
    }
    let op = i.object_proto.clone();
    let wmp = Rc::new(std::cell::RefCell::new(crate::interp::Object::new(Some(op.clone()), Kind::Plain)));
    let wsp = Rc::new(std::cell::RefCell::new(crate::interp::Object::new(Some(op), Kind::Plain)));
    wmp.borrow_mut().set_own("\0@toStringTag", Value::Str("WeakMap".into()));
    wsp.borrow_mut().set_own("\0@toStringTag", Value::Str("WeakSet".into()));
    let wm_proto = wmp.clone();
    ctor(i, "WeakMap", &wmp, move |i, _t, a| {
        let m = i.obj(Kind::Map(Default::default()));
        if let Value::Obj(o) = &m {
            o.borrow_mut().set_proto(Some(wm_proto.clone()));
        }
        if !matches!(arg(&a, 0), Value::Undefined | Value::Null) {
            let set = i.get(&m, "set")?;
            i.iterate_each(&arg(&a, 0), &mut |i, pair| {
                if !matches!(pair, Value::Obj(_)) {
                    return i.throw("TypeError", "WeakMap needs [key, value] pairs");
                }
                let k = i.get(&pair, "0")?;
                let v = i.get(&pair, "1")?;
                i.call(&set, m.clone(), vec![k, v])?;
                Ok(())
            })?;
        }
        Ok(m)
    });
    def(i, &wmp, "get", |i, t, a| {
        let k = arg(&a, 0);
        weak_op(i, &t, true, |m| m.get(&k).cloned().unwrap_or(Value::Undefined))
    });
    def(i, &wmp, "set", |i, t, a| {
        let (k, v) = (arg(&a, 0), arg(&a, 1));
        if !weak_key(&k) {
            return i.throw("TypeError", "WeakMap keys must be objects or symbols");
        }
        weak_op(i, &t, true, |m| m.set(k, v))?;
        Ok(t)
    });
    def(i, &wmp, "has", |i, t, a| {
        let k = arg(&a, 0);
        weak_op(i, &t, true, |m| Value::Bool(m.has(&k)))
    });
    def(i, &wmp, "delete", |i, t, a| {
        let k = arg(&a, 0);
        weak_op(i, &t, true, |m| Value::Bool(m.delete(&k)))
    });
    let ws_proto = wsp.clone();
    ctor(i, "WeakSet", &wsp, move |i, _t, a| {
        let s = i.obj(Kind::Set(Default::default()));
        if let Value::Obj(o) = &s {
            o.borrow_mut().set_proto(Some(ws_proto.clone()));
        }
        if !matches!(arg(&a, 0), Value::Undefined | Value::Null) {
            let add = i.get(&s, "add")?;
            i.iterate_each(&arg(&a, 0), &mut |i, v| {
                i.call(&add, s.clone(), vec![v])?;
                Ok(())
            })?;
        }
        Ok(s)
    });
    def(i, &wsp, "add", |i, t, a| {
        let v = arg(&a, 0);
        if !weak_key(&v) {
            return i.throw("TypeError", "WeakSet values must be objects or symbols");
        }
        weak_op(i, &t, false, |s| {
            if !s.has(&v) {
                s.set(v, Value::Undefined)
            }
        })?;
        Ok(t)
    });
    def(i, &wsp, "has", |i, t, a| {
        let v = arg(&a, 0);
        weak_op(i, &t, false, |s| Value::Bool(s.has(&v)))
    });
    def(i, &wsp, "delete", |i, t, a| {
        let v = arg(&a, 0);
        weak_op(i, &t, false, |s| Value::Bool(s.delete(&v)))
    });

    // Object.groupBy and Map.groupBy (ES2024).
    fn group(i: &mut Interp, a: &[Value]) -> Res<Vec<(Value, Vec<Value>)>> {
        let cb = arg(a, 1);
        if !Interp::is_callable(&cb) {
            return i.throw("TypeError", "callback is not a function");
        }
        let mut groups: Vec<(Value, Vec<Value>)> = Vec::new();
        for (k, x) in i.iterate(&arg(a, 0))?.into_iter().enumerate() {
            let key = i.call(&cb, Value::Undefined, vec![x.clone(), Value::Num(k as f64)])?;
            match groups.iter_mut().find(|(g, _)| Interp::same_value_zero(g, &key)) {
                Some((_, list)) => list.push(x),
                None => groups.push((key, vec![x])),
            }
        }
        Ok(groups)
    }
    def(i, &object, "groupBy", |i, _t, a| {
        let groups = group(i, &a)?;
        let o = i.obj(Kind::Plain);
        if let Value::Obj(ob) = &o {
            ob.borrow_mut().set_proto(None);
        }
        for (k, list) in groups {
            let k = i.key(&k)?;
            let arr = i.array(list);
            i.set(&o, &k, arr)?;
        }
        Ok(o)
    });
    let map_ctor = i.global_obj.borrow().get_own("Map").and_then(|s| if let Slot::Data(v) = s { Some(v.clone()) } else { None });
    if let Some(Value::Obj(mc)) = map_ctor {
        def(i, &mc, "groupBy", |i, _t, a| {
            let groups = group(i, &a)?;
            let m = i.obj(Kind::Map(Default::default()));
            let set = i.get(&m, "set")?;
            for (k, list) in groups {
                let arr = i.array(list);
                i.call(&set, m.clone(), vec![k, arr])?;
            }
            Ok(m)
        });
    }

    // [Symbol.species] on the constructors installed after promise.rs's.
    for name in ["RegExp", "ArrayBuffer", "Int8Array", "Uint8Array", "Uint8ClampedArray", "Int16Array", "Uint16Array", "Int32Array", "Uint32Array", "Float32Array", "Float64Array", "BigInt64Array", "BigUint64Array"] {
        let ctor = match i.global_obj.borrow().get_own(name) {
            Some(Slot::Data(Value::Obj(c))) => c.clone(),
            _ => continue,
        };
        if ctor.borrow().get_own("\0@species").is_some() {
            continue;
        }
        let species = i.native(|_i, t, _a| Ok(t));
        if let Value::Obj(f) = &species {
            f.borrow_mut().set_hidden("name", Value::Str("get [Symbol.species]".into()));
        }
        ctor.borrow_mut().set_slot("\0@species", Slot::accessor(Some(species), None));
        ctor.borrow_mut().set_enumerable("\0@species", false);
    }

    // Iterator helpers (map, filter, take, ..., Iterator.from and concat) are
    // spec JS: their laziness and closing rules are all observable.
    let iterator = i.global_obj.borrow().get_own("Iterator").and_then(|s| match s {
        Slot::Data(v) => Some(v.clone()),
        _ => None,
    });
    if let (Some(iterator), Ok(f)) = (iterator, i.run(include_str!("js/iterator_helpers.js"))) {
        let ip = Value::Obj(i.iterator_proto.clone());
        let _ = i.call(&f, Value::Undefined, vec![ip, iterator]);
    }
    // Map.prototype.size and Set.prototype.size: brand-checked getters (an
    // instance's own `size` is answered before the prototype is reached).
    for (proto, map) in [(i.map_proto.clone(), true), (i.set_proto.clone(), false)] {
        let size = i.native(move |i, t, _a| {
            if let Value::Obj(o) = &t {
                match &o.borrow().kind {
                    Kind::Map(m) if map => return Ok(Value::Num(m.len() as f64)),
                    Kind::Set(s) if !map => return Ok(Value::Num(s.len() as f64)),
                    _ => {}
                }
            }
            i.throw("TypeError", if map { "Map.prototype.size called on an incompatible receiver" } else { "Set.prototype.size called on an incompatible receiver" })
        });
        if let Value::Obj(f) = &size {
            f.borrow_mut().set_hidden("name", Value::Str("get size".into()));
        }
        proto.borrow_mut().set_slot("size", Slot::accessor(Some(size), None));
        proto.borrow_mut().set_enumerable("size", false);
    }
    // Set methods and getOrInsert, likewise.
    if let Ok(f) = i.run(include_str!("js/collections.js")) {
        let _ = i.call(&f, Value::Undefined, vec![]);
    }

    // Silence the unused-callable lint for Callable (used by interp's matches).
    let _ = |c: &Callable| matches!(c, Callable::Native(..));
    let _ = to_i32;
    let _ = str_to_number;
}

/// The spec's `length` for built-in functions (natives are made without one,
/// and libraries check it when deciding whether a built-in is the real thing).
#[rustfmt::skip]
const LENGTHS: &[(&str, &str)] = &[
    ("", "parseInt 2 parseFloat 1 isNaN 1 isFinite 1 encodeURIComponent 1 decodeURIComponent 1 encodeURI 1 decodeURI 1 escape 1 unescape 1 structuredClone 1 queueMicrotask 1 atob 1 btoa 1 setTimeout 1 setInterval 1 clearTimeout 0 clearInterval 0 \
        Object 1 Function 1 Array 1 String 1 Number 1 Boolean 1 Symbol 0 Error 1 TypeError 1 RangeError 1 SyntaxError 1 ReferenceError 1 EvalError 1 URIError 1 AggregateError 2 \
        Date 7 RegExp 2 Map 0 Set 0 WeakMap 0 WeakSet 0 Promise 1 Proxy 2 ArrayBuffer 1 DataView 1 BigInt 1"),
    ("Object", "assign 2 create 2 defineProperty 3 defineProperties 2 entries 1 freeze 1 fromEntries 1 getOwnPropertyDescriptor 2 getOwnPropertyDescriptors 1 getOwnPropertyNames 1 getOwnPropertySymbols 1 getPrototypeOf 1 groupBy 2 hasOwn 2 is 2 isExtensible 1 isFrozen 1 isSealed 1 keys 1 preventExtensions 1 seal 1 setPrototypeOf 2 values 1"),
    ("Object.prototype", "hasOwnProperty 1 isPrototypeOf 1 propertyIsEnumerable 1 toLocaleString 0 toString 0 valueOf 0 __defineGetter__ 2 __defineSetter__ 2 __lookupGetter__ 1 __lookupSetter__ 1"),
    ("Function.prototype", "apply 2 bind 1 call 1 toString 0"),
    ("Array", "from 1 isArray 1 of 0 fromAsync 1"),
    ("Array.prototype", "at 1 concat 1 copyWithin 2 entries 0 every 1 fill 1 filter 1 find 1 findIndex 1 findLast 1 findLastIndex 1 flat 0 flatMap 1 forEach 1 includes 1 indexOf 1 join 1 keys 0 lastIndexOf 1 map 1 pop 0 push 1 reduce 1 reduceRight 1 reverse 0 shift 0 slice 2 some 1 sort 1 splice 2 toLocaleString 0 toReversed 0 toSorted 1 toSpliced 2 toString 0 unshift 1 values 0 with 2"),
    ("String", "fromCharCode 1 fromCodePoint 1 raw 1"),
    ("String.prototype", "at 1 charAt 1 charCodeAt 1 codePointAt 1 concat 1 endsWith 1 includes 1 indexOf 1 isWellFormed 0 lastIndexOf 1 localeCompare 1 match 1 matchAll 1 normalize 0 padEnd 1 padStart 1 repeat 1 replace 2 replaceAll 2 search 1 slice 2 split 2 startsWith 1 substr 2 substring 2 toLocaleLowerCase 0 toLocaleUpperCase 0 toLowerCase 0 toString 0 toUpperCase 0 toWellFormed 0 trim 0 trimEnd 0 trimStart 0 trimLeft 0 trimRight 0 valueOf 0 anchor 1 link 1"),
    ("Number", "isFinite 1 isInteger 1 isNaN 1 isSafeInteger 1 parseFloat 1 parseInt 2"),
    ("Number.prototype", "toExponential 1 toFixed 1 toLocaleString 0 toPrecision 1 toString 1 valueOf 0"),
    ("Math", "abs 1 acos 1 acosh 1 asin 1 asinh 1 atan 1 atanh 1 atan2 2 cbrt 1 ceil 1 clz32 1 cos 1 cosh 1 exp 1 expm1 1 floor 1 fround 1 hypot 2 imul 2 log 1 log1p 1 log10 1 log2 1 max 2 min 2 pow 2 random 0 round 1 sign 1 sin 1 sinh 1 sqrt 1 tan 1 tanh 1 trunc 1"),
    ("JSON", "parse 2 stringify 3"),
    ("Promise", "all 1 allSettled 1 any 1 race 1 reject 1 resolve 1 withResolvers 0 try 1"),
    ("Promise.prototype", "then 2 catch 1 finally 1"),
    ("Map", "groupBy 2"),
    ("Map.prototype", "clear 0 delete 1 entries 0 forEach 1 get 1 has 1 keys 0 set 2 values 0"),
    ("Set.prototype", "add 1 clear 0 delete 1 entries 0 forEach 1 has 1 keys 0 values 0 union 1 intersection 1 difference 1 symmetricDifference 1 isSubsetOf 1 isSupersetOf 1 isDisjointFrom 1"),
    ("WeakMap.prototype", "delete 1 get 1 has 1 set 2"),
    ("WeakSet.prototype", "add 1 delete 1 has 1"),
    ("Reflect", "apply 3 construct 2 defineProperty 3 deleteProperty 2 get 2 getOwnPropertyDescriptor 2 getPrototypeOf 1 has 2 isExtensible 1 ownKeys 1 preventExtensions 1 set 3 setPrototypeOf 2"),
    ("RegExp.prototype", "exec 1 test 1 toString 0"),
    ("Date", "UTC 7 now 0 parse 1"),
    ("Date.prototype", "setDate 1 setFullYear 3 setHours 4 setMilliseconds 1 setMinutes 3 setMonth 2 setSeconds 2 setTime 1 setUTCDate 1 setUTCFullYear 3 setUTCHours 4 setUTCMilliseconds 1 setUTCMinutes 3 setUTCMonth 2 setUTCSeconds 2 toJSON 1"),
    ("Symbol", "for 1 keyFor 1"),
];

pub fn native_lengths(i: &mut Interp) {
    for (path, list) in LENGTHS {
        let mut target = Value::Obj(i.global_obj.clone());
        for part in path.split('.').filter(|p| !p.is_empty()) {
            let next = match &target {
                Value::Obj(o) => o.borrow().get_own(part).and_then(|s| if let Slot::Data(v) = s { Some(v.clone()) } else { None }),
                _ => None,
            };
            match next {
                Some(v) => target = v,
                None => {
                    target = Value::Undefined;
                    break;
                }
            }
        }
        let Value::Obj(t) = target else { continue };
        let mut words = list.split_whitespace();
        while let (Some(name), Some(n)) = (words.next(), words.next()) {
            let f = t.borrow().get_own(name).and_then(|s| if let Slot::Data(v) = s { Some(v.clone()) } else { None });
            if let Some(Value::Obj(f)) = f {
                let mut f = f.borrow_mut();
                if matches!(f.kind, Kind::Function(Callable::Native(..))) && f.get_own("length").is_none() {
                    f.set_hidden("length", Value::Num(n.parse().unwrap_or(0.0)));
                }
            }
        }
    }
}

/// `toFixed`: rounded half away from zero on the exact value, as the spec
/// asks (Rust's formatting rounds ties to even).
/// |n| to `count` significant digits, rounding a tie up (as toPrecision and
/// toExponential do), and the decimal exponent of the first.
fn sig_digits(n: f64, count: usize) -> (Vec<u8>, i32) {
    if n == 0.0 {
        return (vec![0; count], 0);
    }
    // Rust's `{:e}` with enough places is the exact binary value in decimal.
    let exact = format!("{:.800e}", n.abs());
    let (mant, exp) = exact.split_once('e').unwrap_or((&exact, "0"));
    let mut e: i32 = exp.parse().unwrap_or(0);
    let all: Vec<u8> = mant.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0').collect();
    let mut digits: Vec<u8> = all.iter().copied().take(count).collect();
    digits.resize(count, 0);
    if all.get(count).is_some_and(|&d| d >= 5) {
        let mut k = count;
        loop {
            if k == 0 {
                digits.insert(0, 1);
                digits.truncate(count);
                e += 1;
                break;
            }
            k -= 1;
            if digits[k] == 9 {
                digits[k] = 0;
            } else {
                digits[k] += 1;
                break;
            }
        }
    }
    (digits, e)
}

/// The fewest digits that read back as |n|, and the exponent of the first.
fn shortest_digits(n: f64) -> (Vec<u8>, i32) {
    if n == 0.0 {
        return (vec![0], 0);
    }
    let s = format!("{:e}", n.abs());
    let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
    (mant.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0').collect(), exp.parse().unwrap_or(0))
}

/// `d.ddde+x`, as toExponential spells it.
fn exponential(n: f64, digits: &[u8], e: i32) -> String {
    let mut out = String::new();
    if n < 0.0 {
        out.push('-');
    }
    out.push((b'0' + digits[0]) as char);
    if digits.len() > 1 {
        out.push('.');
        out.extend(digits[1..].iter().map(|d| (b'0' + d) as char));
    }
    out.push('e');
    out.push(if e < 0 { '-' } else { '+' });
    out.push_str(&e.abs().to_string());
    out
}

fn to_fixed(n: f64, d: usize) -> String {
    let exact = format!("{:.*}", d + 30, n.abs());
    let (int, frac) = exact.split_once('.').unwrap_or((&exact, ""));
    let mut digits: Vec<u8> = int.bytes().chain(frac.bytes().take(d)).map(|b| b - b'0').collect();
    let up = frac.as_bytes().get(d).is_some_and(|&b| b >= b'5');
    if up {
        let mut k = digits.len();
        loop {
            if k == 0 {
                digits.insert(0, 1);
                break;
            }
            k -= 1;
            if digits[k] == 9 {
                digits[k] = 0;
            } else {
                digits[k] += 1;
                break;
            }
        }
    }
    let int_len = digits.len() - d;
    let mut out = String::with_capacity(digits.len() + 2);
    if n < 0.0 {
        out.push('-');
    }
    for (k, x) in digits.iter().enumerate() {
        if k == int_len {
            out.push('.');
        }
        out.push((b'0' + x) as char);
    }
    out
}

/// A number in another base, fraction included (as `Math.random().toString(36)` uses).
fn radix_string(n: f64, radix: u32) -> String {
    let neg = n < 0.0;
    let a = n.abs();
    let mut int = a.trunc();
    let mut frac = a - int;
    let mut head = Vec::new();
    loop {
        let digit = (int % radix as f64) as u32;
        head.push(std::char::from_digit(digit, radix).unwrap_or('0'));
        int = (int / radix as f64).trunc();
        if int < 1.0 {
            break;
        }
    }
    let mut out: String = if neg { "-".into() } else { String::new() };
    out.extend(head.iter().rev());
    if frac > 0.0 {
        out.push('.');
        // Enough digits to tell the double apart, as engines print.
        let mut delta = 0.5 * (f64::EPSILON * a.max(f64::MIN_POSITIVE)).max(f64::from_bits(1));
        let mut k = 0;
        while frac >= delta && k < 1100 {
            frac *= radix as f64;
            delta *= radix as f64;
            let digit = frac.trunc() as u32;
            frac -= digit as f64;
            out.push(std::char::from_digit(digit.min(radix - 1), radix).unwrap_or('0'));
            k += 1;
        }
    }
    out
}

/// Days from 1970-01-01 to a civil date (month 1–12).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// ms since the epoch from (year, month 0–11, day, h, m, s, ms), any of them overflowing.
fn make_time(p: [f64; 7]) -> f64 {
    if p.iter().any(|x| !x.is_finite()) {
        return f64::NAN;
    }
    let y = p[0].trunc() as i64 + (p[1].trunc() as i64).div_euclid(12);
    let m = (p[1].trunc() as i64).rem_euclid(12) + 1;
    let days = days_from_civil(y, m, 1) as f64 + p[2].trunc() - 1.0;
    days * 86_400_000.0 + p[3].trunc() * 3_600_000.0 + p[4].trunc() * 60_000.0 + p[5].trunc() * 1000.0 + p[6].trunc()
}

/// (year, month 0–11, day, h, m, s, ms) of a time.
fn time_parts(ms: f64) -> [f64; 7] {
    let f = fields(ms);
    [f[0], f[1], f[2], f[3], f[4], f[5], f[6]]
}

/// `Date.parse` for the ISO forms (`2026-11-12`, `2026-11-12T06:47:13Z`).
fn parse_date(s: &str) -> f64 {
    let t = s.trim();
    iso_date(t).unwrap_or_else(|| loose_date(t))
}

/// The ECMAScript date-time string format: `[+-YY]YYYY[-MM[-DD]][THH:mm[:ss[.sss]]][Z|+-HH:mm]`.
/// (A date alone is UTC; a date and time without a zone, local time.)
fn iso_date(t: &str) -> Option<f64> {
    let b = t.as_bytes();
    let mut k = 0;
    let digits = |k: &mut usize, n: usize| -> Option<i64> {
        let part = t.get(*k..*k + n)?;
        if !part.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        *k += n;
        part.parse().ok()
    };
    let year = match b.first()? {
        b'+' | b'-' => {
            let neg = b[0] == b'-';
            k = 1;
            let y = digits(&mut k, 6)?;
            if neg { -y } else { y }
        }
        _ => digits(&mut k, 4)?,
    };
    let (mut month, mut day) = (1, 1);
    if b.get(k) == Some(&b'-') {
        k += 1;
        month = digits(&mut k, 2)?;
        if b.get(k) == Some(&b'-') {
            k += 1;
            day = digits(&mut k, 2)?;
        }
    }
    let (mut h, mut mi, mut sec, mut ms) = (0, 0, 0, 0.0);
    let mut offset = 0;
    let (mut timed, mut zoned) = (false, false);
    if matches!(b.get(k), Some(b'T' | b't' | b' ')) {
        timed = true;
        k += 1;
        h = digits(&mut k, 2)?;
        if b.get(k) != Some(&b':') {
            return None;
        }
        k += 1;
        mi = digits(&mut k, 2)?;
        if b.get(k) == Some(&b':') {
            k += 1;
            sec = digits(&mut k, 2)?;
            if matches!(b.get(k), Some(b'.' | b',')) {
                k += 1;
                let from = k;
                while b.get(k).is_some_and(u8::is_ascii_digit) {
                    k += 1;
                }
                let frac = t.get(from..k)?;
                if frac.is_empty() {
                    return None;
                }
                ms = (format!("0.{frac}").parse::<f64>().ok()? * 1000.0).trunc();
            }
        }
        match b.get(k) {
            Some(b'Z' | b'z') => {
                k += 1;
                zoned = true;
            }
            Some(&c @ (b'+' | b'-')) => {
                k += 1;
                zoned = true;
                let oh = digits(&mut k, 2)?;
                if b.get(k) == Some(&b':') {
                    k += 1;
                }
                let om = digits(&mut k, 2).unwrap_or(0);
                offset = (oh * 60 + om) * if c == b'+' { 1 } else { -1 };
            }
            _ => {}
        }
    }
    if k != b.len() || !(1..=12).contains(&month) || !(1..=31).contains(&day) || h > 24 || mi > 59 || sec > 59 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let t = ((days * 86_400 + h * 3600 + mi * 60 + sec - offset * 60) * 1000) as f64 + ms;
    Some(clip(if timed && !zoned { crate::tz::local_to_utc(t) } else { t }))
}

/// The forms browsers accept beyond ISO: `Thu, 01 Jan 1970 00:00:00 GMT`,
/// `Jan 2, 2020 10:00 PM`, `2020/01/02`, `1/2/2020`, `Tue Mar 05 2024 10:00:00 GMT+0100 (CET)`.
fn loose_date(t: &str) -> f64 {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    // Drop a parenthesised zone name.
    let t = match t.find('(') {
        Some(p) => &t[..p],
        None => t,
    };
    let (mut year, mut month, mut day): (Option<i64>, Option<i64>, Option<i64>) = (None, None, None);
    let (mut h, mut mi, mut sec, mut ms) = (0i64, 0i64, 0i64, 0f64);
    let mut offset = 0i64;
    let mut zoned = false;
    let mut pm: Option<bool> = None;
    let mut numbers: Vec<i64> = Vec::new();
    let lower = t.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while !rest.is_empty() {
        let c = rest.as_bytes()[0];
        if c.is_ascii_whitespace() || c == b',' {
            rest = &rest[1..];
            continue;
        }
        if c.is_ascii_alphabetic() {
            let end = rest.find(|ch: char| !ch.is_ascii_alphabetic()).unwrap_or(rest.len());
            let word = &rest[..end];
            rest = &rest[end..];
            if let Some(m) = MONTHS.iter().position(|m| word.starts_with(m)) {
                month = Some(m as i64 + 1);
            } else if word == "am" || word == "pm" {
                pm = Some(word == "pm");
            } else if matches!(word, "gmt" | "utc" | "ut" | "z") {
                // A following +hhmm is read as the offset below.
                zoned = true;
            } else if let Some(z) = match word { "est" => Some(-5), "edt" => Some(-4), "cst" => Some(-6), "cdt" => Some(-5), "mst" => Some(-7), "mdt" => Some(-6), "pst" => Some(-8), "pdt" => Some(-7), _ => None } {
                offset = z * 60;
                zoned = true;
            } else if !matches!(word, "mon" | "tue" | "wed" | "thu" | "fri" | "sat" | "sun" | "t")
                && !["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"].contains(&word)
            {
                return f64::NAN;
            }
            continue;
        }
        if (c == b'+' || c == b'-') && rest[1..].starts_with(|ch: char| ch.is_ascii_digit()) && (year.is_some() || numbers.len() >= 2 || h > 0 || mi > 0) {
            // A zone offset: +hhmm or +hh:mm.
            let body = &rest[1..];
            let end = body.find(|ch: char| !ch.is_ascii_digit() && ch != ':').unwrap_or(body.len());
            let d: String = body[..end].chars().filter(|ch| *ch != ':').collect();
            let v: i64 = d.parse().unwrap_or(0);
            let (oh, om) = if d.len() <= 2 { (v, 0) } else { (v / 100, v % 100) };
            offset = (oh * 60 + om) * if c == b'+' { 1 } else { -1 };
            zoned = true;
            rest = &body[end..];
            continue;
        }
        if c.is_ascii_digit() {
            let end = rest.find(|ch: char| !ch.is_ascii_digit()).unwrap_or(rest.len());
            let n: i64 = rest[..end].parse().unwrap_or(0);
            let after = &rest[end..];
            if after.starts_with(':') {
                // A time: hh:mm[:ss[.sss]].
                let mut parts = vec![n];
                let mut r = after;
                while let Some(x) = r.strip_prefix(':') {
                    let e = x.find(|ch: char| !ch.is_ascii_digit()).unwrap_or(x.len());
                    parts.push(x[..e].parse().unwrap_or(0));
                    r = &x[e..];
                }
                if let Some(x) = r.strip_prefix('.') {
                    let e = x.find(|ch: char| !ch.is_ascii_digit()).unwrap_or(x.len());
                    ms = format!("0.{}", &x[..e]).parse::<f64>().unwrap_or(0.0) * 1000.0;
                    r = &x[e..];
                }
                h = parts[0];
                mi = parts.get(1).copied().unwrap_or(0);
                sec = parts.get(2).copied().unwrap_or(0);
                rest = r;
                continue;
            }
            if after.starts_with('/') || (after.starts_with('-') && after[1..].starts_with(|ch: char| ch.is_ascii_digit())) {
                // A numeric date: y/m/d or m/d/y.
                let sep = after.as_bytes()[0] as char;
                let mut parts = vec![(n, end)];
                let mut r = after;
                while let Some(x) = r.strip_prefix(sep) {
                    let e = x.find(|ch: char| !ch.is_ascii_digit()).unwrap_or(x.len());
                    if e == 0 {
                        break;
                    }
                    parts.push((x[..e].parse().unwrap_or(0), e));
                    r = &x[e..];
                }
                if parts.len() == 3 {
                    if parts[0].1 >= 3 {
                        year = Some(parts[0].0);
                        month = Some(parts[1].0);
                        day = Some(parts[2].0);
                    } else {
                        month = Some(parts[0].0);
                        day = Some(parts[1].0);
                        year = Some(parts[2].0);
                    }
                } else if parts.len() == 2 {
                    month = Some(parts[0].0);
                    day = Some(parts[1].0);
                }
                rest = r;
                continue;
            }
            numbers.push(n);
            rest = after;
            continue;
        }
        if c == b'.' || c == b'/' || c == b'-' {
            rest = &rest[1..];
            continue;
        }
        return f64::NAN;
    }
    for n in numbers {
        if day.is_none() && (1..=31).contains(&n) && (month.is_some() || year.is_none()) && !(year.is_none() && n > 31) {
            day = Some(n);
        } else if year.is_none() {
            year = Some(if n < 50 { 2000 + n } else if n < 100 { 1900 + n } else { n });
        } else {
            return f64::NAN;
        }
    }
    let (Some(year), Some(month)) = (year, month) else { return f64::NAN };
    let day = day.unwrap_or(1);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || h > 24 || mi > 59 || sec > 59 {
        return f64::NAN;
    }
    match pm {
        Some(true) if h < 12 => h += 12,
        Some(false) if h == 12 => h = 0,
        _ => {}
    }
    let days = days_from_civil(year, month, day);
    let t = ((days * 86_400 + h * 3600 + mi * 60 + sec - offset * 60) * 1000) as f64 + ms.trunc();
    clip(if zoned { t } else { crate::tz::local_to_utc(t) })
}
