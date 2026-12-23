//! Values as bytes, and back: what structured cloning copies, in a form that
//! outlives the page (IndexedDB's values), and IndexedDB's keys as bytes that
//! sort the way the keys do.

use crate::interp::*;
use crate::typed::{View, ELEMS};
use std::collections::HashMap;
use std::rc::Rc;

/// The version of the format below; a first byte that isn't it can't be read.
const FORMAT: u8 = 1;

/// `v` as bytes. It should be a structured clone already, so nothing in it
/// refuses. Objects the web engine makes serializable have a hidden `\0save`
/// giving an array to keep for them (its `__revive` makes them again).
pub fn save(i: &mut Interp, v: &Value) -> Res<Vec<u8>> {
    let mut w = Writer { out: vec![FORMAT], seen: HashMap::new() };
    w.value(i, v)?;
    Ok(w.out)
}

struct Writer {
    out: Vec<u8>,
    /// Objects written, by address: their numbers (and the objects, so no other takes their place).
    seen: HashMap<usize, (u32, Obj)>,
}

impl Writer {
    fn n(&mut self, mut n: usize) {
        while n >= 0x80 {
            self.out.push(n as u8 | 0x80);
            n >>= 7;
        }
        self.out.push(n as u8);
    }
    fn text(&mut self, s: &str) {
        self.n(s.len());
        self.out.extend_from_slice(s.as_bytes());
    }
    fn num(&mut self, x: f64) {
        self.out.extend_from_slice(&x.to_bits().to_le_bytes());
    }

    fn value(&mut self, i: &mut Interp, v: &Value) -> Res<()> {
        let o = match v {
            Value::Undefined => return Ok(self.out.push(b'u')),
            Value::Null => return Ok(self.out.push(b'n')),
            Value::Bool(b) => return Ok(self.out.push(if *b { b't' } else { b'f' })),
            Value::Num(x) if x.fract() == 0.0 && x.abs() < 1e9 && (*x != 0.0 || x.is_sign_positive()) => {
                self.out.push(b'i');
                let z = *x as i64;
                self.n(((z << 1) ^ (z >> 63)) as usize);
                return Ok(());
            }
            Value::Num(x) => {
                self.out.push(b'N');
                self.num(*x);
                return Ok(());
            }
            Value::Str(s) => {
                self.out.push(b'S');
                self.text(s);
                return Ok(());
            }
            Value::BigInt(b) => {
                self.out.push(b'I');
                self.text(&b.to_string_radix(10));
                return Ok(());
            }
            Value::Obj(o) => o.clone(),
        };
        let at = Rc::as_ptr(&o) as usize;
        if let Some(&(n, _)) = self.seen.get(&at) {
            self.out.push(b'r');
            self.n(n as usize);
            return Ok(());
        }
        self.seen.insert(at, (self.seen.len() as u32, o.clone()));
        if matches!(o.borrow().kind, Kind::Plain) {
            let saver = i.get(v, "\0save")?;
            if Interp::is_callable(&saver) {
                let list = i.call(&saver, v.clone(), vec![])?;
                self.out.push(b'H');
                return self.value(i, &list);
            }
        }
        enum Part {
            Array(Vec<Value>),
            Plain,
            Map(Vec<(Value, Value)>),
            Set(Vec<Value>),
            Boxed(Value),
            Error,
            View(View),
            Done,
        }
        let part = match &o.borrow().kind {
            Kind::Array(a) => Part::Array(a.clone()),
            Kind::Plain => Part::Plain,
            Kind::Error => Part::Error,
            Kind::Map(t) => Part::Map(t.iter().cloned().collect()),
            Kind::Set(t) => Part::Set(t.keys().cloned().collect()),
            Kind::Boxed(p) => Part::Boxed(p.clone()),
            Kind::Date(t) => {
                self.out.push(b'D');
                self.num(*t);
                Part::Done
            }
            Kind::RegExp(_, sf) => {
                self.out.push(b'R');
                self.text(&sf.0);
                self.text(&sf.1);
                Part::Done
            }
            Kind::Buffer(b) => {
                self.out.push(b'b');
                self.n(b.len());
                self.out.extend_from_slice(b);
                Part::Done
            }
            Kind::Typed(view) => Part::View(view.clone()),
            _ => return Err(i.error("DataCloneError", "The object could not be cloned.")),
        };
        match part {
            Part::Done => {}
            Part::Array(a) => {
                self.out.push(b'A');
                self.n(a.len());
                for x in &a {
                    self.value(i, x)?;
                }
                let more: Vec<_> = i.enumerable_keys_of(v)?.into_iter().filter(|k| k.parse::<usize>().is_err()).collect();
                self.fields(i, v, &more)?;
            }
            Part::Plain => {
                self.out.push(b'O');
                let keys: Vec<_> = i.enumerable_keys_of(v)?.into_iter().collect();
                self.fields(i, v, &keys)?;
            }
            Part::Map(m) => {
                self.out.push(b'M');
                self.n(m.len());
                for (k, x) in &m {
                    self.value(i, k)?;
                    self.value(i, x)?;
                }
            }
            Part::Set(s) => {
                self.out.push(b'E');
                self.n(s.len());
                for x in &s {
                    self.value(i, x)?;
                }
            }
            Part::Boxed(p) => {
                self.out.push(b'B');
                self.value(i, &p)?;
            }
            Part::Error => {
                self.out.push(b'X');
                for k in ["name", "message", "stack"] {
                    let x = i.get(v, k)?;
                    let x = i.to_str(&x)?;
                    self.text(&x);
                }
            }
            Part::View(t) => {
                self.out.push(b'T');
                self.out.push(if t.data_view { 255 } else { ELEMS.iter().position(|e| e.1 == t.elem).unwrap_or(1) as u8 });
                self.n(t.offset);
                self.n(t.len);
                self.value(i, &Value::Obj(t.buffer.clone()))?;
            }
        }
        Ok(())
    }

    fn fields<K: AsRef<str>>(&mut self, i: &mut Interp, v: &Value, keys: &[K]) -> Res<()> {
        self.n(keys.len());
        for k in keys {
            self.text(k.as_ref());
            let x = i.get(v, k.as_ref())?;
            self.value(i, &x)?;
        }
        Ok(())
    }
}

/// The value [`save`] wrote.
pub fn load(i: &mut Interp, bytes: &[u8]) -> Res<Value> {
    let mut r = Reader { b: bytes, seen: Vec::new() };
    let v = match r.take(1) {
        Some([FORMAT]) => r.value(i)?,
        _ => None,
    };
    v.ok_or_else(|| i.error("DataError", "The stored value can't be read."))
}

struct Reader<'a> {
    b: &'a [u8],
    seen: Vec<Value>,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.b.split_at_checked(n)?;
        self.b = b;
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
    fn text(&mut self) -> Option<&'a str> {
        let n = self.n()?;
        std::str::from_utf8(self.take(n)?).ok()
    }
    fn num(&mut self) -> Option<f64> {
        Some(f64::from_bits(u64::from_le_bytes(self.take(8)?.try_into().ok()?)))
    }

    /// None if the bytes don't make sense.
    fn value(&mut self, i: &mut Interp) -> Res<Option<Value>> {
        macro_rules! some {
            ($e:expr) => {
                match $e {
                    Some(v) => v,
                    None => return Ok(None),
                }
            };
        }
        let tag = some!(self.take(1))[0];
        match tag {
            b'u' => return Ok(Some(Value::Undefined)),
            b'n' => return Ok(Some(Value::Null)),
            b't' | b'f' => return Ok(Some(Value::Bool(tag == b't'))),
            b'i' => {
                let z = some!(self.n()) as i64;
                return Ok(Some(Value::Num(((z >> 1) ^ -(z & 1)) as f64)));
            }
            b'N' => return Ok(self.num().map(Value::Num)),
            b'S' => return Ok(self.text().map(|s| Value::Str(s.into()))),
            b'I' => return Ok(self.text().and_then(crate::bigint::BigInt::parse).map(|b| Value::BigInt(Rc::new(b)))),
            b'r' => {
                let n = some!(self.n());
                return Ok(self.seen.get(n).cloned());
            }
            _ => {}
        }
        // Its number, before those of what's in it.
        let me = self.seen.len();
        self.seen.push(Value::Undefined);
        let made = match tag {
            b'D' => i.obj(Kind::Date(some!(self.num()))),
            b'R' => {
                let (src, flags) = (some!(self.text()), some!(self.text()));
                let ctor = i.get(&Value::Obj(i.global_obj.clone()), "RegExp")?;
                i.construct(&ctor, vec![Value::Str(src.into()), Value::Str(flags.into())])?
            }
            b'b' => {
                let n = some!(self.n());
                crate::typed::new_buffer(i, some!(self.take(n)).to_vec())
            }
            b'B' => {
                let p = some!(self.value(i)?);
                i.obj(Kind::Boxed(p))
            }
            b'X' => {
                let (name, message, stack) = (some!(self.text()), some!(self.text()), some!(self.text()));
                let ctor = i.realms[0].0.borrow().get_own(name).cloned();
                let e = i.obj(Kind::Error);
                if let (Value::Obj(o), Some(Slot::Data(c))) = (&e, ctor) {
                    if let Value::Obj(p) = i.get(&c, "prototype")? {
                        o.borrow_mut().set_proto(Some(p));
                    }
                }
                i.set(&e, "message", Value::Str(message.into()))?;
                i.set(&e, "stack", Value::Str(stack.into()))?;
                e
            }
            b'T' => {
                let kind = some!(self.take(1))[0];
                let (offset, len) = (some!(self.n()), some!(self.n()));
                let Value::Obj(buffer) = some!(self.value(i)?) else { return Ok(None) };
                let name = if kind == 255 { "DataView" } else { some!(ELEMS.get(kind as usize)).0 };
                let ctor = i.get(&Value::Obj(i.global_obj.clone()), name)?;
                i.construct(&ctor, vec![Value::Obj(buffer), Value::Num(offset as f64), Value::Num(len as f64)])?
            }
            b'H' => {
                let list = some!(self.value(i)?);
                let f = i.get(&Value::Obj(i.global_obj.clone()), "__revive")?;
                i.call(&f, Value::Undefined, vec![list])?
            }
            b'A' | b'O' => {
                let c = if tag == b'A' { i.array(Vec::new()) } else { i.obj(Kind::Plain) };
                self.seen[me] = c.clone();
                if tag == b'A' {
                    for _ in 0..some!(self.n()) {
                        let x = some!(self.value(i)?);
                        if let Value::Obj(o) = &c {
                            if let Kind::Array(a) = &mut o.borrow_mut().kind {
                                a.push(x);
                            }
                        }
                    }
                }
                for _ in 0..some!(self.n()) {
                    let k = some!(self.text());
                    let x = some!(self.value(i)?);
                    if let Value::Obj(o) = &c {
                        o.borrow_mut().set_own(k, x);
                    }
                }
                return Ok(Some(c));
            }
            b'M' | b'E' => {
                let c = i.obj(if tag == b'M' { Kind::Map(Default::default()) } else { Kind::Set(Default::default()) });
                self.seen[me] = c.clone();
                for _ in 0..some!(self.n()) {
                    let k = some!(self.value(i)?);
                    let x = if tag == b'M' { some!(self.value(i)?) } else { k.clone() };
                    if let Value::Obj(o) = &c {
                        if let Kind::Map(t) | Kind::Set(t) = &mut o.borrow_mut().kind {
                            t.set(k, x);
                        }
                    }
                }
                return Ok(Some(c));
            }
            _ => return Ok(None),
        };
        self.seen[me] = made.clone();
        Ok(Some(made))
    }
}

// ------------------------------------------------------------------ keys

// The order of IndexedDB's keys: numbers, dates, strings, binary, arrays. (0 ends an array.)
const NUMBER: u8 = 0x10;
const DATE: u8 = 0x20;
const STRING: u8 = 0x30;
const BINARY: u8 = 0x40;
const ARRAY: u8 = 0x50;

/// An IndexedDB key as bytes that sort as the keys do; None if `v` can't be one.
pub fn key(i: &mut Interp, v: &Value) -> Res<Option<Vec<u8>>> {
    let mut out = Vec::new();
    Ok(put_key(i, v, &mut out, &mut Vec::new())?.then_some(out))
}

fn put_key(i: &mut Interp, v: &Value, out: &mut Vec<u8>, inside: &mut Vec<Obj>) -> Res<bool> {
    // Bytes that end with two zeros; a zero inside is followed by 0xff.
    fn escaped(out: &mut Vec<u8>, bytes: &[u8]) {
        for &b in bytes {
            out.push(b);
            if b == 0 {
                out.push(0xff);
            }
        }
        out.extend_from_slice(&[0, 0]);
    }
    fn number(out: &mut Vec<u8>, x: f64) {
        // (-0 is 0.) Negatives sort backwards by their bits, below the positives.
        let bits = (x + 0.0).to_bits();
        let bits = if bits >> 63 == 1 { !bits } else { bits | 1 << 63 };
        out.extend_from_slice(&bits.to_be_bytes());
    }
    match v {
        Value::Num(x) if !x.is_nan() => {
            out.push(NUMBER);
            number(out, *x);
        }
        Value::Str(s) if !s.starts_with("\0@") => {
            out.push(STRING);
            escaped(out, s.as_bytes());
        }
        Value::Obj(o) => {
            if let Kind::Date(t) = o.borrow().kind {
                if t.is_nan() {
                    return Ok(false);
                }
                out.push(DATE);
                number(out, t);
                return Ok(true);
            }
            if let Some(b) = crate::typed::bytes_of(v) {
                out.push(BINARY);
                escaped(out, &b);
                return Ok(true);
            }
            let array = o.borrow().is_array();
            if !array || inside.len() > 1000 || inside.iter().any(|x| Rc::ptr_eq(x, o)) {
                return Ok(false);
            }
            inside.push(o.clone());
            out.push(ARRAY);
            let len = i.get(v, "length")?;
            for k in 0..i.to_number(&len)? as usize {
                let x = i.get(v, &k.to_string())?;
                if !put_key(i, &x, out, inside)? {
                    return Ok(false);
                }
            }
            out.push(0);
            inside.pop();
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// The key [`key`] made bytes of.
pub fn read_key(i: &mut Interp, bytes: &[u8]) -> Value {
    let mut at = 0;
    get_key(i, bytes, &mut at).unwrap_or(Value::Undefined)
}

fn get_key(i: &mut Interp, b: &[u8], at: &mut usize) -> Option<Value> {
    let tag = *b.get(*at)?;
    *at += 1;
    match tag {
        NUMBER | DATE => {
            let bits = u64::from_be_bytes(b.get(*at..*at + 8)?.try_into().ok()?);
            *at += 8;
            let x = f64::from_bits(if bits >> 63 == 1 { bits & !(1 << 63) } else { !bits });
            Some(if tag == DATE { i.obj(Kind::Date(x)) } else { Value::Num(x) })
        }
        STRING | BINARY => {
            let mut out = Vec::new();
            loop {
                let c = *b.get(*at)?;
                *at += 1;
                if c == 0 {
                    let next = *b.get(*at)?;
                    *at += 1;
                    if next == 0 {
                        break;
                    }
                }
                out.push(c);
            }
            Some(if tag == STRING { Value::Str(String::from_utf8(out).ok()?.as_str().into()) } else { crate::typed::new_buffer(i, out) })
        }
        ARRAY => {
            let mut items = Vec::new();
            while *b.get(*at)? != 0 {
                items.push(get_key(i, b, at)?);
            }
            *at += 1;
            Some(i.array(items))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_and_keys_survive() {
        let mut i = Interp::new();
        let src = "const o = { a: [1, -2, 0.5, -0, 1e300, , 'é'], d: new Date(5), r: /x\\/y/gi, m: new Map([[{ k: 1 }, new Set([1, 'b'])]]), big: 12345678901234567890n, u: undefined, n: null, t: true,
             b: new Uint16Array([1, 65535]), e: new RangeError('oops'), s: new String('box') }; o.self = o; o.a.extra = 1; o.v = new DataView(o.b.buffer, 2, 2); o";
        i.run(&format!("globalThis.v = (() => {{ {}; return o }})()", src.trim_end_matches("; o"))).unwrap();
        let g = Value::Obj(i.global_obj.clone());
        let v = i.get(&g, "v").unwrap();
        let bytes = save(&mut i, &v).unwrap();
        let w = load(&mut i, &bytes).unwrap();
        i.set(&g, "w", w).unwrap();
        i.run("globalThis.t = [w.a.join(), Object.is(w.a[3], -0), w.a.extra, w.d.getTime(), String(w.r), [...w.m][0][0].k, [...[...w.m][0][1]].join(), w.big === 12345678901234567890n, 'u' in w, w.n, w.t, w.b.join(), w.b.constructor.name,
               w.e instanceof RangeError, w.e.message, w.s + '', typeof w.s, w.self === w, w.v.getUint8(0), w.v.buffer === w.b.buffer].join(' ')")
            .unwrap();
        let t = i.get(&g, "t").unwrap();
        assert_eq!(&*i.to_str(&t).unwrap(), "1,-2,0.5,0,1e+300,,é true 1 5 /x\\/y/gi 1 1,b true true  true 1,65535 Uint16Array true oops box object true 255 true");
        assert!(load(&mut i, &bytes[..bytes.len() / 2]).is_err());
        // Keys sort as the specification says, and read back the same.
        i.run("globalThis.k = [-Infinity, -2, -0.5, 0, 0.5, 3, Infinity, new Date(-1), new Date(9), '', '\\0', 'a', 'a\\0', 'ab', 'b', new Uint8Array([]), new Uint8Array([0]), new Uint8Array([0, 0]), new Uint8Array([1]), [], [1], [1, 2], ['a'], [[]]]").unwrap();
        let ks = i.get(&g, "k").unwrap();
        let mut last = Vec::new();
        for n in 0..24 {
            let k = i.get(&ks, &n.to_string()).unwrap();
            let b = key(&mut i, &k).unwrap().unwrap();
            assert!(b > last, "{n}");
            let back = read_key(&mut i, &b);
            assert_eq!(key(&mut i, &back).unwrap().unwrap(), b);
            last = b;
        }
        i.run("globalThis.bad = [NaN, undefined, null, true, {}, [1, {}], new Date(NaN), () => 1]; bad.push([bad])").unwrap();
        let bad = i.get(&g, "bad").unwrap();
        for n in 0..9 {
            let k = i.get(&bad, &n.to_string()).unwrap();
            assert_eq!(key(&mut i, &k).unwrap(), None, "{n}");
        }
    }
}
