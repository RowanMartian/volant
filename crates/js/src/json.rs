//! `JSON.stringify` and `JSON.parse`, straight between text and values.

use crate::interp::{num_to_string, FxBuild, Interp, Kind, Obj, Object, Res, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;

/// Appends `s` as a JSON string.
fn quote(out: &mut String, s: &str) {
    out.push('"');
    let b = s.as_bytes();
    let mut from = 0;
    for (i, &c) in b.iter().enumerate() {
        if c >= 0x20 && c != b'"' && c != b'\\' {
            continue;
        }
        out.push_str(&s[from..i]);
        from = i + 1;
        match c {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            8 => out.push_str("\\b"),
            12 => out.push_str("\\f"),
            c => _ = write!(out, "\\u{c:04x}"),
        }
    }
    out.push_str(&s[from..]);
    out.push('"');
}

/// Which property is being written.
#[derive(Clone, Copy)]
enum Key<'a> {
    Name(&'a Rc<str>),
    At(usize),
}

impl Key<'_> {
    fn value(self) -> Value {
        match self {
            Key::Name(k) => Value::Str(k.into()),
            Key::At(n) => Value::Str(n.to_string().into()),
        }
    }
}

struct Writer {
    out: String,
    indent: String,
    /// The replacer function.
    replacer: Option<Value>,
    /// The replacer list.
    only: Option<Vec<Rc<str>>>,
    /// The objects it's inside.
    within: Vec<Obj>,
}

impl Writer {
    fn line(&mut self) {
        if !self.indent.is_empty() {
            self.out.push('\n');
            for _ in 0..self.within.len() {
                self.out.push_str(&self.indent);
            }
        }
    }

    /// Writes a property's value (`lead` goes before it); false if it's one that's left out.
    fn value(&mut self, i: &mut Interp, holder: &Value, key: Key, mut v: Value, lead: impl FnOnce(&mut Self)) -> Res<bool> {
        if matches!(v, Value::Obj(_) | Value::BigInt(_)) {
            let f = i.get(&v, "toJSON")?;
            if Interp::is_callable(&f) {
                v = i.call(&f, v, vec![key.value()])?;
            }
        }
        if let Some(f) = self.replacer.clone() {
            v = i.call(&f, holder.clone(), vec![key.value(), v])?;
        }
        if let Value::Obj(o) = &v {
            let boxed = match &o.borrow().kind {
                Kind::Boxed(p) => Some(p.clone()),
                _ => None,
            };
            match boxed {
                Some(Value::Num(_)) => v = Value::Num(i.to_number(&v)?),
                Some(Value::Str(s)) if !s.starts_with("\0@") => v = Value::Str(i.to_str(&v)?.into()),
                Some(p @ (Value::Bool(_) | Value::BigInt(_))) => v = p,
                _ => {}
            }
        }
        match &v {
            Value::Undefined => return Ok(false),
            // A symbol is left out, as undefined is.
            Value::Str(s) if s.starts_with("\0@") => return Ok(false),
            Value::Obj(_) if Interp::is_callable(&v) => return Ok(false),
            _ => {}
        }
        lead(self);
        match &v {
            Value::Null | Value::Undefined => self.out.push_str("null"),
            Value::Bool(b) => self.out.push_str(if *b { "true" } else { "false" }),
            Value::Num(n) if !n.is_finite() => self.out.push_str("null"),
            Value::Num(n) if *n == *n as i32 as f64 => _ = write!(self.out, "{}", *n as i32),
            Value::Num(n) => self.out.push_str(&num_to_string(*n)),
            Value::Str(s) => quote(&mut self.out, s),
            Value::BigInt(_) => return i.throw("TypeError", "BigInt value can't be serialized in JSON"),
            Value::Obj(o) => {
                if self.within.iter().any(|x| Rc::ptr_eq(x, o)) {
                    return i.throw("TypeError", "converting a circular structure to JSON");
                }
                i.depth += 1;
                if i.depth > i.max_depth {
                    i.depth -= 1;
                    return Err(i.recursion_error());
                }
                self.within.push(o.clone());
                let r = self.object(i, &v, o);
                self.within.pop();
                i.depth -= 1;
                r?;
            }
        }
        Ok(true)
    }

    fn object(&mut self, i: &mut Interp, v: &Value, o: &Obj) -> Res<()> {
        // (Through a proxy: what its traps say.)
        let mut under = v.clone();
        let mut proxy = false;
        while let Some((t, _)) = Interp::proxy_parts(&under) {
            under = t;
            proxy = true;
        }
        if matches!(&under, Value::Obj(u) if u.borrow().is_array()) {
            let len = i.get(v, "length")?;
            let len = i.to_number(&len)? as usize;
            self.out.push('[');
            for n in 0..len {
                let here = match &o.borrow().kind {
                    Kind::Array(a) => a.get(n).cloned(),
                    _ => None,
                };
                let x = match here {
                    Some(x) => x,
                    None => i.get(v, &n.to_string())?,
                };
                if n > 0 {
                    self.out.push(',');
                }
                self.line();
                if !self.value(i, v, Key::At(n), x, |_| {})? {
                    self.out.push_str("null");
                }
            }
            self.end(len > 0);
            self.out.push(']');
            return Ok(());
        }
        let keys: Vec<(Rc<str>, usize)> = if let Some(only) = &self.only {
            only.iter().map(|k| (k.clone(), usize::MAX)).collect()
        } else if proxy {
            i.enumerable_keys_of(v)?.into_iter().map(|k| (k, usize::MAX)).collect()
        } else {
            o.borrow().placed_keys()
        };
        self.out.push('{');
        let mut any = false;
        for (k, at) in &keys {
            if k.starts_with('\0') {
                continue;
            }
            let here = o.borrow().value_at(*at, k).cloned();
            let x = match here {
                Some(x) => x,
                None => i.get(v, k)?,
            };
            any |= self.value(i, v, Key::Name(k), x, |w| {
                if any {
                    w.out.push(',');
                }
                w.line();
                quote(&mut w.out, k);
                w.out.push_str(if w.indent.is_empty() { ":" } else { ": " });
            })?;
        }
        self.end(any);
        self.out.push('}');
        Ok(())
    }

    /// The line break before a closing bracket.
    fn end(&mut self, any: bool) {
        if any && !self.indent.is_empty() {
            self.out.push('\n');
            for _ in 1..self.within.len() {
                self.out.push_str(&self.indent);
            }
        }
    }
}

/// `JSON.stringify(v, replacer, space)`
pub fn stringify(i: &mut Interp, v: Value, replacer: &Value, space: &Value) -> Res<Value> {
    let mut w = Writer { out: String::new(), indent: String::new(), replacer: None, only: None, within: Vec::new() };
    if Interp::is_callable(replacer) {
        w.replacer = Some(replacer.clone());
    } else if matches!(replacer, Value::Obj(o) if o.borrow().is_array()) {
        let mut only: Vec<Rc<str>> = Vec::new();
        for x in crate::builtins::items(i, replacer)? {
            let named = match &x {
                Value::Str(s) => !s.starts_with("\0@"),
                Value::Num(_) => true,
                Value::Obj(o) => matches!(o.borrow().kind, Kind::Boxed(Value::Str(_) | Value::Num(_))),
                _ => false,
            };
            if named {
                let k = i.to_str(&x)?;
                if !only.contains(&k) {
                    only.push(k);
                }
            }
        }
        w.only = Some(only);
    }
    let space = match space {
        Value::Obj(o) if matches!(o.borrow().kind, Kind::Boxed(Value::Num(_))) => Value::Num(i.to_number(space)?),
        Value::Obj(o) if matches!(o.borrow().kind, Kind::Boxed(Value::Str(_))) => Value::Str(i.to_str(space)?.into()),
        s => s.clone(),
    };
    match space {
        Value::Num(n) => w.indent = " ".repeat(n.clamp(0.0, 10.0) as usize),
        Value::Str(s) => w.indent = s.chars().take(10).collect(),
        _ => {}
    }
    let none: Rc<str> = "".into();
    let holder = match &w.replacer {
        Some(_) => {
            let h = i.obj(Kind::Plain);
            i.set(&h, "", v.clone())?;
            h
        }
        None => Value::Undefined,
    };
    Ok(match w.value(i, &holder, Key::Name(&none), v, |_| {})? {
        true => Value::Str(w.out.into()),
        false => Value::Undefined,
    })
}

struct Parser<'a> {
    text: &'a str,
    s: &'a [u8],
    at: usize,
    depth: u32,
    /// The property names so far (most come again and again).
    names: HashMap<&'a str, Rc<str>, FxBuild>,
    proto: Obj,
}

/// `JSON.parse(text)`; where it went wrong if it isn't JSON.
pub fn parse(i: &Interp, text: &str) -> Result<Value, usize> {
    let mut p = Parser { text, s: text.as_bytes(), at: 0, depth: 0, names: HashMap::default(), proto: i.object_proto.clone() };
    let v = p.value(i).ok_or(p.at)?;
    p.space();
    if p.at == p.s.len() { Ok(v) } else { Err(p.at) }
}

impl<'a> Parser<'a> {
    #[inline]
    fn space(&mut self) {
        while let Some(b' ' | b'\n' | b'\r' | b'\t') = self.s.get(self.at) {
            self.at += 1;
        }
    }

    #[inline]
    fn eat(&mut self, c: u8) -> bool {
        let is = self.s.get(self.at) == Some(&c);
        self.at += is as usize;
        is
    }

    fn word(&mut self, w: &str, v: Value) -> Option<Value> {
        self.s[self.at..].starts_with(w.as_bytes()).then(|| {
            self.at += w.len();
            v
        })
    }

    fn value(&mut self, i: &Interp) -> Option<Value> {
        self.space();
        match *self.s.get(self.at)? {
            b'"' => {
                self.at += 1;
                match self.plain() {
                    Some(s) => Some(Value::Str(s.into())),
                    None => self.escaped().map(|s| Value::Str(s.into())),
                }
            }
            b'{' => {
                self.at += 1;
                self.depth += 1;
                if self.depth > 2000 {
                    return None;
                }
                let mut o = Object::new(Some(self.proto.clone()), Kind::Plain);
                self.space();
                if !self.eat(b'}') {
                    loop {
                        self.space();
                        if !self.eat(b'"') {
                            return None;
                        }
                        let k: Rc<str> = match self.plain() {
                            Some(k) => self.names.entry(k).or_insert_with(|| k.into()).clone(),
                            None => self.escaped()?.into(),
                        };
                        self.space();
                        if !self.eat(b':') {
                            return None;
                        }
                        let v = self.value(i)?;
                        o.set_own_rc(&k, v);
                        self.space();
                        if self.eat(b'}') {
                            break;
                        }
                        if !self.eat(b',') {
                            return None;
                        }
                    }
                }
                self.depth -= 1;
                Some(Value::Obj(Rc::new(RefCell::new(o))))
            }
            b'[' => {
                self.at += 1;
                self.depth += 1;
                if self.depth > 2000 {
                    return None;
                }
                let mut a = Vec::new();
                self.space();
                if !self.eat(b']') {
                    loop {
                        a.push(self.value(i)?);
                        self.space();
                        if self.eat(b']') {
                            break;
                        }
                        if !self.eat(b',') {
                            return None;
                        }
                    }
                }
                self.depth -= 1;
                Some(i.array(a))
            }
            b't' => self.word("true", Value::Bool(true)),
            b'f' => self.word("false", Value::Bool(false)),
            b'n' => self.word("null", Value::Null),
            b'-' | b'0'..=b'9' => self.number(),
            _ => None,
        }
    }

    fn digits(&mut self) -> Option<()> {
        let from = self.at;
        while self.s.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }
        (self.at > from).then_some(())
    }

    /// `-`? (`0` | [1-9][0-9]*) (`.` digits)? (e [+-]? digits)?
    fn number(&mut self) -> Option<Value> {
        let from = self.at;
        self.eat(b'-');
        let whole = self.at;
        if !self.eat(b'0') {
            self.digits()?;
        }
        let mut int = self.at - whole <= 15;
        if self.eat(b'.') {
            int = false;
            self.digits()?;
        }
        if let Some(b'e' | b'E') = self.s.get(self.at) {
            int = false;
            self.at += 1;
            if !self.eat(b'+') {
                self.eat(b'-');
            }
            self.digits()?;
        }
        if int {
            let n = self.s[whole..self.at].iter().fold(0i64, |n, d| n * 10 + (d - b'0') as i64) as f64;
            return Some(Value::Num(if whole > from { -n } else { n }));
        }
        self.text[from..self.at].parse().ok().map(Value::Num)
    }

    /// The rest of a string, if there's nothing in it to decode (else, nothing is read).
    #[inline]
    fn plain(&mut self) -> Option<&'a str> {
        let from = self.at;
        let len = self.s[from..].iter().position(|&c| c == b'"' || c == b'\\' || c < 0x20)?;
        if self.s[from + len] != b'"' {
            return None;
        }
        self.at = from + len + 1;
        Some(&self.text[from..from + len])
    }

    fn hex4(&mut self) -> Option<u32> {
        let h = self.s.get(self.at..self.at + 4)?;
        let n = h.iter().try_fold(0, |n, &c| Some(n * 16 + (c as char).to_digit(16)?))?;
        self.at += 4;
        Some(n)
    }

    fn escaped(&mut self) -> Option<String> {
        let mut out = String::new();
        loop {
            let from = self.at;
            self.at += self.s[from..].iter().position(|&c| c == b'"' || c == b'\\' || c < 0x20)?;
            out.push_str(&self.text[from..self.at]);
            if self.eat(b'"') {
                return Some(out);
            }
            if !self.eat(b'\\') {
                return None;
            }
            let c = *self.s.get(self.at)?;
            self.at += 1;
            out.push(match c {
                b'"' => '"',
                b'\\' => '\\',
                b'/' => '/',
                b'b' => '\u{8}',
                b'f' => '\u{c}',
                b'n' => '\n',
                b'r' => '\r',
                b't' => '\t',
                b'u' => {
                    let mut u = self.hex4()?;
                    if (0xd800..0xdc00).contains(&u) && self.s[self.at..].starts_with(b"\\u") {
                        let back = self.at;
                        self.at += 2;
                        let low = self.hex4()?;
                        if (0xdc00..0xe000).contains(&low) {
                            u = 0x10000 + ((u - 0xd800) << 10) + (low - 0xdc00);
                        } else {
                            self.at = back;
                        }
                    }
                    char::from_u32(u).unwrap_or('\u{fffd}')
                }
                _ => {
                    self.at -= 1;
                    return None;
                }
            });
        }
    }
}
