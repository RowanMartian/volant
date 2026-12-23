//! CSS math functions (`calc()`, `min()`, `clamp()`, `round()`, `mod()`, `sin()`, `pow()`,
//! `abs()`…): parsed, type-checked (CSS Values 4 §10.8) and simplified, for
//! specified values (relative units kept) and computed ones (worked out in px).

use std::f64::consts::PI;

/// The base types a value's type has a power of.
const LEN: usize = 0;
const ANGLE: usize = 1;
const TIME: usize = 2;
const FREQ: usize = 3;
const RES: usize = 4;
const FLEX: usize = 5;
const PCT: usize = 6;

/// A type: the power of each base type (all zero: a plain number).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct Ty([i8; 7]);

impl Ty {
    fn base(b: usize) -> Ty {
        let mut t = [0; 7];
        t[b] = 1;
        Ty(t)
    }
    fn number(self) -> bool {
        self.0 == [0; 7]
    }
    fn times(self, o: Ty) -> Ty {
        let mut t = self;
        for i in 0..7 {
            t.0[i] += o.0[i];
        }
        t
    }
    fn over(self, o: Ty) -> Ty {
        let mut t = self;
        for i in 0..7 {
            t.0[i] -= o.0[i];
        }
        t
    }
}

/// What lengths relative to the font or viewport come to, for computed values.
#[derive(Clone, Copy, Debug)]
pub struct Rel {
    pub em: f64,
    pub rem: f64,
    pub vw: f64,
    pub vh: f64,
}

/// A unit: its base type, its canonical unit, and how many of those one is (`None` for
/// lengths relative to the font or viewport, kept as they are until computed).
fn unit(u: &str) -> Option<(usize, &'static str, Option<f64>)> {
    Some(match u {
        "px" => (LEN, "px", Some(1.0)),
        "cm" => (LEN, "px", Some(96.0 / 2.54)),
        "mm" => (LEN, "px", Some(96.0 / 25.4)),
        "q" => (LEN, "px", Some(96.0 / 101.6)),
        "in" => (LEN, "px", Some(96.0)),
        "pt" => (LEN, "px", Some(96.0 / 72.0)),
        "pc" => (LEN, "px", Some(16.0)),
        "em" | "rem" | "ex" | "rex" | "ch" | "rch" | "cap" | "rcap" | "ic" | "ric" | "lh" | "rlh" | "vw" | "vh" | "vi" | "vb" | "vmin" | "vmax" | "svw" | "svh" | "lvw" | "lvh" | "dvw"
        | "dvh" | "svi" | "svb" | "lvi" | "lvb" | "dvi" | "dvb" | "svmin" | "svmax" | "lvmin" | "lvmax" | "dvmin" | "dvmax" | "cqw" | "cqh" | "cqi" | "cqb" | "cqmin" | "cqmax" => (LEN, "", None),
        "deg" => (ANGLE, "deg", Some(1.0)),
        "grad" => (ANGLE, "deg", Some(0.9)),
        "rad" => (ANGLE, "deg", Some(180.0 / PI)),
        "turn" => (ANGLE, "deg", Some(360.0)),
        "s" => (TIME, "s", Some(1.0)),
        "ms" => (TIME, "s", Some(0.001)),
        "hz" => (FREQ, "hz", Some(1.0)),
        "khz" => (FREQ, "hz", Some(1000.0)),
        "dppx" | "x" => (RES, "dppx", Some(1.0)),
        "dpi" => (RES, "dppx", Some(1.0 / 96.0)),
        "dpcm" => (RES, "dppx", Some(2.54 / 96.0)),
        "fr" => (FLEX, "fr", Some(1.0)),
        _ => return None,
    })
}

/// A relative length in px.
fn relative(u: &str, r: &Rel) -> f64 {
    let (vw, vh) = (r.vw / 100.0, r.vh / 100.0);
    match u {
        "em" | "ic" | "lh" => r.em * if u == "lh" { 1.2 } else { 1.0 },
        "rem" | "ric" | "rlh" => r.rem * if u == "rlh" { 1.2 } else { 1.0 },
        "ch" => r.em * crate::style::font_unit_ems().0 as f64,
        "ex" | "cap" => r.em * crate::style::font_unit_ems().1 as f64,
        "rex" | "rch" | "rcap" => r.rem * 0.5,
        u if u.ends_with('w') || u.ends_with('i') => vw,
        u if u.ends_with('h') || u.ends_with('b') => vh,
        u if u.ends_with("min") => vw.min(vh),
        _ => vw.max(vh),
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    /// A number, with its unit ("" or "%" or a name), lowercased.
    Num(f64, String),
    Ident(String),
    Func(String),
    Open,
    Close,
    Comma,
    Delim(char),
    Space,
}

fn tokens(s: &str) -> Option<Vec<Tok>> {
    let c: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let digit = |k: usize| c.get(k).is_some_and(|c| c.is_ascii_digit());
    let name_start = |k: usize| c.get(k).is_some_and(|c| c.is_ascii_alphabetic() || *c == '_' || !c.is_ascii());
    let name_char = |k: usize| c.get(k).is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || !c.is_ascii());
    while i < c.len() {
        let ch = c[i];
        // A comment: like a space.
        if ch == '/' && c.get(i + 1) == Some(&'*') {
            i += 2;
            while i < c.len() && !(c[i] == '*' && c.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i = (i + 2).min(c.len());
            if out.last() != Some(&Tok::Space) {
                out.push(Tok::Space);
            }
            continue;
        }
        if ch.is_whitespace() {
            while i < c.len() && c[i].is_whitespace() {
                i += 1;
            }
            out.push(Tok::Space);
            continue;
        }
        let starts_number = digit(i) || (ch == '.' && digit(i + 1)) || (matches!(ch, '+' | '-') && (digit(i + 1) || (c.get(i + 1) == Some(&'.') && digit(i + 2))));
        if starts_number {
            let start = i;
            if matches!(ch, '+' | '-') {
                i += 1;
            }
            while digit(i) {
                i += 1;
            }
            if c.get(i) == Some(&'.') && digit(i + 1) {
                i += 1;
                while digit(i) {
                    i += 1;
                }
            }
            if matches!(c.get(i), Some('e' | 'E')) && (digit(i + 1) || (matches!(c.get(i + 1), Some('+' | '-')) && digit(i + 2))) {
                i += 2;
                while digit(i) {
                    i += 1;
                }
            }
            let n: f64 = c[start..i].iter().collect::<String>().parse().ok()?;
            let mut u = String::new();
            if c.get(i) == Some(&'%') {
                u.push('%');
                i += 1;
            } else if name_start(i) || (c.get(i) == Some(&'-') && name_start(i + 1)) {
                while name_char(i) {
                    u.push(c[i].to_ascii_lowercase());
                    i += 1;
                }
            }
            out.push(Tok::Num(n, u));
            continue;
        }
        if name_start(i) || (ch == '-' && (name_start(i + 1) || c.get(i + 1) == Some(&'-'))) {
            let mut n = String::new();
            while name_char(i) {
                n.push(c[i].to_ascii_lowercase());
                i += 1;
            }
            if c.get(i) == Some(&'(') {
                i += 1;
                out.push(Tok::Func(n));
            } else {
                out.push(Tok::Ident(n));
            }
            continue;
        }
        out.push(match ch {
            '(' => Tok::Open,
            ')' => Tok::Close,
            ',' => Tok::Comma,
            '+' | '-' | '*' | '/' => Tok::Delim(ch),
            _ => return None,
        });
        i += 1;
    }
    Some(out)
}

/// The math functions.
const FUNCS: &[&str] = &[
    "calc", "-webkit-calc", "min", "max", "clamp", "round", "mod", "rem", "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "pow", "sqrt", "hypot", "log", "exp", "abs", "sign",
];

/// A worked-out value: a sum of amounts of units ("" for a plain number; canonical units,
/// percentages, and relative lengths not yet worked out), or one it can't work out further
/// (as written, tidied).
#[derive(Clone, Debug)]
enum Val {
    Sum(Vec<(f64, String)>),
    Raw(String),
}

impl Val {
    /// The single amount and unit, if that's all it is.
    fn single(&self) -> Option<(f64, &str)> {
        match self {
            Val::Sum(t) if t.len() == 1 => Some((t[0].0, t[0].1.as_str())),
            _ => None,
        }
    }
    fn text(&self) -> String {
        match self {
            Val::Raw(r) => r.clone(),
            Val::Sum(t) => sum_text(t),
        }
    }
    /// As an argument of a function (sums in brackets aren't needed: commas separate).
    fn arg(&self) -> String {
        self.text()
    }
    /// As an operand of `*` or `/`.
    fn factor(&self) -> String {
        match self {
            Val::Sum(t) if t.len() > 1 => format!("({})", sum_text(t)),
            Val::Raw(r) if r.contains(" + ") || r.contains(" - ") => format!("({r})"),
            v => v.text(),
        }
    }
}

/// A number as CSS writes it.
pub fn fmt(v: f64) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "infinity".into() } else { "-infinity".into() };
    }
    let r = (v * 1e6).round() / 1e6;
    if r == 0.0 {
        return "0".into();
    }
    if r.abs() >= 1e21 || (r == r.trunc() && r.abs() < 1e15) {
        if r.abs() < 1e15 {
            return format!("{}", r as i64);
        }
        return format!("{r:e}");
    }
    let s = format!("{r:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// One amount of a unit, as written in a sum.
fn term_text(v: f64, u: &str) -> String {
    if !v.is_finite() && !u.is_empty() {
        return format!("{} * 1{}", fmt(v), u);
    }
    format!("{}{}", fmt(v), u)
}

/// A sum, in the canonical order (numbers, percentages, then units alphabetically).
fn sum_text(t: &[(f64, String)]) -> String {
    let mut t: Vec<&(f64, String)> = t.iter().collect();
    let rank = |u: &str| match u {
        "" => 0,
        "%" => 1,
        _ => 2,
    };
    t.sort_by(|a, b| rank(&a.1).cmp(&rank(&b.1)).then(a.1.cmp(&b.1)));
    let mut out = String::new();
    for (k, (v, u)) in t.iter().enumerate() {
        if k == 0 {
            out.push_str(&term_text(*v, u));
        } else if *v < 0.0 || (*v == 0.0 && v.is_sign_negative()) {
            out.push_str(" - ");
            out.push_str(&term_text(-*v, u));
        } else {
            out.push_str(" + ");
            out.push_str(&term_text(*v, u));
        }
    }
    out
}

struct Parser<'a> {
    t: &'a [Tok],
    i: usize,
    /// What percentages are (their type): length, for properties that measure them against one.
    pct: Ty,
    rel: Option<Rel>,
}

impl Parser<'_> {
    fn space(&mut self) {
        while self.t.get(self.i) == Some(&Tok::Space) {
            self.i += 1;
        }
    }
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }

    /// A sum: products with ` + ` and ` - ` (spaces required) between.
    fn sum(&mut self) -> Option<(Ty, Val)> {
        self.space();
        let (ty, mut v) = self.product()?;
        loop {
            let at = self.i;
            let spaced = self.peek() == Some(&Tok::Space);
            self.space();
            let op = match self.peek() {
                Some(Tok::Delim(c @ ('+' | '-'))) if spaced => *c,
                _ => {
                    self.i = at;
                    return Some((ty, v));
                }
            };
            self.i += 1;
            if self.peek() != Some(&Tok::Space) {
                return None;
            }
            self.space();
            let (t2, r) = self.product()?;
            if t2 != ty {
                return None;
            }
            v = add(v, r, op == '-');
        }
    }

    fn product(&mut self) -> Option<(Ty, Val)> {
        let (mut ty, mut v) = self.value()?;
        loop {
            let at = self.i;
            self.space();
            let op = match self.peek() {
                Some(Tok::Delim(c @ ('*' | '/'))) => *c,
                _ => {
                    self.i = at;
                    return Some((ty, v));
                }
            };
            self.i += 1;
            self.space();
            let (t2, r) = self.value()?;
            if op == '*' {
                ty = ty.times(t2);
                v = mul(v, r);
            } else {
                ty = ty.over(t2);
                v = div(v, r);
            }
        }
    }

    fn value(&mut self) -> Option<(Ty, Val)> {
        let tok = self.peek()?.clone();
        self.i += 1;
        match tok {
            Tok::Num(n, u) => {
                if u.is_empty() {
                    return Some((Ty::default(), Val::Sum(vec![(n, String::new())])));
                }
                if u == "%" {
                    return Some((self.pct, Val::Sum(vec![(n, "%".into())])));
                }
                let (b, canon, k) = unit(&u)?;
                Some((
                    Ty::base(b),
                    Val::Sum(vec![match (k, self.rel) {
                        (Some(k), _) => (n * k, canon.to_string()),
                        (None, Some(r)) => (n * relative(&u, &r), "px".to_string()),
                        (None, None) => (n, u),
                    }]),
                ))
            }
            Tok::Ident(id) => {
                let n = match id.as_str() {
                    "e" => std::f64::consts::E,
                    "pi" => PI,
                    "infinity" => f64::INFINITY,
                    "-infinity" => f64::NEG_INFINITY,
                    "nan" => f64::NAN,
                    _ => return None,
                };
                Some((Ty::default(), Val::Sum(vec![(n, String::new())])))
            }
            Tok::Open => {
                let v = self.sum()?;
                self.space();
                (self.peek() == Some(&Tok::Close)).then(|| self.i += 1)?;
                Some(v)
            }
            Tok::Func(f) if FUNCS.contains(&f.as_str()) => self.func(&f),
            // An element's place among its siblings: a number, worked out with the tree.
            Tok::Func(f) if f == "sibling-index" || f == "sibling-count" => {
                self.space();
                (self.peek() == Some(&Tok::Close)).then(|| self.i += 1)?;
                Some((Ty::default(), Val::Raw(format!("{f}()"))))
            }
            _ => None,
        }
    }

    /// A math function's arguments (after its name) and its value.
    fn func(&mut self, f: &str) -> Option<(Ty, Val)> {
        let mut strategy = None;
        if f == "round" {
            let at = self.i;
            self.space();
            if let Some(Tok::Ident(s)) = self.peek() {
                if matches!(s.as_str(), "nearest" | "up" | "down" | "to-zero") {
                    strategy = Some(s.clone());
                    self.i += 1;
                    self.space();
                    (self.peek() == Some(&Tok::Comma)).then(|| self.i += 1)?;
                } else {
                    self.i = at;
                }
            } else {
                self.i = at;
            }
        }
        let mut args: Vec<Option<(Ty, Val)>> = Vec::new();
        loop {
            self.space();
            // (`none` in clamp.)
            if f == "clamp" && matches!(self.peek(), Some(Tok::Ident(n)) if n == "none") {
                self.i += 1;
                args.push(None);
            } else {
                args.push(Some(self.sum()?));
            }
            self.space();
            match self.peek()? {
                Tok::Comma => self.i += 1,
                Tok::Close => {
                    self.i += 1;
                    break;
                }
                _ => return None,
            }
        }
        let n = args.len();
        let all: Option<Vec<(Ty, Val)>> = args.iter().cloned().collect();
        // Every argument of one type: that type.
        let same = |a: &[(Ty, Val)]| -> Option<Ty> { a.iter().all(|x| x.0 == a[0].0).then_some(a[0].0) };
        let raw = |args: &[Option<(Ty, Val)>]| {
            let mut parts: Vec<String> = args.iter().map(|a| a.as_ref().map(|a| a.1.arg()).unwrap_or_else(|| "none".into())).collect();
            if let Some(s) = &strategy {
                if s != "nearest" {
                    parts.insert(0, s.clone());
                }
            }
            Val::Raw(format!("{}({})", f, parts.join(", ")))
        };
        let numbers = |a: &[(Ty, Val)]| -> Option<Vec<f64>> { a.iter().map(|x| x.1.single().filter(|s| s.1.is_empty()).map(|s| s.0)).collect() };
        // All single amounts of one unit: the amounts and the unit. (Not percentages of
        // something not known yet: 10% may be more or less than 5px, or below 0.)
        let pct_known = self.pct == Ty::base(PCT);
        let alike = |a: &[(Ty, Val)]| -> Option<(Vec<f64>, String)> {
            let first = a[0].1.single()?.1.to_string();
            if first == "%" && !pct_known {
                return None;
            }
            let vals: Option<Vec<f64>> = a.iter().map(|x| x.1.single().filter(|s| s.1 == first).map(|s| s.0)).collect();
            Some((vals?, first))
        };
        let num = |v: f64| Val::Sum(vec![(v, String::new())]);
        match f {
            "calc" | "-webkit-calc" => {
                if n != 1 {
                    return None;
                }
                all?.pop()
            }
            "min" | "max" | "hypot" => {
                let a = all?;
                let ty = same(&a)?;
                let v = match alike(&a) {
                    Some((vals, u)) => {
                        let r = match f {
                            "min" => vals.iter().copied().reduce(css_min).unwrap_or(f64::NAN),
                            "max" => vals.iter().copied().reduce(css_max).unwrap_or(f64::NAN),
                            _ => vals.iter().map(|v| v * v).sum::<f64>().sqrt(),
                        };
                        Val::Sum(vec![(r, u)])
                    }
                    None if a.len() == 1 && f != "hypot" => a[0].1.clone(),
                    None => raw(&args),
                };
                Some((ty, v))
            }
            "clamp" => {
                if n != 3 || args[1].is_none() {
                    return None;
                }
                let present: Vec<(Ty, Val)> = args.iter().flatten().cloned().collect();
                let ty = same(&present)?;
                let v = match alike(&present) {
                    Some((vals, u)) => {
                        let mut k = 0;
                        let mut next = |a: &Option<(Ty, Val)>| {
                            a.as_ref().map(|_| {
                                k += 1;
                                vals[k - 1]
                            })
                        };
                        let (lo, mid, hi) = (next(&args[0]), next(&args[1]).unwrap_or(f64::NAN), next(&args[2]));
                        let mut r = mid;
                        if let Some(hi) = hi {
                            r = css_min(r, hi);
                        }
                        if let Some(lo) = lo {
                            r = css_max(lo, r);
                        }
                        Val::Sum(vec![(r, u)])
                    }
                    None => raw(&args),
                };
                Some((ty, v))
            }
            "round" => {
                let mut a = all?;
                if n == 1 {
                    if !a[0].0.number() {
                        return None;
                    }
                    a.push((Ty::default(), num(1.0)));
                } else if n != 2 {
                    return None;
                }
                let ty = same(&a)?;
                let v = match alike(&a) {
                    Some((v, u)) => Val::Sum(vec![(round(strategy.as_deref().unwrap_or("nearest"), v[0], v[1]), u)]),
                    None => raw(&args),
                };
                Some((ty, v))
            }
            "mod" | "rem" => {
                let a = all?;
                if n != 2 {
                    return None;
                }
                let ty = same(&a)?;
                let v = match alike(&a) {
                    Some((v, u)) => Val::Sum(vec![(if f == "mod" { css_mod(v[0], v[1]) } else { css_rem(v[0], v[1]) }, u)]),
                    None => raw(&args),
                };
                Some((ty, v))
            }
            "sin" | "cos" | "tan" => {
                let a = all?;
                if n != 1 || !(a[0].0.number() || a[0].0 == Ty::base(ANGLE)) {
                    return None;
                }
                let v = match a[0].1.single() {
                    Some((x, u)) => {
                        let rad = if u == "deg" { x * PI / 180.0 } else { x };
                        num(match f {
                            "sin" => trig_exact(rad, f64::sin),
                            "cos" => trig_exact(rad, f64::cos),
                            _ => tan(rad, if u == "deg" { Some(x) } else { None }),
                        })
                    }
                    None => raw(&args),
                };
                Some((Ty::default(), v))
            }
            "asin" | "acos" | "atan" => {
                let a = all?;
                if n != 1 || !a[0].0.number() {
                    return None;
                }
                let v = match numbers(&a) {
                    Some(x) => Val::Sum(vec![(
                        match f {
                            "asin" => x[0].asin(),
                            "acos" => x[0].acos(),
                            _ => x[0].atan(),
                        } * 180.0
                            / PI,
                        "deg".into(),
                    )]),
                    None => raw(&args),
                };
                Some((Ty::base(ANGLE), v))
            }
            "atan2" => {
                let a = all?;
                if n != 2 {
                    same(&a)?;
                    return None;
                }
                same(&a)?;
                let v = match alike(&a) {
                    Some((v, _)) => Val::Sum(vec![(v[0].atan2(v[1]) * 180.0 / PI, "deg".into())]),
                    None => raw(&args),
                };
                Some((Ty::base(ANGLE), v))
            }
            "pow" | "log" | "sqrt" | "exp" => {
                let a = all?;
                let ok = match f {
                    "pow" => n == 2,
                    "log" => n == 1 || n == 2,
                    _ => n == 1,
                };
                if !ok || !a.iter().all(|x| x.0.number()) {
                    return None;
                }
                let v = match numbers(&a) {
                    Some(x) => num(match f {
                        "pow" => x[0].powf(x[1]),
                        "sqrt" => x[0].sqrt(),
                        "exp" => x[0].exp(),
                        _ if n == 2 => x[0].ln() / x[1].ln(),
                        _ => x[0].ln(),
                    }),
                    None => raw(&args),
                };
                Some((Ty::default(), v))
            }
            "abs" | "sign" => {
                let a = all?;
                if n != 1 {
                    return None;
                }
                let ty = if f == "abs" { a[0].0 } else { Ty::default() };
                let v = match a[0].1.single().filter(|s| s.1 != "%" || pct_known) {
                    Some((x, u)) if f == "abs" => Val::Sum(vec![(x.abs(), u.to_string())]),
                    Some((x, _)) => num(if x.is_nan() || x == 0.0 { x } else { x.signum() }),
                    None => raw(&args),
                };
                Some((ty, v))
            }
            _ => None,
        }
    }
}

/// min() of two, with −0 below +0 and NaN winning.
fn css_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    if a == b {
        return if a.is_sign_negative() { a } else { b };
    }
    a.min(b)
}

fn css_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    if a == b {
        return if a.is_sign_positive() { a } else { b };
    }
    a.max(b)
}

/// sin/cos, exact at multiples of a quarter turn (where floating point drifts).
fn trig_exact(rad: f64, f: fn(f64) -> f64) -> f64 {
    let v = f(rad);
    if (v - v.round()).abs() < 1e-12 {
        // (keeping −0 for sin(−0))
        if v.round() == 0.0 {
            return if rad == 0.0 { rad } else { 0.0 * v.signum() };
        }
        return v.round();
    }
    v
}

/// tan, infinite at odd quarter turns (given in degrees, when they were).
fn tan(rad: f64, deg: Option<f64>) -> f64 {
    if let Some(d) = deg {
        let m = d.rem_euclid(360.0);
        if m == 90.0 {
            return f64::INFINITY;
        }
        if m == 270.0 {
            return f64::NEG_INFINITY;
        }
        if m == 0.0 || m == 180.0 {
            return if d == 0.0 { d } else { 0.0 };
        }
        if m == 45.0 || m == 225.0 {
            return 1.0;
        }
        if m == 135.0 || m == 315.0 {
            return -1.0;
        }
    }
    trig_exact(rad, f64::tan)
}

/// round(): to a multiple of `b`, by `strategy`.
fn round(strategy: &str, a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() || b == 0.0 || (a.is_infinite() && b.is_infinite()) {
        return f64::NAN;
    }
    if a.is_infinite() {
        return a;
    }
    let neg = a < 0.0 || (a == 0.0 && a.is_sign_negative());
    let zero = if neg { -0.0 } else { 0.0 };
    if b.is_infinite() {
        return match strategy {
            "up" if a > 0.0 => f64::INFINITY,
            "down" if a < 0.0 => f64::NEG_INFINITY,
            _ => zero,
        };
    }
    let b = b.abs();
    let lower = (a / b).floor() * b;
    let upper = if lower == a { a } else { lower + b };
    let r = match strategy {
        "up" => upper,
        "down" => lower,
        "to-zero" => {
            if a < 0.0 {
                upper
            } else {
                lower
            }
        }
        _ => {
            if a - lower < upper - a {
                lower
            } else {
                upper
            }
        }
    };
    if r == 0.0 {
        zero
    } else {
        r
    }
}

fn css_mod(a: f64, b: f64) -> f64 {
    if b == 0.0 || a.is_infinite() || a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    if b.is_infinite() {
        let same = (a < 0.0 || (a == 0.0 && a.is_sign_negative())) == (b < 0.0);
        return if same { a } else { f64::NAN };
    }
    let mut r = a % b;
    if r != 0.0 && (r < 0.0) != (b < 0.0) {
        r += b;
    }
    if r == 0.0 {
        if b < 0.0 {
            -0.0
        } else {
            0.0
        }
    } else {
        r
    }
}

fn css_rem(a: f64, b: f64) -> f64 {
    if b == 0.0 || a.is_infinite() || a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    a % b
}

fn add(a: Val, b: Val, minus: bool) -> Val {
    match (a, b) {
        (Val::Sum(mut x), Val::Sum(y)) => {
            for (v, u) in y {
                let v = if minus { -v } else { v };
                match x.iter_mut().find(|t| t.1 == u) {
                    Some(t) => t.0 += v,
                    None => x.push((v, u)),
                }
            }
            Val::Sum(x)
        }
        (a, b) => Val::Raw(format!("{} {} {}", a.text(), if minus { '-' } else { '+' }, if minus { b.factor() } else { b.text() })),
    }
}

fn mul(a: Val, b: Val) -> Val {
    match (a.single().filter(|s| s.1.is_empty()).map(|s| s.0), b.single().filter(|s| s.1.is_empty()).map(|s| s.0)) {
        (Some(k), _) => scale(b, k).unwrap_or_else(|b| Val::Raw(format!("{} * {}", fmt(k), b.factor()))),
        (_, Some(k)) => scale(a, k).unwrap_or_else(|a| Val::Raw(format!("{} * {}", a.factor(), fmt(k)))),
        _ => Val::Raw(format!("{} * {}", a.factor(), b.factor())),
    }
}

fn div(a: Val, b: Val) -> Val {
    if let Some((k, "")) = b.single() {
        return scale(a, 1.0 / k).unwrap_or_else(|a| Val::Raw(format!("{} / {}", a.factor(), fmt(k))));
    }
    // A unit over the same unit: a plain number.
    if let (Some((x, u)), Some((y, w))) = (a.single(), b.single()) {
        if u == w {
            return Val::Sum(vec![(x / y, String::new())]);
        }
    }
    Val::Raw(format!("{} / {}", a.factor(), b.factor()))
}

fn scale(v: Val, k: f64) -> Result<Val, Val> {
    match v {
        Val::Sum(t) => Ok(Val::Sum(t.into_iter().map(|(v, u)| (v * k, u)).collect())),
        r => Err(r),
    }
}

/// What a property takes where a math function stands.
#[derive(Clone, Copy)]
struct Accepts {
    len: bool,
    /// Percentages (measured against a length when `len` is also set).
    pct: bool,
    num: bool,
    int: bool,
    angle: bool,
    time: bool,
    res: bool,
    flex: bool,
    /// Anything consistent (a property it doesn't know the values of).
    any: bool,
}

fn accepts(prop: &str) -> Accepts {
    let mut a = Accepts { len: false, pct: false, num: false, int: false, angle: false, time: false, res: false, flex: false, any: false };
    let mapped = crate::style::logical(prop).and_then(|t| t.first().map(|t| t.0.clone()));
    match mapped.as_deref().unwrap_or(prop) {
        "width" | "height" | "min-width" | "min-height" | "max-width" | "max-height" | "top" | "right" | "bottom" | "left" | "inset" | "text-indent" | "flex-basis" | "gap" | "row-gap" | "letter-spacing" | "word-spacing"
        | "column-gap" | "background-position" | "background-position-x" | "background-position-y" | "background-size" | "vertical-align" | "translate" | "transform-origin"
        | "object-position" | "perspective-origin" | "mask-position" | "mask-size" | "shape-margin" | "scroll-margin" | "scroll-padding" | "border-spacing" => {
            a.len = true;
            a.pct = true;
        }
        p if p.starts_with("margin") || p.starts_with("padding") || p.ends_with("radius") || p.starts_with("inset") => {
            a.len = true;
            a.pct = true;
        }
        "font-size" => {
            a.len = true;
            a.pct = true;
        }
        "line-height" => {
            a.len = true;
            a.pct = true;
            a.num = true;
        }
        "border-width" | "outline-width" | "outline-offset" | "column-width" | "perspective" | "column-rule-width" | "text-underline-offset"
        | "text-decoration-thickness" | "border" | "outline" | "box-shadow" | "text-shadow" => a.len = true,
        p if p.starts_with("border-") && p.ends_with("-width") => a.len = true,
        p if p.starts_with("border-") && !p.ends_with("-color") && !p.ends_with("-style") && !p.contains("image") => a.len = true,
        "opacity" | "fill-opacity" | "stroke-opacity" | "flood-opacity" | "stop-opacity" | "scale" => {
            a.num = true;
            a.pct = true;
        }
        "flex-grow" | "flex-shrink" | "aspect-ratio" | "font-weight" | "font-size-adjust" | "tab-size" | "animation-iteration-count" => a.num = true,
        "z-index" | "order" | "column-count" | "orphans" | "widows" | "counter-increment" | "counter-reset" | "math-depth" => a.int = true,
        "flex" => {
            a.num = true;
            a.len = true;
            a.pct = true;
        }
        "rotate" | "image-orientation" | "hue-rotate" => a.angle = true,
        "font-style" => a.angle = true,
        "transition-delay" | "transition-duration" | "animation-delay" | "animation-duration" => a.time = true,
        "transition" | "animation" => {
            a.time = true;
            a.num = true;
        }
        "image-resolution" => a.res = true,
        p if p.starts_with("grid-template") || p.starts_with("grid-auto") || p == "grid" => {
            a.len = true;
            a.pct = true;
            a.flex = true;
        }
        "font" => {
            a.len = true;
            a.pct = true;
            a.num = true;
        }
        _ => a.any = true,
    }
    a
}

/// Whether a math function's type fits what the property takes.
fn fits(ty: Ty, a: &Accepts) -> bool {
    a.any
        || (ty.number() && (a.num || a.int))
        || (ty == Ty::base(LEN) && a.len)
        || (ty == Ty::base(PCT) && a.pct)
        || (ty == Ty::base(ANGLE) && a.angle)
        || (ty == Ty::base(TIME) && a.time)
        || (ty == Ty::base(RES) && a.res)
        || (ty == Ty::base(FLEX) && a.flex)
}

/// Where the math functions in a value are (outermost ones only), and whether each stands
/// at the top level (not inside another function).
fn spans(t: &[Tok]) -> Vec<(usize, usize, bool)> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut i = 0;
    while i < t.len() {
        match &t[i] {
            Tok::Func(f) if FUNCS.contains(&f.as_str()) => {
                let start = i;
                let mut d = 1;
                i += 1;
                while i < t.len() && d > 0 {
                    match t[i] {
                        Tok::Func(_) | Tok::Open => d += 1,
                        Tok::Close => d -= 1,
                        _ => {}
                    }
                    i += 1;
                }
                out.push((start, i, depth == 0));
                continue;
            }
            Tok::Func(_) | Tok::Open => depth += 1,
            Tok::Close => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    out
}

/// Whether the value has a math function in it.
pub fn has_math(v: &str) -> bool {
    let l = v.to_ascii_lowercase();
    l.contains('(') && FUNCS.iter().any(|f| l.match_indices(&format!("{f}(")).any(|(at, _)| at == 0 || !matches!(l.as_bytes()[at - 1], b'a'..=b'z' | b'-' | b'_' | b'0'..=b'9')))
}

/// Parses one math function (tokens from its name to its close bracket).
fn parse(t: &[Tok], pct: Ty, rel: Option<Rel>) -> Option<(Ty, Val)> {
    let Tok::Func(f) = t.first()? else { return None };
    let mut p = Parser { t, i: 1, pct, rel };
    let v = p.func(f)?;
    (p.i == t.len()).then_some(v)
}

/// The percentage type for a property's math functions.
fn pct_type(a: &Accepts) -> Ty {
    if (a.len && a.pct) || a.any {
        Ty::base(LEN)
    } else {
        Ty::base(PCT)
    }
}

/// Whether the math functions in `prop: value` are well formed and of a type the property takes.
pub fn valid(prop: &str, value: &str) -> bool {
    if !has_math(value) || ["var(", "attr(", "env(", "inherit(", "if("].iter().any(|f| value.contains(f)) || prop.starts_with("--") {
        return true;
    }
    let Some(t) = tokens(value) else { return false };
    let a = accepts(prop);
    spans(&t).into_iter().all(|(s, e, top)| match parse(&t[s..e], if top { pct_type(&a) } else { Ty::base(LEN) }, None) {
        Some((ty, _)) => !top || fits(ty, &a),
        None => false,
    })
}

/// Writes a value back from tokens, with math functions replaced.
fn rewrite(value: &str, prop: &str, each: impl Fn(Ty, Val, bool, &Accepts) -> String, rel: Option<Rel>) -> Option<String> {
    let t = tokens(value)?;
    let a = accepts(prop);
    let found = spans(&t);
    if found.is_empty() {
        return None;
    }
    let mut out = String::new();
    let mut i = 0;
    for (s, e, top) in found {
        out.push_str(&text(&t[i..s]));
        let (ty, v) = parse(&t[s..e], if top { pct_type(&a) } else { Ty::base(LEN) }, rel)?;
        out.push_str(&each(ty, v, top, &a));
        i = e;
    }
    out.push_str(&text(&t[i..]));
    Some(out.trim().to_string())
}

/// Tokens written back out.
fn text(t: &[Tok]) -> String {
    let mut s = String::new();
    for tok in t {
        match tok {
            Tok::Num(n, u) => {
                s.push_str(&fmt(*n));
                s.push_str(u);
            }
            Tok::Ident(i) => s.push_str(i),
            Tok::Func(f) => {
                s.push_str(f);
                s.push('(');
            }
            Tok::Open => s.push('('),
            Tok::Close => s.push(')'),
            Tok::Comma => s.push_str(", "),
            Tok::Delim(c) => s.push(*c),
            Tok::Space => {
                if !s.ends_with(' ') && !s.ends_with('(') {
                    s.push(' ');
                }
            }
        }
    }
    s.replace(" ,", ",").replace(",  ", ", ")
}

/// The specified value, as `element.style` gives it back: math functions simplified
/// as far as they go without layout (`calc(10px + 2em)`, `calc(0.5)`).
pub fn specified(prop: &str, value: &str) -> Option<String> {
    if ["var(", "attr(", "env(", "inherit(", "if("].iter().any(|f| value.contains(f)) || !has_math(value) {
        return None;
    }
    rewrite(
        value,
        prop,
        |_, v, _, _| match v {
            Val::Sum(t) => format!("calc({})", sum_text(&t)),
            Val::Raw(r) if is_call(&r) => r,
            Val::Raw(r) => format!("calc({r})"),
        },
        None,
    )
}

/// Whether text is one function call, start to end.
fn is_call(r: &str) -> bool {
    let Some(open) = r.find('(') else { return false };
    if !r[..open].chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || !r.ends_with(')') {
        return false;
    }
    let mut d = 0;
    for (k, c) in r.char_indices() {
        match c {
            '(' => d += 1,
            ')' => {
                d -= 1;
                if d == 0 {
                    return k == r.len() - 1;
                }
            }
            _ => {}
        }
    }
    false
}

/// The value with its math functions worked out for computing the style: plain values
/// (`12px`, `45deg`, `0.5s`, `3`), `calc(Npx + M%)` where a percentage is left, or (when
/// it can't be worked out) as it was.
pub fn computed(prop: &str, value: &str, rel: Rel) -> Option<String> {
    rewrite(
        value,
        prop,
        |ty, v, top, a| match v {
            Val::Sum(t) if t.len() == 1 => {
                let (mut n, u) = (t[0].0, t[0].1.clone());
                if n.is_nan() {
                    n = 0.0;
                }
                if top && a.int && ty.number() {
                    let r = round("nearest", n, 1.0);
                    return fmt(r.clamp(i32::MIN as f64, i32::MAX as f64));
                }
                // (Infinite lengths and the like: as far as they go.)
                let n = if n.is_infinite() { n.signum() * if u.is_empty() { f32::MAX as f64 } else { 33554428.0 } } else { n };
                let n = if n == 0.0 { 0.0 } else { n };
                format!("{}{}", full(n), u)
            }
            Val::Sum(t) => format!("calc({})", t.iter().map(|(v, u)| format!("{}{}", full(*v), u)).collect::<Vec<_>>().join(" + ").replace("+ -", "- ")),
            Val::Raw(r) if is_call(&r) => r,
            Val::Raw(r) => format!("calc({r})"),
        },
        Some(rel),
    )
}

/// A number at full precision (for computing with, not showing).
fn full(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{}", v as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(p: &str, v: &str) -> String {
        specified(p, v).unwrap_or_else(|| "-".into())
    }

    #[test]
    fn checks_types_and_simplifies() {
        for bad in ["min()", "min(1px, )", "min(1px 2px)", "min(0)", "min(1px, 1s)", "calc(1px+2px)", "round(0px)", "min(1%)", "sin(1px)", "calc(1px * 1px)", "clamp(1px, none, 2px)"] {
            assert!(!valid("border-left-width", bad), "{bad}");
        }
        for good in ["min(1px, 2em)", "calc(1px + 2px)", "max(1px, 1in)", "clamp(none, 1px, 3px)", "round(up, 10px, 3px)", "calc(1px * 1px / 1px)", "hypot(3px, 4px)"] {
            assert!(valid("border-left-width", good), "{good}");
        }
        assert!(valid("left", "calc(1px * sibling-index())") && valid("z-index", "calc(2 * sibling-count( ))") && !valid("left", "calc(1px + sibling-index())"));
        assert!(valid("width", "min(10%, 5px)") && !valid("width", "calc(1)") && valid("opacity", "calc(sin(30deg) + 0.5)"));
        assert_eq!(s("scale", "sin(30deg)"), "calc(0.5)");
        assert_eq!(s("width", "calc(10px + 1in + 5%)"), "calc(5% + 106px)");
        assert_eq!(s("width", "calc(1em - 10px)"), "calc(1em - 10px)");
        assert_eq!(s("width", "min(10%, 5px)"), "min(10%, 5px)");
        assert_eq!(s("width", "min(3%, 1%)"), "min(3%, 1%)");
        assert_eq!(s("opacity", "min(30%, 10%)"), "calc(10%)");
        assert_eq!(s("letter-spacing", "clamp(10px /* a */, 35px, 30px)"), "calc(30px)");
        assert_eq!(s("rotate", "atan2(1, 1)"), "calc(45deg)");
        assert_eq!(s("scale", "calc(infinity)"), "calc(infinity)");
        let rel = Rel { em: 10.0, rem: 16.0, vw: 800.0, vh: 600.0 };
        let c = |p: &str, v: &str| computed(p, v, rel).unwrap();
        assert_eq!(c("width", "calc(2em + 10%)"), "calc(20px + 10%)");
        assert_eq!(c("z-index", "round(down, 7.5, 2)"), "6");
        assert_eq!(c("z-index", "clamp(-1, calc(1 / sign(-0)), 1)"), "-1");
        assert_eq!(c("z-index", "calc(mod(-7, 3) * 10 + rem(-7, 3))"), "19");
        assert_eq!(c("transition-delay", "max(1s, 1500ms)"), "1.5s");
        assert_eq!(c("translate", "translate(calc(1em + 2px), 3px)"), "translate(12px, 3px)");
    }
}
