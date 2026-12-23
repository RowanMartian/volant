//! RegExp objects and the string methods that take them: `exec`, `test`,
//! `match`, `matchAll`, `search`, `replace`, `replaceAll` and `split`.

use crate::interp::{Interp, Kind, Obj, Res, Slot, Value};
use crate::regex::{Captures, Regex};
use std::rc::Rc;

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or(Value::Undefined)
}

/// The compiled pattern behind a RegExp value.
pub fn regex_of(v: &Value) -> Option<(Rc<Regex>, Obj)> {
    match v {
        Value::Obj(o) => match &o.borrow().kind {
            Kind::RegExp(r, _) => Some((r.clone(), o.clone())),
            _ => None,
        },
        _ => None,
    }
}

fn def(i: &Interp, o: &Obj, name: &str, f: impl Fn(&mut Interp, Value, Vec<Value>) -> Res<Value> + 'static) {
    let fv = i.native(f);
    if let Value::Obj(fo) = &fv {
        fo.borrow_mut().set_own("name", Value::Str(name.into()));
    }
    o.borrow_mut().set_own(name, fv);
}

fn getter(i: &Interp, o: &Obj, name: &str, f: impl Fn(&mut Interp, Value, Vec<Value>) -> Res<Value> + 'static) {
    let fv = i.native(f);
    o.borrow_mut().set_slot(name, Slot::accessor(Some(fv), None));
}

/// Units a..b of a string as a string (half a surrogate pair becomes U+FFFD).
fn substr(units: &[u16], a: usize, b: usize) -> Value {
    let (a, b) = (a.min(units.len()), b.min(units.len()));
    Value::Str(String::from_utf16_lossy(&units[a.min(b)..b]).into())
}

fn push_char(out: &mut Vec<u16>, c: char) {
    let mut buf = [0u16; 2];
    out.extend_from_slice(c.encode_utf16(&mut buf));
}

fn units_of(s: &str) -> Vec<u16> {
    if s.is_ascii() {
        return s.bytes().map(u16::from).collect();
    }
    s.encode_utf16().collect()
}

thread_local! {
    /// The UTF-16 form of the last long string a regexp ran over: loops call
    /// exec or test again and again on the same text. The entry holds its
    /// string, so the address it's found by can't be reused while cached.
    static LAST_UNITS: std::cell::RefCell<Option<(Rc<str>, Rc<[u16]>)>> = const { std::cell::RefCell::new(None) };
}

/// `units_of`, shared with the next call on the same string.
fn units_cached(s: &Rc<str>) -> Rc<[u16]> {
    if s.len() < 256 {
        if s.is_ascii() {
            return s.bytes().map(u16::from).collect();
        }
        return units_of(s).into();
    }
    LAST_UNITS.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((k, u)) = &*c {
            if Rc::ptr_eq(k, s) {
                return u.clone();
            }
        }
        let u: Rc<[u16]> = units_of(s).into();
        *c = Some((s.clone(), u.clone()));
        u
    })
}

/// The array `exec` returns: the match, its groups, `index`, `input` and `groups`.
fn match_array(i: &mut Interp, re: &Regex, caps: &Captures, chars: &[u16], input: &Rc<str>) -> Res<Value> {
    let items: Vec<Value> = caps.iter().map(|c| c.map(|(a, b)| substr(chars, a, b)).unwrap_or(Value::Undefined)).collect();
    let arr = i.array(items);
    let start = caps[0].map(|c| c.0).unwrap_or(0);
    i.set(&arr, "index", Value::Num(start as f64))?;
    i.set(&arr, "input", Value::Str(input.clone().into()))?;
    let groups = if re.names.is_empty() {
        Value::Undefined
    } else {
        let g = i.obj(Kind::Plain);
        for (name, k) in &re.names {
            let v = caps.get(*k).copied().flatten().map(|(a, b)| substr(chars, a, b)).unwrap_or(Value::Undefined);
            i.set(&g, name, v)?;
        }
        g
    };
    i.set(&arr, "groups", groups)?;
    if re.indices {
        let pair = |i: &mut Interp, c: Option<(usize, usize)>| c.map(|(a, b)| i.array(vec![Value::Num(a as f64), Value::Num(b as f64)])).unwrap_or(Value::Undefined);
        let list: Vec<Value> = caps.iter().map(|c| pair(i, *c)).collect();
        let indices = i.array(list);
        let named = if re.names.is_empty() {
            Value::Undefined
        } else {
            let g = i.obj(Kind::Plain);
            for (name, k) in &re.names {
                let v = pair(i, caps.get(*k).copied().flatten());
                i.set(&g, name, v)?;
            }
            g
        };
        i.set(&indices, "groups", named)?;
        i.set(&arr, "indices", indices)?;
    }
    Ok(arr)
}

/// RegExp.prototype.exec, honouring `lastIndex` for global and sticky patterns.
fn exec(i: &mut Interp, re: &Regex, o: &Obj, input: &Rc<str>) -> Res<Option<(Captures, Rc<[u16]>)>> {
    let chars = units_cached(input);
    let uses_last = re.global || re.sticky;
    let ov = Value::Obj(o.clone());
    let start = if uses_last {
        let l = i.get(&ov, "lastIndex")?;
        let n = i.to_number(&l)?;
        if n.is_nan() || n < 0.0 { 0 } else { n as usize }
    } else {
        0
    };
    if start > chars.len() {
        i.set(&ov, "lastIndex", Value::Num(0.0))?;
        return Ok(None);
    }
    match re.exec_at(&chars, start) {
        None => {
            if uses_last {
                i.set(&ov, "lastIndex", Value::Num(0.0))?;
            }
            Ok(None)
        }
        Some(caps) => {
            if uses_last {
                let end = caps[0].map(|c| c.1).unwrap_or(0);
                i.set(&ov, "lastIndex", Value::Num(end as f64))?;
            }
            Ok(Some((caps, chars)))
        }
    }
}

/// Every match from the start (for global replace, match and matchAll).
/// Past an empty match at `at`: one code unit, or a whole surrogate pair
/// for a unicode regexp.
fn step(re: &Regex, chars: &[u16], at: usize) -> usize {
    let pair = re.unicode
        && matches!(chars.get(at), Some(0xD800..=0xDBFF))
        && matches!(chars.get(at + 1), Some(0xDC00..=0xDFFF));
    at + if pair { 2 } else { 1 }
}

fn all_matches(re: &Regex, chars: &[u16]) -> Vec<Captures> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos <= chars.len() {
        let Some(caps) = re.exec_at(chars, pos) else { break };
        let (a, b) = caps[0].unwrap_or((pos, pos));
        pos = if b == a { step(re, chars, b) } else { b };
        out.push(caps);
        if !re.global || out.len() > 1_000_000 {
            break;
        }
    }
    out
}

/// `$&`, `$1`, `$<name>`, `` $` ``, `$'` and `$$` in a replacement string.
fn expand(template: &str, re: &Regex, caps: &Captures, chars: &[u16]) -> Vec<u16> {
    let t: Vec<char> = template.chars().collect();
    let (a, b) = caps[0].unwrap_or((0, 0));
    let mut out = Vec::new();
    let mut k = 0;
    while k < t.len() {
        if t[k] != '$' || k + 1 >= t.len() {
            push_char(&mut out, t[k]);
            k += 1;
            continue;
        }
        let n = t[k + 1];
        match n {
            '$' => {
                out.push(b'$' as u16);
                k += 2;
            }
            '&' => {
                out.extend(&chars[a..b]);
                k += 2;
            }
            '`' => {
                out.extend(&chars[..a]);
                k += 2;
            }
            '\'' => {
                out.extend(&chars[b.min(chars.len())..]);
                k += 2;
            }
            '0'..='9' => {
                let one = n.to_digit(10).unwrap_or(0) as usize;
                let two = t.get(k + 2).and_then(|d| d.to_digit(10)).map(|d| one * 10 + d as usize);
                let (g, used) = match two {
                    Some(g) if g >= 1 && g <= re.groups => (g, 3),
                    _ => (one, 2),
                };
                if g >= 1 && g <= re.groups {
                    if let Some(Some((x, y))) = caps.get(g) {
                        out.extend(&chars[*x..*y]);
                    }
                    k += used;
                } else {
                    out.push(b'$' as u16);
                    k += 1;
                }
            }
            '<' if !re.names.is_empty() => {
                let close = t[k + 2..].iter().position(|&c| c == '>');
                match close {
                    Some(len) => {
                        let name: String = t[k + 2..k + 2 + len].iter().collect();
                        if let Some((_, g)) = re.names.iter().find(|(x, _)| *x == name) {
                            if let Some(Some((x, y))) = caps.get(*g) {
                                out.extend(&chars[*x..*y]);
                            }
                        }
                        k += len + 3;
                    }
                    None => {
                        out.push(b'$' as u16);
                        k += 1;
                    }
                }
            }
            _ => {
                out.push(b'$' as u16);
                k += 1;
            }
        }
    }
    out
}

fn replace_regex(i: &mut Interp, s: &Rc<str>, re: &Regex, o: &Obj, with: &Value) -> Res<Value> {
    let chars = units_of(&s);
    if re.global {
        i.set(&Value::Obj(o.clone()), "lastIndex", Value::Num(0.0))?;
    }
    let matches = all_matches(re, &chars);
    let mut out: Vec<u16> = Vec::new();
    let mut last = 0;
    for caps in &matches {
        let (a, b) = caps[0].unwrap_or((0, 0));
        out.extend(&chars[last.min(a)..a]);
        let rep = if Interp::is_callable(with) {
            let mut args: Vec<Value> = caps.iter().map(|c| c.map(|(x, y)| substr(&chars, x, y)).unwrap_or(Value::Undefined)).collect();
            args.push(Value::Num(a as f64));
            args.push(Value::Str(s.clone().into()));
            if !re.names.is_empty() {
                let g = i.obj(Kind::Plain);
                for (name, k) in &re.names {
                    let v = caps.get(*k).copied().flatten().map(|(x, y)| substr(&chars, x, y)).unwrap_or(Value::Undefined);
                    i.set(&g, name, v)?;
                }
                args.push(g);
            }
            let r = i.call(with, Value::Undefined, args)?;
            units_of(&i.to_str(&r)?)
        } else {
            let t = i.to_str(with)?;
            expand(&t, re, caps, &chars)
        };
        out.extend_from_slice(&rep);
        last = b;
    }
    out.extend(&chars[last.min(chars.len())..]);
    Ok(Value::Str(String::from_utf16_lossy(&out).into()))
}

fn split_regex(i: &mut Interp, s: &Rc<str>, re: &Regex, limit: usize) -> Value {
    let chars = units_of(&s);
    let mut out: Vec<Value> = Vec::new();
    if chars.is_empty() {
        return i.array(if re.exec_at(&chars, 0).is_some() { vec![] } else { vec![Value::Str(s.clone().into())] });
    }
    let (mut p, mut q) = (0usize, 0usize);
    while q < chars.len() && out.len() < limit {
        let Some(caps) = re.exec_at(&chars, q) else { break };
        let (a, b) = caps[0].unwrap_or((q, q));
        if a >= chars.len() {
            break;
        }
        if a == b && a == p {
            q = step(re, &chars, a);
            continue;
        }
        out.push(substr(&chars, p, a));
        for c in caps.iter().skip(1) {
            out.push(c.map(|(x, y)| substr(&chars, x, y)).unwrap_or(Value::Undefined));
        }
        p = b;
        q = if a == b { step(re, &chars, b) } else { b };
    }
    out.push(substr(&chars, p, chars.len()));
    out.truncate(limit);
    i.array(out)
}

fn to_regex(i: &mut Interp, v: &Value, flags: &str) -> Res<(Rc<Regex>, Obj)> {
    if let Some(r) = regex_of(v) {
        return Ok(r);
    }
    let src: Rc<str> = match v {
        Value::Undefined => "(?:)".into(),
        v => i.to_str(v)?,
    };
    let rv = i.regexp(&src, &flags.into())?;
    Ok(regex_of(&rv).expect("a regexp"))
}

pub fn install(i: &mut Interp) {
    let rp = i.regexp_proto.clone();
    let ctor = i.native(|i, t, a| {
        let is_new = matches!(&t, Value::Obj(o) if o.borrow().get_own("__new__").is_some());
        let pat = arg(&a, 0);
        // RegExp(re) without `new` (and no flags) is `re` itself.
        if !is_new && matches!(arg(&a, 1), Value::Undefined) && is_regexp(i, &pat)? {
            let c = i.get(&pat, "constructor")?;
            let me = i.get(&Value::Obj(i.global_obj.clone()), "RegExp")?;
            if Interp::strict_eq(&c, &me) {
                return Ok(pat);
            }
        }
        // A regexp-like object (one with a truthy [Symbol.match]): its source and flags.
        if matches!(&pat, Value::Obj(o) if !matches!(o.borrow().kind, Kind::RegExp(..))) && is_regexp(i, &pat)? {
            let src = i.get(&pat, "source")?;
            let src = i.to_str(&src)?;
            let flags = match arg(&a, 1) {
                Value::Undefined => {
                    let f = i.get(&pat, "flags")?;
                    i.to_str(&f)?
                }
                f => i.to_str(&f)?,
            };
            return i.regexp(&src, &flags);
        }
        let (src, flags): (Rc<str>, Rc<str>) = match (&arg(&a, 0), arg(&a, 1)) {
            (Value::Obj(o), f) if matches!(o.borrow().kind, Kind::RegExp(..)) => {
                let (s, fl) = match &o.borrow().kind {
                    Kind::RegExp(_, sf) => (sf.0.clone(), sf.1.clone()),
                    _ => unreachable!(),
                };
                (s, if matches!(f, Value::Undefined) { fl } else { i.to_str(&f)? })
            }
            (p, f) => (
                if matches!(p, Value::Undefined) { "(?:)".into() } else { i.to_str(p)? },
                if matches!(f, Value::Undefined) { "".into() } else { i.to_str(&f)? },
            ),
        };
        i.regexp(&src, &flags)
    });
    let Value::Obj(co) = ctor.clone() else { unreachable!() };
    co.borrow_mut().set_own("prototype", Value::Obj(rp.clone()));
    co.borrow_mut().set_own("name", Value::Str("RegExp".into()));
    rp.borrow_mut().set_own("constructor", ctor.clone());
    def(i, &co, "escape", |i, _t, a| {
        let s = i.to_str(&arg(&a, 0))?;
        let mut out = String::new();
        for c in s.chars() {
            if "\\^$.*+?()[]{}|/-".contains(c) {
                out.push('\\');
            }
            out.push(c);
        }
        Ok(Value::Str(out.into()))
    });
    i.global_obj.borrow_mut().set_own("RegExp", ctor);

    def(i, &rp, "exec", |i, t, a| {
        let Some((re, o)) = regex_of(&t) else { return i.throw("TypeError", "exec called on a non-RegExp") };
        let input = i.to_str(&arg(&a, 0))?;
        match exec(i, &re, &o, &input)? {
            Some((caps, chars)) => match_array(i, &re, &caps, &chars, &input),
            None => Ok(Value::Null),
        }
    });
    def(i, &rp, "test", |i, t, a| {
        let Some((re, o)) = regex_of(&t) else { return i.throw("TypeError", "test called on a non-RegExp") };
        let input = i.to_str(&arg(&a, 0))?;
        Ok(Value::Bool(exec(i, &re, &o, &input)?.is_some()))
    });
    // Generic: "/" + source + "/" + flags of any object.
    def(i, &rp, "toString", |i, t, _a| {
        if !matches!(t, Value::Obj(_)) {
            return i.throw("TypeError", "RegExp.prototype.toString called on a non-object");
        }
        let s = i.get(&t, "source")?;
        let s = i.to_str(&s)?;
        let f = i.get(&t, "flags")?;
        let f = i.to_str(&f)?;
        Ok(Value::Str(format!("/{s}/{f}").into()))
    });
    getter(i, &rp, "source", |i, t, _a| {
        Ok(match &t {
            Value::Obj(o) => match &o.borrow().kind {
                Kind::RegExp(_, sf) => Value::Str(escape_source(&sf.0).into()),
                _ if Rc::ptr_eq(o, &i.regexp_proto) => Value::Str("(?:)".into()),
                _ => return i.throw("TypeError", "RegExp.prototype.source getter called on a non-RegExp"),
            },
            _ => return i.throw("TypeError", "RegExp.prototype.source getter called on a non-object"),
        })
    });
    // The flags, read through the flag getters in the spec's order.
    getter(i, &rp, "flags", |i, t, _a| {
        if !matches!(t, Value::Obj(_)) {
            return i.throw("TypeError", "RegExp.prototype.flags getter called on a non-object");
        }
        let mut out = String::new();
        for (c, name) in [('d', "hasIndices"), ('g', "global"), ('i', "ignoreCase"), ('m', "multiline"), ('s', "dotAll"), ('u', "unicode"), ('v', "unicodeSets"), ('y', "sticky")] {
            let v = i.get(&t, name)?;
            if Interp::truthy(&v) {
                out.push(c);
            }
        }
        Ok(Value::Str(out.into()))
    });
    for (name, flag) in [("global", 'g'), ("ignoreCase", 'i'), ("multiline", 'm'), ("dotAll", 's'), ("unicode", 'u'), ("sticky", 'y'), ("hasIndices", 'd'), ("unicodeSets", 'v')] {
        getter(i, &rp, name, move |_i, t, _a| {
            Ok(match &t {
                Value::Obj(o) => match &o.borrow().kind {
                    Kind::RegExp(_, sf) => Value::Bool(sf.1.contains(flag)),
                    _ => Value::Undefined,
                },
                _ => Value::Undefined,
            })
        });
    }

    // String methods that take patterns: regexes go here, strings keep the old paths.
    let sp = i.string_proto.clone();
    let old = |name: &str| match sp.borrow().get_own(name) {
        Some(Slot::Data(v)) => v.clone(),
        _ => Value::Undefined,
    };
    let this_str = |i: &mut Interp, t: &Value| -> Res<Rc<str>> {
        match t {
            Value::Undefined | Value::Null => i.throw("TypeError", "String method called on null or undefined"),
            v => i.to_str(v),
        }
    };
    def(i, &sp, "match", move |i, t, a| {
        let s = this_str(i, &t)?;
        let (re, o) = to_regex(i, &arg(&a, 0), "")?;
        if !re.global {
            return match exec(i, &re, &o, &s)? {
                Some((caps, chars)) => match_array(i, &re, &caps, &chars, &s),
                None => Ok(Value::Null),
            };
        }
        let chars = units_of(&s);
        let found: Vec<Value> = all_matches(&re, &chars).iter().map(|c| c[0].map(|(x, y)| substr(&chars, x, y)).unwrap_or(Value::Undefined)).collect();
        i.set(&Value::Obj(o), "lastIndex", Value::Num(0.0))?;
        Ok(if found.is_empty() { Value::Null } else { i.array(found) })
    });
    def(i, &sp, "matchAll", move |i, t, a| {
        let s = this_str(i, &t)?;
        let (re, _) = to_regex(i, &arg(&a, 0), "g")?;
        if !re.global {
            return i.throw("TypeError", "matchAll needs a global (g) regular expression");
        }
        let chars = units_of(&s);
        let mut out = Vec::new();
        for caps in all_matches(&re, &chars) {
            out.push(match_array(i, &re, &caps, &chars, &s)?);
        }
        Ok(crate::promise::make_iter_of(i, crate::vm::IterState::List(out, 0), Some("RegExp String Iterator")))
    });
    def(i, &sp, "search", move |i, t, a| {
        let s = this_str(i, &t)?;
        let (re, _) = to_regex(i, &arg(&a, 0), "")?;
        let chars = units_of(&s);
        Ok(Value::Num(re.exec_at(&chars, 0).and_then(|c| c[0]).map(|c| c.0 as f64).unwrap_or(-1.0)))
    });
    for name in ["replace", "replaceAll"] {
        let prev = native_of(i, &old(name));
        def(i, &sp, name, move |i, t, a| {
            let pat = arg(&a, 0);
            if let Some((re, o)) = regex_of(&pat) {
                if name == "replaceAll" && !re.global {
                    return i.throw("TypeError", "replaceAll needs a global (g) regular expression");
                }
                let s = this_str(i, &t)?;
                return replace_regex(i, &s, &re, &o, &arg(&a, 1));
            }
            // A string pattern: `$` patterns still apply to string replacements.
            let with = arg(&a, 1);
            if !Interp::is_callable(&with) {
                let w = i.to_str(&with)?;
                if w.contains('$') {
                    let s = this_str(i, &t)?;
                    let p = i.to_str(&pat)?;
                    let escaped: String = p.chars().flat_map(|c| if "\\^$.*+?()[]{}|/".contains(c) { vec!['\\', c] } else { vec![c] }).collect();
                    let flags = if name == "replaceAll" { "g" } else { "" };
                    let rv = i.regexp(&escaped.into(), &flags.into())?;
                    let (re, o) = regex_of(&rv).expect("a regexp");
                    return replace_regex(i, &s, &re, &o, &with);
                }
            }
            prev(i, t, a)
        });
    }
    let prev_split = native_of(i, &old("split"));
    def(i, &sp, "split", move |i, t, a| {
        if let Some((re, _)) = regex_of(&arg(&a, 0)) {
            let s = this_str(i, &t)?;
            let limit = match arg(&a, 1) {
                Value::Undefined => usize::MAX,
                l => i.to_number(&l)? as u32 as usize,
            };
            return Ok(split_regex(i, &s, &re, limit));
        }
        prev_split(i, t, a)
    });

    // The RegExp protocol: String methods hand a pattern object to its
    // [Symbol.match] (and so on); RegExp.prototype's take the native paths
    // above for a plain regexp, else the spec's generic steps (which call
    // `exec`, honor species and so on), from js/regexp_protocol.js.
    let exec0 = match rp.borrow().get_own("exec") {
        Some(Slot::Data(v)) => v.clone(),
        _ => Value::Undefined,
    };
    let regexp_ctor = match rp.borrow().get_own("constructor") {
        Some(Slot::Data(v)) => v.clone(),
        _ => Value::Undefined,
    };
    let generic = match i.run(include_str!("js/regexp_protocol.js")) {
        Ok(f) => i.call(&f, Value::Undefined, vec![exec0.clone()]).unwrap_or(Value::Undefined),
        Err(_) => Value::Undefined,
    };
    let part = |i: &mut Interp, name: &str| i.get(&generic, name).unwrap_or(Value::Undefined);
    // A regexp whose exec (and, where `species` matters, constructor) are the built-in ones.
    let plain = {
        let (exec0, regexp_ctor) = (exec0.clone(), regexp_ctor.clone());
        Rc::new(move |i: &mut Interp, t: &Value, species: bool| -> Res<bool> {
            let Value::Obj(o) = t else { return Ok(false) };
            if !matches!(o.borrow().kind, Kind::RegExp(..)) {
                return Ok(false);
            }
            // (Most are, and it's a look at two objects.)
            let theirs = |k: &str, v: &Value| o.borrow().get_own(k).is_none() && matches!(i.regexp_proto.borrow().get_own(k), Some(Slot::Data(x)) if Interp::strict_eq(x, v));
            if matches!(o.borrow().proto(), Some(p) if Rc::ptr_eq(p, &i.regexp_proto)) && theirs("exec", &exec0) && (!species || theirs("constructor", &regexp_ctor)) {
                return Ok(true);
            }
            let e = i.get(t, "exec")?;
            if !Interp::strict_eq(&e, &exec0) {
                return Ok(false);
            }
            Ok(!species || Interp::strict_eq(&i.get(t, "constructor")?, &regexp_ctor))
        })
    };
    for (sym, fast_name, species) in [("match", "match", false), ("matchAll", "matchAll", true), ("search", "search", false), ("replace", "replace", false), ("split", "split", true)] {
        let fast = native_of(i, &old(fast_name));
        let slow = part(i, sym);
        let plain = plain.clone();
        def(i, &rp, &format!("\0@{sym}"), move |i, t, a| {
            let (global, sticky) = match regex_of(&t) {
                Some((re, _)) => (re.global, re.sticky),
                None => (false, false),
            };
            // The native paths ignore lastIndex: a sticky regexp (whose match
            // starts there) and a search from a lastIndex other than +0 (which
            // search must reset, and can fail to) take the spec steps.
            let quick = plain(i, &t, species)?
                && (sym != "matchAll" || global)
                && (!sticky || sym == "split")
                && (sym != "search" || matches!(i.get(&t, "lastIndex")?, Value::Num(n) if n == 0.0 && n.is_sign_positive()));
            if quick {
                let s = i.to_str(&arg(&a, 0))?;
                let mut args = vec![t];
                args.extend(a.into_iter().skip(1));
                return fast(i, Value::Str(s.into()), args);
            }
            i.call(&slow, t, a)
        });
        let name = format!("[Symbol.{sym}]");
        if let Some(Slot::Data(Value::Obj(f))) = rp.borrow().get_own(&format!("\0@{sym}")) {
            f.borrow_mut().set_hidden("name", Value::Str(name.into()));
            f.borrow_mut().set_hidden("length", Value::Num(if sym == "replace" || sym == "split" { 2.0 } else { 1.0 }));
        }
        rp.borrow_mut().set_enumerable(&format!("\0@{sym}"), false);
    }
    {
        let fast = native_of(i, &old_of(&rp, "test"));
        let slow = part(i, "test");
        let plain = plain.clone();
        def(i, &rp, "test", move |i, t, a| if plain(i, &t, false)? { fast(i, t, a) } else { i.call(&slow, t, a) });
    }
    for (name, sym) in [("match", "match"), ("matchAll", "matchAll"), ("search", "search"), ("replace", "replace"), ("replaceAll", "replace"), ("split", "split")] {
        let fast = native_of(i, &old(name));
        let key = format!("\0@{sym}");
        def(i, &sp, name, move |i, t, a| {
            if matches!(t, Value::Undefined | Value::Null) {
                return i.throw("TypeError", &format!("String.prototype.{name} called on null or undefined"));
            }
            let pat = arg(&a, 0);
            if matches!(pat, Value::Obj(_)) {
                if (name == "replaceAll" || name == "matchAll") && is_regexp(i, &pat)? {
                    let f = i.get(&pat, "flags")?;
                    if matches!(f, Value::Undefined | Value::Null) {
                        return i.throw("TypeError", "the regular expression's flags are undefined");
                    }
                    if !i.to_str(&f)?.contains('g') {
                        return i.throw("TypeError", &format!("{name} needs a global (g) regular expression"));
                    }
                }
                let m = i.get(&pat, &key)?;
                if !matches!(m, Value::Undefined | Value::Null) {
                    if !Interp::is_callable(&m) {
                        return i.throw("TypeError", &format!("the pattern's [Symbol.{sym}] is not a function"));
                    }
                    let mut args = vec![t];
                    args.extend(a.into_iter().skip(1));
                    return i.call(&m, pat, args);
                }
                // No method of its own: the pattern goes in as its string
                // (a regexp whose [Symbol.match] is false is just "/a/").
                let s = i.to_str(&pat)?;
                let mut a = a;
                a[0] = Value::Str(s.into());
                return fast(i, t, a);
            }
            fast(i, t, a)
        });
    }
}

/// The function behind a built-in, to call without ceremony.
fn native_of(i: &Interp, f: &Value) -> crate::interp::Native {
    match f {
        Value::Obj(o) => match &o.borrow().kind {
            Kind::Function(crate::interp::Callable::Native(n, _)) => n.clone(),
            _ => unreachable!("a built-in"),
        },
        _ => native_of(i, &i.native(|_, _, _| Ok(Value::Undefined))),
    }
}

fn old_of(o: &Obj, name: &str) -> Value {
    match o.borrow().get_own(name) {
        Some(Slot::Data(v)) => v.clone(),
        _ => Value::Undefined,
    }
}

/// IsRegExp: an object's [Symbol.match] if it has one, else whether it's a regexp.
pub fn is_regexp(i: &mut Interp, v: &Value) -> Res<bool> {
    let Value::Obj(o) = v else { return Ok(false) };
    let m = i.get(v, "\0@match")?;
    if !matches!(m, Value::Undefined) {
        return Ok(Interp::truthy(&m));
    }
    Ok(matches!(o.borrow().kind, Kind::RegExp(..)))
}

/// A pattern as `source` shows it: `/` and line breaks escaped (outside
/// classes), so that `/${source}/` reads back as the same regexp.
fn escape_source(s: &str) -> String {
    if s.is_empty() {
        return "(?:)".into();
    }
    let mut out = String::with_capacity(s.len());
    let (mut class, mut escaped) = (false, false);
    for c in s.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            '/' if !escaped && !class => out.push_str("\\/"),
            _ => out.push(c),
        }
        if !escaped {
            if c == '[' {
                class = true;
            } else if c == ']' {
                class = false;
            }
        }
        escaped = c == '\\' && !escaped;
    }
    out
}
