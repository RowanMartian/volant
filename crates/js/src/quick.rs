//! Shortcuts for the built-in functions scripts call most: on the usual kinds of values they
//! answer from the arguments where they lie (on the VM's stack), without the list a call
//! otherwise makes of them. For anything unusual a shortcut answers None, having done
//! nothing, and the function itself runs.

use crate::interp::{Interp, Kind, Object, Value};
use std::cell::RefCell;
use std::rc::Rc;

pub type Quick = fn(&mut Interp, &Value, &[Value]) -> Option<Value>;

/// A string (not a symbol) that's ASCII.
#[inline(always)]
fn ascii(v: &Value) -> Option<&str> {
    match v {
        Value::Str(s) => s.ascii().filter(|s| !s.starts_with('\0')),
        _ => None,
    }
}

/// A string (which a symbol isn't, though it's kept as one).
#[inline(always)]
fn text(v: &Value) -> Option<&str> {
    match v {
        Value::Str(s) if !s.starts_with('\0') => Some(s),
        _ => None,
    }
}

/// An argument that's an integer (none at all counts as `or`).
#[inline(always)]
fn int(a: &[Value], k: usize, or: i64) -> Option<i64> {
    match a.get(k) {
        None | Some(Value::Undefined) => Some(or),
        Some(Value::Num(n)) if *n == *n as i32 as f64 => Some(*n as i64),
        _ => None,
    }
}

#[inline(always)]
fn num(a: &[Value], k: usize) -> Option<f64> {
    match a.get(k) {
        Some(Value::Num(n)) => Some(*n),
        _ => None,
    }
}

/// A one-letter ASCII string.
pub fn letter(i: &mut Interp, b: u8) -> Value {
    if i.letters.is_empty() {
        i.letters = (0..128u8).map(|c| (c as char).into()).collect();
    }
    Value::Str(i.letters[b as usize & 127].clone())
}

pub fn char_code_at(_: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    let (s, k) = (ascii(t)?, int(a, 0, 0)?);
    Some(Value::Num(s.as_bytes().get(usize::try_from(k).unwrap_or(usize::MAX)).map_or(f64::NAN, |&b| b as f64)))
}

pub fn char_at(i: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    let (s, k) = (ascii(t)?, int(a, 0, 0)?);
    let b = s.as_bytes().get(usize::try_from(k).unwrap_or(usize::MAX)).copied();
    Some(match b {
        Some(b) => letter(i, b),
        None => Value::Str("".into()),
    })
}

pub fn str_slice(_: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    let s = ascii(t)?;
    let len = s.len() as i64;
    let at = |k: i64| if k < 0 { (len + k).max(0) } else { k.min(len) };
    let (from, to) = (at(int(a, 0, 0)?), at(int(a, 1, len)?));
    if from == 0 && to == len {
        return Some(t.clone());
    }
    Some(Value::Str(s[from as usize..to.max(from) as usize].into()))
}

pub fn substring(_: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    let s = ascii(t)?;
    let len = s.len() as i64;
    let (x, y) = (int(a, 0, 0)?.clamp(0, len), int(a, 1, len)?.clamp(0, len));
    Some(Value::Str(s[x.min(y) as usize..x.max(y) as usize].into()))
}

pub fn from_char_code(i: &mut Interp, _: &Value, a: &[Value]) -> Option<Value> {
    match a {
        [Value::Num(n)] if *n >= 0.0 && *n < 128.0 => Some(letter(i, *n as u8)),
        _ => None,
    }
}

/// A whole number as a string.
fn digits(n: f64) -> Option<Value> {
    if n != n as i32 as f64 {
        return None;
    }
    let (mut buf, mut at, mut m) = ([0u8; 12], 12, (n as i64).unsigned_abs());
    loop {
        at -= 1;
        buf[at] = b'0' + (m % 10) as u8;
        m /= 10;
        if m == 0 {
            break;
        }
    }
    if n < 0.0 {
        at -= 1;
        buf[at] = b'-';
    }
    std::str::from_utf8(&buf[at..]).ok().map(|s| Value::Str(s.into()))
}

pub fn string(_: &mut Interp, _: &Value, a: &[Value]) -> Option<Value> {
    match a.first()? {
        Value::Num(n) => digits(*n),
        v => text(v).map(|_| v.clone()),
    }
}

pub fn number_to_string(_: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    match (t, a) {
        (Value::Num(n), []) => digits(*n),
        _ => None,
    }
}

pub fn parse_int(_: &mut Interp, _: &Value, a: &[Value]) -> Option<Value> {
    if !matches!(a.get(1), None | Some(Value::Undefined)) && !matches!(a.get(1), Some(Value::Num(n)) if *n == 10.0) {
        return None;
    }
    match a.first()? {
        Value::Num(n) if *n >= 1.0 && *n < 1e15 => Some(Value::Num(n.trunc())),
        Value::Str(s) => {
            let b = s.as_bytes();
            let len = b.iter().take(16).take_while(|c| c.is_ascii_digit()).count();
            // (A leading 0 may be 0x's.)
            if len == 0 || len > 15 || (b[0] == b'0' && b.len() > 1) {
                return None;
            }
            Some(Value::Num(b[..len].iter().fold(0u64, |n, c| n * 10 + (c - b'0') as u64) as f64))
        }
        _ => None,
    }
}

/// (No shortcut; what tells `test` that `exec` is the built-in one.)
pub fn re_exec(_: &mut Interp, _: &Value, _: &[Value]) -> Option<Value> {
    None
}

pub fn re_test(i: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    thread_local! {
        static UNITS: RefCell<Vec<u16>> = const { RefCell::new(Vec::new()) };
    }
    let (Value::Obj(o), s) = (t, ascii(a.first()?)?) else { return None };
    let b = o.borrow();
    let Kind::RegExp(re, _) = &b.kind else { return None };
    let ours = |p: &Object| matches!(p.get_own("exec"), Some(crate::interp::Slot::Data(e)) if is(e, re_exec));
    if re.global || re.sticky || !matches!(b.proto(), Some(p) if Rc::ptr_eq(p, &i.regexp_proto)) || b.get_own("exec").is_some() || !ours(&i.regexp_proto.borrow()) {
        return None;
    }
    UNITS.with(|u| {
        let mut u = u.borrow_mut();
        u.clear();
        u.extend(s.bytes().map(u16::from));
        Some(Value::Bool(re.exec_at(&u, 0).is_some()))
    })
}

/// `f` on the elements of `t`, if it's an ordinary array.
#[inline(always)]
fn array<R>(t: &Value, f: impl FnOnce(&Object, &Vec<Value>) -> Option<R>) -> Option<R> {
    let Value::Obj(o) = t else { return None };
    let b = o.try_borrow().ok()?;
    match &b.kind {
        Kind::Array(a) if !b.live => f(&b, a),
        _ => None,
    }
}

#[inline(always)]
fn array_mut<R>(t: &Value, f: impl FnOnce(&mut Vec<Value>) -> R) -> Option<R> {
    let Value::Obj(o) = t else { return None };
    let mut b = o.try_borrow_mut().ok()?;
    if b.live || b.lock != 0 || b.fixed_len {
        return None;
    }
    match &mut b.kind {
        Kind::Array(a) => Some(f(a)),
        _ => None,
    }
}

pub fn push(_: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    array_mut(t, |v| {
        v.extend_from_slice(a);
        Value::Num(v.len() as f64)
    })
}

pub fn pop(_: &mut Interp, t: &Value, _: &[Value]) -> Option<Value> {
    array_mut(t, |v| v.pop().unwrap_or(Value::Undefined))
}

pub fn arr_slice(i: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    let part = array(t, |o, v| {
        // (One of a subclass makes another of its own kind; `arguments` and the like, an array.)
        if !o.arguments && (!o.is_empty() || !matches!(o.proto(), Some(p) if Rc::ptr_eq(p, &i.array_proto))) {
            return None;
        }
        let len = v.len() as i64;
        let at = |k: i64| if k < 0 { (len + k).max(0) } else { k.min(len) };
        let (from, to) = (at(int(a, 0, 0)?), at(int(a, 1, len)?));
        Some(v[from as usize..to.max(from) as usize].to_vec())
    })?;
    // (Nor has anyone given arrays another constructor.)
    match (i.array_proto.borrow().get_own("constructor"), &i.array_ctor) {
        (Some(crate::interp::Slot::Data(Value::Obj(c))), Value::Obj(a)) if Rc::ptr_eq(a, c) => {}
        _ => return None,
    }
    Some(i.array(part))
}

pub fn arr_index_of(_: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    if a.len() != 1 {
        return None;
    }
    array(t, |_, v| Some(Value::Num(v.iter().position(|x| Interp::strict_eq(x, &a[0])).map_or(-1.0, |k| k as f64))))
}

pub fn arr_includes(_: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    if a.len() != 1 || matches!(a[0], Value::Num(n) if n.is_nan()) {
        return None;
    }
    array(t, |_, v| Some(Value::Bool(v.iter().any(|x| Interp::strict_eq(x, &a[0])))))
}

pub fn is_array(_: &mut Interp, _: &Value, a: &[Value]) -> Option<Value> {
    Some(Value::Bool(match a.first() {
        Some(Value::Obj(o)) => {
            let b = o.borrow();
            if matches!(b.kind, Kind::Proxy(..)) {
                return None;
            }
            b.is_array()
        }
        _ => false,
    }))
}

pub fn has_own_property(_: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    let (Value::Obj(o), Some(Value::Str(k))) = (t, a.first()) else { return None };
    let b = o.borrow();
    match b.kind {
        Kind::Plain | Kind::Error => Some(Value::Bool(b.get_own(k).is_some())),
        _ => None,
    }
}

pub fn max(_: &mut Interp, _: &Value, a: &[Value]) -> Option<Value> {
    match a {
        [Value::Num(x), Value::Num(y)] if x == x && y == y && *x != 0.0 => Some(Value::Num(if x > y { *x } else { *y })),
        _ => None,
    }
}

pub fn min(_: &mut Interp, _: &Value, a: &[Value]) -> Option<Value> {
    match a {
        [Value::Num(x), Value::Num(y)] if x == x && y == y && *x != 0.0 => Some(Value::Num(if x < y { *x } else { *y })),
        _ => None,
    }
}

macro_rules! math {
    ($($name:ident $f:expr;)*) => {
        /// The shortcut of a function of one number.
        pub fn of_math(name: &str) -> Option<Quick> {
            $(fn $name(_: &mut Interp, _: &Value, a: &[Value]) -> Option<Value> {
                let f: fn(f64) -> f64 = $f;
                Some(Value::Num(f(num(a, 0)?)))
            })*
            match name {
                $(stringify!($name) => Some($name),)*
                _ => None,
            }
        }
    };
}
math! {
    abs f64::abs;
    floor f64::floor;
    ceil f64::ceil;
    trunc f64::trunc;
    sqrt f64::sqrt;
    sin f64::sin;
    cos f64::cos;
    round |x| (x + 0.5).floor();
}

/// `f` on what's inside a Map or Set.
#[inline(always)]
fn table<R>(t: &Value, f: impl FnOnce(&mut Kind) -> Option<R>) -> Option<R> {
    let Value::Obj(o) = t else { return None };
    f(&mut o.try_borrow_mut().ok()?.kind)
}

fn key(a: &[Value]) -> &Value {
    a.first().unwrap_or(&Value::Undefined)
}

pub fn map_get(_: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    table(t, |k| match k {
        Kind::Map(m) => Some(m.get(key(a)).cloned().unwrap_or(Value::Undefined)),
        _ => None,
    })
}

pub fn map_has(_: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    table(t, |k| match k {
        Kind::Map(m) => Some(Value::Bool(m.has(key(a)))),
        _ => None,
    })
}

pub fn map_set(_: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    table(t, |k| match k {
        Kind::Map(m) => {
            m.set(key(a).clone(), a.get(1).cloned().unwrap_or(Value::Undefined));
            Some(())
        }
        _ => None,
    })?;
    Some(t.clone())
}

pub fn set_has(_: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    table(t, |k| match k {
        Kind::Set(m) => Some(Value::Bool(m.has(key(a)))),
        _ => None,
    })
}

pub fn set_add(_: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    table(t, |k| match k {
        Kind::Set(m) => {
            m.set(key(a).clone(), Value::Undefined);
            Some(())
        }
        _ => None,
    })?;
    Some(t.clone())
}

/// The same for the weak ones, whose keys must be objects.
pub fn weak_set(i: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    matches!(key(a), Value::Obj(_)).then(|| map_set(i, t, a))?
}

pub fn weak_add(i: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    matches!(key(a), Value::Obj(_)).then(|| set_add(i, t, a))?
}

pub fn index_of(_: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    let (s, [n]) = (ascii(t)?, a) else { return None };
    let n = text(n)?;
    Some(Value::Num(find(s.as_bytes(), n.as_bytes()).map_or(-1.0, |k| k as f64)))
}

pub fn starts_with(_: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    let [n] = a else { return None };
    Some(Value::Bool(text(t)?.starts_with(text(n)?)))
}

pub fn ends_with(_: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    let [n] = a else { return None };
    Some(Value::Bool(text(t)?.ends_with(text(n)?)))
}

pub fn str_includes(_: &mut Interp, t: &Value, a: &[Value]) -> Option<Value> {
    let ([n], s) = (a, text(t)?) else { return None };
    Some(Value::Bool(find(s.as_bytes(), text(n)?.as_bytes()).is_some()))
}

/// Where `n` is in `s`.
fn find(s: &[u8], n: &[u8]) -> Option<usize> {
    if s.len() >= 64 {
        // SAFETY: both come from strings.
        return unsafe { std::str::from_utf8_unchecked(s).find(std::str::from_utf8_unchecked(n)) };
    }
    let Some((&first, rest)) = n.split_first() else { return Some(0) };
    if n.len() > s.len() {
        return None;
    }
    (0..=s.len() - n.len()).find(|&k| s[k] == first && &s[k + 1..k + n.len()] == rest)
}

/// Whether a function is still the built-in one with this shortcut.
pub fn is(f: &Value, quick: Quick) -> bool {
    matches!(f, Value::Obj(o) if matches!(o.borrow().kind, Kind::Function(crate::interp::Callable::Native(_, Some(q))) if q as usize == quick as usize))
}

/// Gives a built-in function that's a property of `o` a shortcut.
fn shorten(o: &Rc<RefCell<Object>>, name: &str, quick: Quick) {
    let f = match o.borrow().get_own(name) {
        Some(crate::interp::Slot::Data(Value::Obj(f))) => f.clone(),
        _ => return,
    };
    let mut f = f.borrow_mut();
    if let Kind::Function(crate::interp::Callable::Native(_, q)) = &mut f.kind {
        *q = Some(quick);
    }
}

/// Gives the built-in functions their shortcuts, once they're all there.
pub fn install(i: &mut Interp) {
    let own = |o: &Rc<RefCell<Object>>, k: &str| match o.borrow().get_own(k) {
        Some(crate::interp::Slot::Data(Value::Obj(v))) => Some(v.clone()),
        _ => None,
    };
    let g = i.global_obj.clone();
    let list: [(Option<Rc<RefCell<Object>>>, &[(&str, Quick)]); 13] = [
        (Some(i.string_proto.clone()), &[
            ("charCodeAt", char_code_at),
            ("charAt", char_at),
            ("slice", str_slice),
            ("substring", substring),
            ("indexOf", index_of),
            ("startsWith", starts_with),
            ("endsWith", ends_with),
            ("includes", str_includes),
        ]),
        (Some(i.array_proto.clone()), &[("push", push), ("pop", pop), ("slice", arr_slice), ("indexOf", arr_index_of), ("includes", arr_includes)]),
        (Some(i.object_proto.clone()), &[("hasOwnProperty", has_own_property)]),
        (own(&g, "Array"), &[("isArray", is_array)]),
        (own(&g, "String"), &[("fromCharCode", from_char_code)]),
        (Some(i.regexp_proto.clone()), &[("exec", re_exec), ("test", re_test)]),
        (Some(g.clone()), &[("String", string), ("parseInt", parse_int)]),
        (own(&g, "Number").and_then(|c| own(&c, "prototype")), &[("toString", number_to_string)]),
        (own(&g, "Math"), &[("max", max), ("min", min)]),
        (Some(i.map_proto.clone()), &[("get", map_get), ("has", map_has), ("set", map_set)]),
        (Some(i.set_proto.clone()), &[("has", set_has), ("add", set_add)]),
        (own(&g, "WeakMap").and_then(|c| own(&c, "prototype")), &[("get", map_get), ("has", map_has), ("set", weak_set)]),
        (own(&g, "WeakSet").and_then(|c| own(&c, "prototype")), &[("has", set_has), ("add", weak_add)]),
    ];
    for (o, fs) in list {
        let Some(o) = o else { continue };
        for &(name, q) in fs {
            shorten(&o, name, q);
        }
    }
    if let Some(m) = own(&g, "Math") {
        for name in ["abs", "floor", "ceil", "trunc", "sqrt", "sin", "cos", "round"] {
            if let Some(q) = of_math(name) {
                shorten(&m, name, q);
            }
        }
    }
}
