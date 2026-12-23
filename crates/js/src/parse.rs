//! JavaScript source → syntax tree: a lexer (with the newline tracking that
//! automatic semicolon insertion needs) and a recursive-descent parser with
//! precedence climbing for expressions.

use std::rc::Rc;

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Num(f64),
    /// A BigInt literal, in decimal.
    BigInt(Atom),
    Str(Atom),
    /// A template literal: its string pieces and the tokens of each `${...}`.
    /// Cooked pieces, the expressions' tokens, and the raw source of each piece.
    Template(Box<(Vec<String>, Vec<Vec<Token>>, Vec<String>)>),
    /// A name (interned: each distinct name is one shared string per script).
    Ident(Atom),
    Punct(&'static str),
    /// A regular expression literal: (pattern, flags)
    Regex(Box<(String, String)>),
    Eof,
}

/// A token's text: a shared string (names are interned per script), cheap to
/// copy, compared and read like a `&str`.
#[derive(Debug, Clone, PartialEq)]
pub struct Atom(pub Rc<str>);

impl Atom {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl std::ops::Deref for Atom {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}
impl PartialEq<str> for Atom {
    fn eq(&self, o: &str) -> bool {
        &*self.0 == o
    }
}
impl PartialEq<&str> for Atom {
    fn eq(&self, o: &&str) -> bool {
        &*self.0 == *o
    }
}
impl From<Atom> for Rc<str> {
    fn from(a: Atom) -> Rc<str> {
        a.0
    }
}
impl From<&Atom> for Rc<str> {
    fn from(a: &Atom) -> Rc<str> {
        a.0.clone()
    }
}
impl From<Atom> for String {
    fn from(a: Atom) -> String {
        a.0.to_string()
    }
}
impl From<&str> for Atom {
    fn from(s: &str) -> Atom {
        Atom(s.into())
    }
}
impl From<String> for Atom {
    fn from(s: String) -> Atom {
        Atom(s.into())
    }
}
impl std::fmt::Display for Atom {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

// Tokens are many (one per word of a megabyte bundle): kept small.
const _: () = assert!(std::mem::size_of::<Tok>() <= 24);

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub tok: Tok,
    /// A line break came before it (for automatic semicolon insertion).
    pub nl: bool,
    pub line: u32,
    /// The character offset in the source (minified scripts are one long line).
    pub at: u32,
    /// The offset just past it.
    pub end: u32,
}

/// The longest punctuator starting at `i` (the same answer as the first of
/// [`PUNCTS`] that matches there, found without searching the list).
fn punct_at(s: &[u8], i: usize) -> Option<&'static str> {
    let at = |k: usize| s.get(i + k).copied().unwrap_or(0);
    let (b, c, d) = (at(1), at(2), at(3));
    Some(match at(0) {
        b'{' => "{",
        b'}' => "}",
        b'(' => "(",
        b')' => ")",
        b'[' => "[",
        b']' => "]",
        b';' => ";",
        b',' => ",",
        b'~' => "~",
        b':' => ":",
        b'.' => if b == b'.' && c == b'.' { "..." } else { "." },
        b'<' => match (b, c) {
            (b'<', b'=') => "<<=",
            (b'<', _) => "<<",
            (b'=', _) => "<=",
            _ => "<",
        },
        b'>' => match (b, c, d) {
            (b'>', b'>', b'=') => ">>>=",
            (b'>', b'>', _) => ">>>",
            (b'>', b'=', _) => ">>=",
            (b'>', _, _) => ">>",
            (b'=', _, _) => ">=",
            _ => ">",
        },
        b'=' => match (b, c) {
            (b'=', b'=') => "===",
            (b'=', _) => "==",
            (b'>', _) => "=>",
            _ => "=",
        },
        b'!' => match (b, c) {
            (b'=', b'=') => "!==",
            (b'=', _) => "!=",
            _ => "!",
        },
        b'+' => match b { b'+' => "++", b'=' => "+=", _ => "+" },
        b'-' => match b { b'-' => "--", b'=' => "-=", _ => "-" },
        b'*' => match (b, c) {
            (b'*', b'=') => "**=",
            (b'*', _) => "**",
            (b'=', _) => "*=",
            _ => "*",
        },
        b'/' => if b == b'=' { "/=" } else { "/" },
        b'%' => if b == b'=' { "%=" } else { "%" },
        b'^' => if b == b'=' { "^=" } else { "^" },
        b'&' => match (b, c) {
            (b'&', b'=') => "&&=",
            (b'&', _) => "&&",
            (b'=', _) => "&=",
            _ => "&",
        },
        b'|' => match (b, c) {
            (b'|', b'=') => "||=",
            (b'|', _) => "||",
            (b'=', _) => "|=",
            _ => "|",
        },
        b'?' => match (b, c) {
            (b'?', b'=') => "??=",
            (b'?', _) => "??",
            (b'.', _) => "?.",
            _ => "?",
        },
        _ => return None,
    })
}

const PUNCTS: &[&str] = &[
    ">>>=", "...", "===", "!==", "**=", "<<=", ">>=", ">>>", "&&=", "||=", "??=", "=>", "==", "!=", "<=", ">=", "&&", "||", "??", "?.", "++", "--", "+=",
    "-=", "*=", "/=", "%=", "&=", "|=", "^=", "**", "<<", ">>", "{", "}", "(", ")", "[", "]", ";", ",", "<", ">", "+", "-", "*", "/", "%", "&", "|", "^",
    "!", "~", "?", ":", "=", ".",
];

pub fn lex(src: &str) -> Result<Vec<Token>, String> {
    let mut lx = Lexer { src, s: src.as_bytes(), i: 0, line: 1, names: Default::default() };
    lx.tokens(false)
}

/// The lexer works on the UTF-8 bytes: offsets are byte offsets (the same as
/// character offsets in ASCII, which nearly all scripts are outside strings).
struct Lexer<'a> {
    src: &'a str,
    s: &'a [u8],
    i: usize,
    line: u32,
    /// The names met so far, so each is one shared string.
    names: std::collections::HashSet<Rc<str>, crate::interp::FxBuild>,
}

/// The character starting at byte `i` of `s` (a character boundary), and its length.
#[inline]
fn char_at(src: &str, i: usize) -> (char, usize) {
    match src.as_bytes().get(i) {
        Some(&b) if b < 0x80 => (b as char, 1),
        Some(_) => {
            let c = src[i..].chars().next().unwrap_or('\u{fffd}');
            (c, c.len_utf8())
        }
        None => ('\0', 0),
    }
}

#[inline]
fn ascii_name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

impl Lexer<'_> {
    fn err<T>(&self, msg: &str) -> Result<T, String> {
        Err(format!("line {}: {msg}", Where(self.line, self.i as u32)))
    }

    /// The shared copy of a name.
    fn intern(&mut self, name: &str) -> Atom {
        if let Some(r) = self.names.get(name) {
            return Atom(r.clone());
        }
        let r: Rc<str> = name.into();
        self.names.insert(r.clone());
        Atom(r)
    }

    /// Tokens to the end of the source, or (`nested`: inside a template's
    /// `${`) to the `}` closing it. They end with an end marker.
    fn tokens(&mut self, nested: bool) -> Result<Vec<Token>, String> {
        let s = self.s;
        let mut out: Vec<Token> = Vec::with_capacity(if nested { 8 } else { s.len() / 5 });
        let mut nl = false;
        let mut braces = 0u32;
        // For telling a regular expression from a division after `)` and `}`:
        // does each open `(` follow if/for/while/with, and does each `{` open a block?
        let mut parens: Vec<bool> = Vec::new();
        let mut blocks: Vec<bool> = Vec::new();
        let mut slash_starts_regex = false;
        while self.i < s.len() {
            let b = s[self.i];
            match b {
                b'\n' => {
                    nl = true;
                    self.line += 1;
                    self.i += 1;
                    continue;
                }
                b' ' | b'\t' | b'\r' | 0x0b | 0x0c => {
                    self.i += 1;
                    continue;
                }
                0x80.. => {
                    let (c, len) = char_at(self.src, self.i);
                    if c == '\u{2028}' || c == '\u{2029}' {
                        nl = true;
                        self.line += 1;
                        self.i += len;
                        continue;
                    }
                    if c.is_whitespace() || c == '\u{feff}' {
                        self.i += len;
                        continue;
                    }
                }
                _ => {}
            }
            let html_open = b == b'<' && s.get(self.i + 1..self.i + 4) == Some(&b"!--"[..]);
            let html_close = b == b'-' && (nl || out.is_empty()) && s.get(self.i + 1..self.i + 3) == Some(&b"->"[..]);
            if (b == b'/' && s.get(self.i + 1) == Some(&b'/')) || (!nested && (html_open || html_close)) {
                while self.i < s.len() && s[self.i] != b'\n' {
                    self.i += 1;
                }
                continue;
            }
            if b == b'/' && s.get(self.i + 1) == Some(&b'*') {
                self.i += 2;
                while self.i + 1 < s.len() && !(s[self.i] == b'*' && s[self.i + 1] == b'/') {
                    if s[self.i] == b'\n' {
                        nl = true;
                        self.line += 1;
                    }
                    self.i += 1;
                }
                self.i += 2;
                continue;
            }
            if nested && b == b'}' && braces == 0 {
                out.push(Token { tok: Tok::Eof, nl: true, line: self.line, at: self.i as u32, end: self.i as u32 });
                self.i += 1;
                return Ok(out);
            }
            if nested && b == b'{' {
                braces += 1;
            } else if nested && b == b'}' {
                braces -= 1;
            }
            let (line, at) = (self.line, self.i as u32);
            let tok = {
                let prev = out.last().map(|t| &t.tok);
                let regex = slash_starts_regex || regex_allowed(prev);
                self.token(regex)?
            };
            slash_starts_regex = false;
            let prev = out.last().map(|t| &t.tok);
            match &tok {
                Tok::Punct("(") => parens.push(matches!(prev, Some(Tok::Ident(w)) if matches!(w.as_str(), "if" | "for" | "while" | "with"))),
                Tok::Punct(")") => slash_starts_regex = parens.pop().unwrap_or(false),
                Tok::Punct("{") => blocks.push(match prev {
                    None | Some(Tok::Punct(";" | "{" | "}" | ")" | "=>")) => true,
                    Some(Tok::Ident(w)) => matches!(w.as_str(), "else" | "do" | "try" | "finally"),
                    _ => false,
                }),
                Tok::Punct("}") => slash_starts_regex = blocks.pop().unwrap_or(true),
                _ => {}
            }
            out.push(Token { tok, nl, line, at, end: self.i as u32 });
            nl = false;
        }
        if nested {
            return self.err("unterminated template");
        }
        out.push(Token { tok: Tok::Eof, nl: true, line: self.line, at: s.len() as u32, end: s.len() as u32 });
        Ok(out)
    }

    /// The token at `i` (not whitespace or a comment); `regex`: a `/` here starts one.
    fn token(&mut self, regex: bool) -> Result<Tok, String> {
        let s = self.s;
        let b = s[self.i];
        if b.is_ascii_digit() || (b == b'.' && s.get(self.i + 1).is_some_and(|d| d.is_ascii_digit())) {
            return self.number();
        }
        if b == b'"' || b == b'\'' {
            self.i += 1;
            let mut v = String::new();
            loop {
                // Up to the next quote, backslash or line end in one go.
                let from = self.i;
                while self.i < s.len() && !matches!(s[self.i], b'"' | b'\'' | b'\\' | b'\n') {
                    self.i += 1;
                }
                v.push_str(&self.src[from..self.i]);
                match s.get(self.i) {
                    None | Some(b'\n') => return self.err("unterminated string"),
                    Some(&q) if q == b => break,
                    Some(b'\\') => {
                        self.i += 1;
                        escape(self.src, &mut self.i, &mut v, &mut self.line);
                    }
                    Some(&q) => {
                        v.push(q as char);
                        self.i += 1;
                    }
                }
            }
            self.i += 1;
            return Ok(Tok::Str(Atom(v.into())));
        }
        if b == b'`' {
            self.i += 1;
            let (mut strs, mut exprs, mut raws) = (vec![String::new()], Vec::new(), vec![String::new()]);
            while self.i < s.len() && s[self.i] != b'`' {
                let c = s[self.i];
                if c == b'\\' {
                    let from = self.i;
                    self.i += 1;
                    escape(self.src, &mut self.i, strs.last_mut().expect("a piece"), &mut self.line);
                    raws.last_mut().expect("a piece").extend(self.src[from..self.i.min(s.len())].chars().filter(|&c| c != '\r'));
                } else if c == b'$' && s.get(self.i + 1) == Some(&b'{') {
                    self.i += 2;
                    exprs.push(self.tokens(true)?);
                    strs.push(String::new());
                    raws.push(String::new());
                } else {
                    // A run of plain characters.
                    let from = self.i;
                    while self.i < s.len() && !matches!(s[self.i], b'`' | b'\\' | b'$' | b'\r' | b'\n') {
                        self.i += 1;
                    }
                    if self.i == from {
                        // `$` not starting `${`, a line break, or a carriage return.
                        match c {
                            b'\n' => {
                                self.line += 1;
                                raws.last_mut().expect("a piece").push('\n');
                                strs.last_mut().expect("a piece").push('\n');
                            }
                            b'\r' => strs.last_mut().expect("a piece").push('\r'),
                            _ => {
                                raws.last_mut().expect("a piece").push(c as char);
                                strs.last_mut().expect("a piece").push(c as char);
                            }
                        }
                        self.i += 1;
                    } else {
                        let run = &self.src[from..self.i];
                        raws.last_mut().expect("a piece").push_str(run);
                        strs.last_mut().expect("a piece").push_str(run);
                    }
                }
            }
            if self.i >= s.len() {
                return self.err("unterminated template");
            }
            self.i += 1;
            return Ok(Tok::Template(Box::new((strs, exprs, raws))));
        }
        let (c, clen) = char_at(self.src, self.i);
        let private = b == b'#' && {
            let (d, _) = char_at(self.src, self.i + 1);
            id_part(d) && !d.is_ascii_digit()
        };
        if (id_part(c) && !c.is_ascii_digit()) || private || b == b'\\' {
            if private {
                self.i += 1;
            }
            // The plain run of name characters in one go (most names are just that).
            let from = self.i;
            loop {
                match s.get(self.i) {
                    Some(&d) if ascii_name(d) => self.i += 1,
                    Some(&d) if d >= 0x80 => {
                        let (ch, len) = char_at(self.src, self.i);
                        if !id_part(ch) {
                            break;
                        }
                        self.i += len;
                    }
                    _ => break,
                }
            }
            if s.get(self.i) != Some(&b'\\') {
                let _ = clen;
                return Ok(Tok::Ident(if private {
                    let mut n = String::from("\0#");
                    n.push_str(&self.src[from..self.i]);
                    self.intern(&n)
                } else {
                    let name = &self.src[from..self.i];
                    self.intern(name)
                }));
            }
            // A name with \u escapes in it.
            // (Private names live under a hidden key, so they never show in keys,
            // for-in or JSON and cannot meet a real "#x" key.)
            let mut name = String::from(if private { "\0#" } else { "" });
            name.push_str(&self.src[from..self.i]);
            while self.i < s.len() {
                if s[self.i] == b'\\' {
                    self.i += 1;
                    escape(self.src, &mut self.i, &mut name, &mut self.line);
                    continue;
                }
                let (ch, len) = char_at(self.src, self.i);
                if !id_part(ch) {
                    break;
                }
                name.push(ch);
                self.i += len;
            }
            return Ok(Tok::Ident(self.intern(&name)));
        }
        if b == b'/' && regex {
            let mut j = self.i + 1;
            let mut class = false;
            while j < s.len() {
                match s[j] {
                    b'\\' => j += 1,
                    b'[' => class = true,
                    b']' => class = false,
                    b'/' if !class => break,
                    b'\n' => return self.err("unterminated regular expression"),
                    _ => {}
                }
                j += 1;
            }
            if j >= s.len() {
                return self.err("unterminated regular expression");
            }
            let body = self.src[self.i + 1..j].to_string();
            j += 1;
            let fstart = j;
            while j < s.len() && s[j].is_ascii_alphanumeric() {
                j += 1;
            }
            let flags = self.src[fstart..j].to_string();
            self.i = j;
            return Ok(Tok::Regex(Box::new((body, flags))));
        }
        // A `#!` line at the very start.
        if b == b'#' && self.i == 0 && s.get(1) == Some(&b'!') {
            while self.i < s.len() && s[self.i] != b'\n' {
                self.i += 1;
            }
            return Ok(Tok::Punct(";"));
        }
        match punct_at(s, self.i) {
            Some(p) => {
                // `?.5` is a ternary and a number, not optional chaining.
                if p == "?." && s.get(self.i + 2).is_some_and(|d| d.is_ascii_digit()) {
                    self.i += 1;
                    Ok(Tok::Punct("?"))
                } else {
                    self.i += p.len();
                    Ok(Tok::Punct(p))
                }
            }
            None => self.err(&format!("unexpected character {c:?}")),
        }
    }

    fn number(&mut self) -> Result<Tok, String> {
        let s = self.s;
        let c = s[self.i];
        let start = self.i;
        if c == b'0' && matches!(s.get(self.i + 1), Some(b'x' | b'X' | b'b' | b'B' | b'o' | b'O')) {
            let radix = match s[self.i + 1] {
                b'x' | b'X' => 16,
                b'b' | b'B' => 2,
                _ => 8,
            };
            self.i += 2;
            let ds = self.i;
            while self.i < s.len() && (s[self.i].is_ascii_alphanumeric() || s[self.i] == b'_') {
                self.i += 1;
            }
            let mut digits: String = self.src[ds..self.i].chars().filter(|&c| c != '_').collect();
            if digits.ends_with('n') {
                digits.pop();
                return match crate::bigint::BigInt::parse_digits(&digits, radix) {
                    Some(b) => Ok(Tok::BigInt(b.to_string_radix(10).into())),
                    None => self.err("bad BigInt"),
                };
            }
            return match u128::from_str_radix(&digits, radix) {
                Ok(n) => Ok(Tok::Num(n as f64)),
                // Longer than 128 bits (obfuscators write such constants): in floating point.
                Err(_) if !digits.is_empty() && digits.chars().all(|c| c.is_digit(radix)) => {
                    Ok(Tok::Num(digits.chars().fold(0.0, |n, c| n * radix as f64 + c.to_digit(radix).unwrap_or(0) as f64)))
                }
                Err(_) => self.err("bad number"),
            };
        }
        // Digits, then at most one '.' and its digits: in `1..toString()` and
        // `1.5.toFixed()` the second dot is a property access.
        let digits = |i: &mut usize| {
            while *i < s.len() && (s[*i].is_ascii_digit() || s[*i] == b'_') {
                *i += 1;
            }
        };
        digits(&mut self.i);
        if s.get(self.i) == Some(&b'.') {
            self.i += 1;
            digits(&mut self.i);
        }
        if self.i < s.len() && (s[self.i] == b'e' || s[self.i] == b'E') {
            self.i += 1;
            if self.i < s.len() && (s[self.i] == b'+' || s[self.i] == b'-') {
                self.i += 1;
            }
            while self.i < s.len() && s[self.i].is_ascii_digit() {
                self.i += 1;
            }
        }
        let raw = &self.src[start..self.i];
        let text: std::borrow::Cow<str> = if raw.contains('_') { raw.replace('_', "").into() } else { raw.into() };
        if s.get(self.i) == Some(&b'n') {
            self.i += 1;
            return match crate::bigint::BigInt::parse_digits(&text, 10) {
                Some(b) => Ok(Tok::BigInt(b.to_string_radix(10).into())),
                None => self.err(&format!("bad BigInt {text}n")),
            };
        }
        // Small integers (most numbers in scripts) without the float parser.
        if text.len() <= 15 && text.bytes().all(|d| d.is_ascii_digit()) {
            return Ok(Tok::Num(text.bytes().fold(0u64, |n, d| n * 10 + (d - b'0') as u64) as f64));
        }
        match text.parse() {
            Ok(n) => Ok(Tok::Num(n)),
            Err(_) => self.err(&format!("bad number {text}")),
        }
    }
}

/// Can this character be part of a name? Outside strings and comments, the
/// only non-ASCII characters in working scripts are in names (letters,
/// combining marks, `℘`), so anything that isn't a space or punctuation is.
fn id_part(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_' || c == '$';
    }
    if c.is_whitespace() || c == '\u{feff}' {
        return false;
    }
    match c as u32 {
        0x200C | 0x200D | 0x203F | 0x2040 | 0xAA | 0xB5 | 0xB7 | 0xBA => true,
        0xA0..=0xBF | 0xD7 | 0xF7 | 0x2000..=0x206F | 0x2190..=0x23FF | 0x2500..=0x27BF | 0x2E00..=0x2E7F | 0x3000..=0x3003 | 0x3008..=0x3020 | 0xFF01..=0xFF0F => false,
        _ => true,
    }
}

/// Whether a `/` after this token starts a regular expression (rather than dividing).
fn regex_allowed(prev: Option<&Tok>) -> bool {
    match prev {
        None => true,
        Some(Tok::Punct(p)) => !matches!(*p, ")" | "]" | "}" | "++" | "--"),
        Some(Tok::Ident(w)) => matches!(
            w.as_str(),
            // (Not `of`: minifiers use it as a name, and nobody loops over a regular expression.)
            "return" | "typeof" | "instanceof" | "in" | "new" | "delete" | "void" | "throw" | "case" | "do" | "else" | "yield" | "await"
        ),
        _ => false,
    }
}

fn escape(src: &str, i: &mut usize, v: &mut String, line: &mut u32) {
    let s = src.as_bytes();
    if *i >= s.len() {
        return;
    }
    let (e, elen) = char_at(src, *i);
    *i += elen;
    let hex_at = |from: usize, to: usize| src.get(from..to.min(s.len())).and_then(|h| u32::from_str_radix(h, 16).ok());
    match e {
        'n' => v.push('\n'),
        't' => v.push('\t'),
        'r' => v.push('\r'),
        'b' => v.push('\u{8}'),
        'f' => v.push('\u{c}'),
        'v' => v.push('\u{b}'),
        '0' if !s.get(*i).is_some_and(|d| d.is_ascii_digit()) => v.push('\0'),
        'x' => {
            if let Some(ch) = hex_at(*i, *i + 2).and_then(char::from_u32) {
                v.push(ch);
                *i += 2;
            }
        }
        'u' => {
            let (code, len) = if s.get(*i) == Some(&b'{') {
                let end = s[*i..].iter().position(|&c| c == b'}').map(|p| *i + p).unwrap_or(*i);
                (if end > *i { hex_at(*i + 1, end) } else { None }, end + 1 - *i)
            } else {
                (hex_at(*i, *i + 4), 4)
            };
            let mut code = code.unwrap_or(0xfffd);
            *i += len;
            // A surrogate pair written as two escapes.
            if (0xd800..0xdc00).contains(&code) && s.get(*i) == Some(&b'\\') && s.get(*i + 1) == Some(&b'u') {
                // (Only a low surrogate completes it: `\ud803\ud83a` is two lone halves.)
                if let Some(lo @ 0xdc00..=0xdfff) = hex_at(*i + 2, *i + 6) {
                    code = 0x10000 + ((code - 0xd800) << 10) + (lo - 0xdc00);
                    *i += 6;
                }
            }
            v.push(char::from_u32(code).unwrap_or('\u{fffd}'));
        }
        '\n' => *line += 1, // a line continuation
        other => v.push(other),
    }
}

// ------------------------------------------------------------------ syntax tree

pub type P<T> = Box<T>;

#[derive(Debug, Clone)]
pub enum Expr {
    Num(f64),
    BigInt(Rc<str>),
    Str(Rc<str>),
    Template(Vec<String>, Vec<Expr>),
    Bool(bool),
    Null,
    Undefined,
    Ident(Rc<str>),
    This,
    /// `new.target`
    NewTarget,
    Array(Vec<Expr>),
    /// Properties: (key, value), with computed keys and spreads.
    Object(Vec<Prop>),
    Func(Rc<Func>),
    Unary(&'static str, P<Expr>),
    /// `++x` / `x--`: (op, prefix, target)
    Update(&'static str, bool, P<Expr>),
    Binary(&'static str, P<Expr>, P<Expr>),
    Logical(&'static str, P<Expr>, P<Expr>),
    Assign(&'static str, P<Expr>, P<Expr>),
    Cond(P<Expr>, P<Expr>, P<Expr>),
    /// obj.name or obj[expr]; `optional` for `?.`
    Member(P<Expr>, P<Expr>, bool),
    Call(P<Expr>, Vec<Expr>, bool),
    New(P<Expr>, Vec<Expr>),
    Seq(Vec<Expr>),
    Spread(P<Expr>),
    /// Destructuring patterns (as assignment targets and parameters).
    ArrayPat(Vec<Option<Expr>>),
    ObjectPat(Vec<(Expr, Expr)>),
    /// /pattern/flags
    Regex(Rc<str>, Rc<str>),
    /// `yield x` (delegate: `yield* x`)
    Yield(Option<P<Expr>>, bool),
    Await(P<Expr>),
    /// `import(specifier)`
    Import(P<Expr>),
    /// `import.meta`
    ImportMeta,
    /// `target = default` inside a pattern or parameter list.
    Default(P<Expr>, P<Expr>),
    Rest(P<Expr>),
}

#[derive(Debug, Clone)]
pub enum Prop {
    KeyValue(Expr, Expr),
    Spread(Expr),
    Getter(Expr, Rc<Func>),
    Setter(Expr, Rc<Func>),
}

/// A class body member.
#[derive(Debug, Clone)]
pub enum Member {
    Method(Rc<Func>),
    Get(Rc<Func>),
    Set(Rc<Func>),
    /// `name = value;` (or just `name;`)
    Field(Option<Expr>),
    /// `static { ... }`
    StaticBlock(Vec<Stmt>),
}

#[derive(Debug)]
pub struct Func {
    pub name: Option<Rc<str>>,
    pub params: Vec<Expr>,
    pub body: Vec<Stmt>,
    /// Arrow functions keep `this` and `arguments` from where they're written.
    pub arrow: bool,
    /// An arrow with an expression body: `body` is one `Return`.
    pub expr_body: bool,
    pub is_async: bool,
    /// `function*`
    pub is_gen: bool,
    /// Where it starts in the source, for error messages (see [`Where::packed`]).
    pub line: u32,
    /// Its source text, for `toString`: the script and a character range in it.
    pub src: Option<SrcSpan>,
}

/// A byte range of a script's source.
#[derive(Debug, Clone)]
pub struct SrcSpan(pub Rc<str>, pub u32, pub u32);

impl SrcSpan {
    pub fn text(&self) -> String {
        self.0.get(self.1 as usize..self.2.max(self.1) as usize).unwrap_or("").to_string()
    }
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Expr(Expr),
    /// (kind, [(pattern, initialiser)])
    Var(&'static str, Vec<(Expr, Option<Expr>)>),
    Func(Rc<Func>),
    Return(Option<Expr>),
    If(Expr, P<Stmt>, Option<P<Stmt>>),
    Block(Vec<Stmt>),
    For(Option<P<Stmt>>, Option<Expr>, Option<Expr>, P<Stmt>),
    /// for (decl in/of expr) body: (kind, pattern, `of`, iterable, body)
    ForIn(&'static str, Expr, bool, Expr, P<Stmt>),
    While(Expr, P<Stmt>),
    DoWhile(P<Stmt>, Expr),
    Break(Option<Rc<str>>),
    Continue(Option<Rc<str>>),
    Throw(Expr),
    /// try, catch (param, body), finally
    Try(Vec<Stmt>, Option<(Option<Expr>, Vec<Stmt>)>, Option<Vec<Stmt>>),
    Switch(Expr, Vec<(Option<Expr>, Vec<Stmt>)>),
    Labeled(Rc<str>, P<Stmt>),
    /// `with (object) body`
    With(Expr, P<Stmt>),
    /// (name, extends, [(key, member, static)])
    Class(Rc<str>, Option<Expr>, Vec<(Expr, Member, bool)>),
    /// `import ... from "specifier"`: (specifier, [(imported, local)]);
    /// imported is a name, "default", or "*" for the whole namespace.
    Import(Rc<str>, Vec<(Rc<str>, Rc<str>)>),
    Export(P<Export>),
    Empty,
}

/// An `export` declaration in a module. Pairs are (local, exported).
#[derive(Debug, Clone)]
pub enum Export {
    /// `export const a = 1`, `export function f() {}`, `export default function f() {}`
    Decl(Stmt, Vec<(Rc<str>, Rc<str>)>),
    /// `export default expression` (held in the local "default")
    Default(Expr),
    /// `export { a, b as c }`
    Names(Vec<(Rc<str>, Rc<str>)>),
    /// `export { a as b } from "m"` (an imported "*" re-exports the namespace)
    From(Rc<str>, Vec<(Rc<str>, Rc<str>)>),
    /// `export * from "m"`
    All(Rc<str>),
}

// ------------------------------------------------------------------ parser

pub struct Parser {
    toks: Vec<Token>,
    /// The whole script, which functions keep a range of for `toString`.
    source: Option<Rc<str>>,
    i: usize,
    /// Nesting depth, to stop pathological input before it overflows the stack.
    depth: u32,
    /// The next function parsed is `async` / a generator.
    next_async: bool,
    next_gen: bool,
    /// Inside a generator body (`yield` is a keyword).
    in_gen: bool,
    /// Parsing a module (`import` and `export` declarations are allowed).
    module: bool,
}

type R<T> = Result<T, String>;

/// A place in the source, for error messages: "3", or "1, char 52011" in a long line.
#[derive(Clone, Copy)]
pub struct Where(pub u32, pub u32);

impl Where {
    /// One number for a place: the line, or in a minified script (a few very
    /// long lines) the character in the file, marked by the top bit.
    pub fn packed(&self) -> u32 {
        if self.1 > 2000 {
            0x8000_0000 | self.1.min(0x7fff_ffff)
        } else {
            self.0
        }
    }

    /// A packed place, for people: "line 12" or "char 120034".
    pub fn unpack(p: u32) -> String {
        if p & 0x8000_0000 != 0 {
            format!("char {}", p & 0x7fff_ffff)
        } else {
            format!("line {p}")
        }
    }
}

impl std::fmt::Display for Where {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Minified scripts are a few very long lines: give the place in the file too.
        if self.1 > 2000 {
            write!(f, "{}, char {}", self.0, self.1)
        } else {
            write!(f, "{}", self.0)
        }
    }
}

fn binary_prec(op: &str) -> Option<u8> {
    Some(match op {
        "??" => 1,
        "||" => 2,
        "&&" => 3,
        "|" => 4,
        "^" => 5,
        "&" => 6,
        "==" | "!=" | "===" | "!==" => 7,
        "<" | ">" | "<=" | ">=" | "instanceof" | "in" => 8,
        "<<" | ">>" | ">>>" => 9,
        "+" | "-" => 10,
        "*" | "/" | "%" => 11,
        "**" => 12,
        _ => return None,
    })
}

fn intern(op: &str) -> &'static str {
    PUNCTS.iter().find(|p| **p == op).copied().unwrap_or(match op {
        "instanceof" => "instanceof",
        "in" => "in",
        "typeof" => "typeof",
        "void" => "void",
        "delete" => "delete",
        _ => "?",
    })
}

const RESERVED: &[&str] = &[
    "var", "let", "const", "function", "return", "if", "else", "for", "while", "do", "break", "continue", "throw", "try", "catch", "finally", "switch",
    "case", "default", "new", "delete", "typeof", "void", "in", "instanceof", "this", "null", "true", "false", "class", "extends",
    "import", "export", "with",
];

impl Parser {
    pub fn new(src: &str) -> R<Self> {
        let mut p = Self::from_tokens(lex(src)?);
        p.source = Some(src.into());
        Ok(p)
    }

    fn from_tokens(toks: Vec<Token>) -> Self {
        Parser { toks, source: None, i: 0, depth: 0, next_async: false, next_gen: false, in_gen: false, module: false }
    }

    /// The source from token `from` to the last token read.
    fn span(&self, from: usize) -> Option<SrcSpan> {
        let src = self.source.clone()?;
        let start = self.toks.get(from)?.at;
        let end = self.toks.get(self.i.checked_sub(1)?)?.end;
        Some(SrcSpan(src, start, end.max(start)))
    }

    /// Where a function's text starts, walking back from its `(` over its
    /// name, `*`, `function`, `async`, `get` / `set`.
    fn func_start(&self, paren: usize) -> usize {
        let mut j = paren;
        let tok = |j: usize| &self.toks[j].tok;
        if j > 0 && matches!(tok(j - 1), Tok::Ident(_) | Tok::Str(_) | Tok::Num(_) | Tok::BigInt(_)) && !matches!(tok(j - 1), Tok::Ident(w) if w == "function") {
            j -= 1;
        } else if j > 0 && matches!(tok(j - 1), Tok::Punct("]")) {
            // A computed key: back to its `[`.
            let mut depth = 0;
            while j > 0 {
                j -= 1;
                match tok(j) {
                    Tok::Punct("]") => depth += 1,
                    Tok::Punct("[") => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
        if j > 0 && matches!(tok(j - 1), Tok::Punct("*")) {
            j -= 1;
        }
        if j > 0 && matches!(tok(j - 1), Tok::Ident(w) if w == "function") {
            j -= 1;
        }
        if j > 0 && matches!(tok(j - 1), Tok::Ident(w) if w == "async" || w == "get" || w == "set") && j < paren {
            j -= 1;
        }
        j
    }

    /// The expression inside a template's `${...}`.
    fn sub_expr(&self, toks: Vec<Token>) -> R<Expr> {
        let mut p = Self::from_tokens(toks);
        p.source = self.source.clone();
        p.in_gen = self.in_gen;
        p.depth = self.depth;
        let e = p.expr()?;
        if !matches!(p.peek(), Tok::Eof) {
            return Err(format!("line {}: unexpected {} in a template", p.line(), describe(p.peek())));
        }
        Ok(e)
    }

    fn peek(&self) -> &Tok {
        &self.toks[self.i].tok
    }
    fn peek_at(&self, k: usize) -> &Tok {
        &self.toks[(self.i + k).min(self.toks.len() - 1)].tok
    }
    fn nl_before(&self) -> bool {
        self.toks[self.i].nl
    }
    fn line(&self) -> Where {
        let t = &self.toks[self.i];
        Where(t.line, t.at)
    }
    fn next(&mut self) -> Tok {
        // Literals are taken rather than copied: the parser looks back only at
        // names and punctuators, so an emptied literal is never read again.
        let slot = &mut self.toks[self.i].tok;
        let t = match slot {
            Tok::Template(..) => std::mem::replace(slot, Tok::Eof),
            Tok::Regex(..) => std::mem::replace(slot, Tok::Eof),
            _ => slot.clone(),
        };
        if self.i < self.toks.len() - 1 {
            self.i += 1;
        }
        t
    }
    fn is(&self, p: &str) -> bool {
        matches!(self.peek(), Tok::Punct(x) if *x == p)
    }
    fn is_word(&self, w: &str) -> bool {
        matches!(self.peek(), Tok::Ident(x) if x == w)
    }
    fn eat(&mut self, p: &str) -> bool {
        if self.is(p) {
            self.next();
            true
        } else {
            false
        }
    }
    fn eat_word(&mut self, w: &str) -> bool {
        if self.is_word(w) {
            self.next();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, p: &str) -> R<()> {
        if self.eat(p) {
            Ok(())
        } else {
            Err(format!("line {}: expected '{p}', found {}", self.line(), describe(self.peek())))
        }
    }
    /// A statement ends: `;`, or (automatically) a line break, `}` or the end.
    fn semi(&mut self) -> R<()> {
        if self.eat(";") || self.is("}") || matches!(self.peek(), Tok::Eof) || self.nl_before() {
            Ok(())
        } else {
            Err(format!("line {}: expected ';', found {}", self.line(), describe(self.peek())))
        }
    }
    fn ident(&mut self) -> R<Rc<str>> {
        match self.next() {
            Tok::Ident(n) if !RESERVED.contains(&n.as_str()) => Ok(n.into()),
            t => Err(format!("line {}: expected a name, found {}", self.line(), describe(&t))),
        }
    }
    /// A property name after `.`: any identifier, reserved words included.
    fn prop_name(&mut self) -> R<Rc<str>> {
        match self.next() {
            Tok::Ident(n) => Ok(n.into()),
            t => Err(format!("line {}: expected a property name, found {}", self.line(), describe(&t))),
        }
    }

    pub fn program(&mut self) -> R<Vec<Stmt>> {
        let mut out = Vec::new();
        while !matches!(self.peek(), Tok::Eof) {
            out.push(self.stmt()?);
        }
        Ok(out)
    }

    fn block(&mut self) -> R<Vec<Stmt>> {
        self.expect("{")?;
        let mut out = Vec::new();
        while !self.is("}") {
            if matches!(self.peek(), Tok::Eof) {
                return Err("unexpected end of script: missing '}'".into());
            }
            out.push(self.stmt()?);
        }
        self.next();
        Ok(out)
    }

    fn stmt(&mut self) -> R<Stmt> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("the script nests too deeply".into());
        }
        let r = self.stmt_inner();
        self.depth -= 1;
        r
    }

    fn stmt_inner(&mut self) -> R<Stmt> {
        if self.is("{") {
            return Ok(Stmt::Block(self.block()?));
        }
        if self.eat(";") {
            return Ok(Stmt::Empty);
        }
        let word = match self.peek() {
            Tok::Ident(w) => w.clone(),
            _ => Atom::from(""),
        };
        // A label: `name: statement`.
        if !word.is_empty() && !RESERVED.contains(&word.as_str()) && matches!(self.peek_at(1), Tok::Punct(":")) {
            self.next();
            self.next();
            return Ok(Stmt::Labeled(word.into(), Box::new(self.stmt()?)));
        }
        match word.as_str() {
            "var" | "const" => {
                let s = self.var_decl()?;
                self.semi()?;
                Ok(s)
            }
            "let" if matches!(self.peek_at(1), Tok::Ident(_) | Tok::Punct("[") | Tok::Punct("{")) => {
                let s = self.var_decl()?;
                self.semi()?;
                Ok(s)
            }
            "function" => {
                self.next();
                self.next_gen = self.eat("*");
                let name = self.ident()?;
                Ok(Stmt::Func(self.func_rest(Some(name))?))
            }
            "async" if matches!(self.peek_at(1), Tok::Ident(w) if w == "function") && !self.toks[self.i + 1].nl => {
                self.next();
                self.next();
                self.next_gen = self.eat("*");
                self.next_async = true;
                let name = self.ident()?;
                Ok(Stmt::Func(self.func_rest(Some(name))?))
            }
            "class" => {
                self.next();
                let name = self.ident()?;
                let (sup, members) = self.class_rest()?;
                Ok(Stmt::Class(name, sup, members))
            }
            "import" if !matches!(self.peek_at(1), Tok::Punct("(" | ".")) => {
                if !self.module || self.depth > 1 {
                    return Err(format!("line {}: import declarations may only appear at the top of a module", self.line()));
                }
                self.next();
                self.import_decl()
            }
            "export" => {
                if !self.module || self.depth > 1 {
                    return Err(format!("line {}: export declarations may only appear at the top of a module", self.line()));
                }
                self.next();
                self.export_decl()
            }
            "return" => {
                self.next();
                let v = if self.is(";") || self.is("}") || self.nl_before() || matches!(self.peek(), Tok::Eof) { None } else { Some(self.expr()?) };
                self.semi()?;
                Ok(Stmt::Return(v))
            }
            "if" => {
                self.next();
                self.expect("(")?;
                let c = self.expr()?;
                self.expect(")")?;
                let t = self.stmt()?;
                let e = if self.eat_word("else") { Some(Box::new(self.stmt()?)) } else { None };
                Ok(Stmt::If(c, Box::new(t), e))
            }
            "with" => {
                self.next();
                self.expect("(")?;
                let o = self.expr()?;
                self.expect(")")?;
                Ok(Stmt::With(o, Box::new(self.stmt()?)))
            }
            "while" => {
                self.next();
                self.expect("(")?;
                let c = self.expr()?;
                self.expect(")")?;
                Ok(Stmt::While(c, Box::new(self.stmt()?)))
            }
            "do" => {
                self.next();
                let body = self.stmt()?;
                if !self.eat_word("while") {
                    return Err(format!("line {}: expected 'while'", self.line()));
                }
                self.expect("(")?;
                let c = self.expr()?;
                self.expect(")")?;
                self.eat(";");
                Ok(Stmt::DoWhile(Box::new(body), c))
            }
            "for" => self.for_stmt(),
            "break" | "continue" => {
                self.next();
                let label = match self.peek() {
                    Tok::Ident(l) if !self.nl_before() && !RESERVED.contains(&l.as_str()) => {
                        let l: Rc<str> = l.as_str().into();
                        self.next();
                        Some(l)
                    }
                    _ => None,
                };
                self.semi()?;
                Ok(if word == "break" { Stmt::Break(label) } else { Stmt::Continue(label) })
            }
            "throw" => {
                self.next();
                let v = self.expr()?;
                self.semi()?;
                Ok(Stmt::Throw(v))
            }
            "try" => {
                self.next();
                let body = self.block()?;
                let catch = if self.eat_word("catch") {
                    let param = if self.eat("(") {
                        let p = self.binding_target()?;
                        self.expect(")")?;
                        Some(p)
                    } else {
                        None
                    };
                    Some((param, self.block()?))
                } else {
                    None
                };
                let finally = if self.eat_word("finally") { Some(self.block()?) } else { None };
                if catch.is_none() && finally.is_none() {
                    return Err(format!("line {}: try needs catch or finally", self.line()));
                }
                Ok(Stmt::Try(body, catch, finally))
            }
            "switch" => {
                self.next();
                self.expect("(")?;
                let d = self.expr()?;
                self.expect(")")?;
                self.expect("{")?;
                let mut cases = Vec::new();
                while !self.eat("}") {
                    let test = if self.eat_word("case") {
                        let t = self.expr()?;
                        Some(t)
                    } else if self.eat_word("default") {
                        None
                    } else {
                        return Err(format!("line {}: expected case or default", self.line()));
                    };
                    self.expect(":")?;
                    let mut body = Vec::new();
                    while !self.is("}") && !self.is_word("case") && !self.is_word("default") {
                        body.push(self.stmt()?);
                    }
                    cases.push((test, body));
                }
                Ok(Stmt::Switch(d, cases))
            }
            _ => {
                let e = self.expr()?;
                self.semi()?;
                Ok(Stmt::Expr(e))
            }
        }
    }

    fn specifier(&mut self) -> R<Rc<str>> {
        match self.next() {
            Tok::Str(s) => Ok(s.into()),
            t => Err(format!("line {}: expected a module specifier, found {}", self.line(), describe(&t))),
        }
    }

    /// A name in an import or export list (strings are allowed: `"a-b" as c`).
    fn module_name(&mut self) -> R<Rc<str>> {
        match self.next() {
            Tok::Ident(n) => Ok(n.into()),
            Tok::Str(s) => Ok(s.into()),
            t => Err(format!("line {}: expected a name, found {}", self.line(), describe(&t))),
        }
    }

    /// `{ a, b as c }` in an import or export: (name, alias) pairs.
    fn name_list(&mut self) -> R<Vec<(Rc<str>, Rc<str>)>> {
        self.expect("{")?;
        let mut out = Vec::new();
        while !self.eat("}") {
            let n = self.module_name()?;
            let alias = if self.eat_word("as") { self.module_name()? } else { n.clone() };
            out.push((n, alias));
            if !self.is("}") {
                self.expect(",")?;
            }
        }
        Ok(out)
    }

    /// After `import`: the bindings and the specifier.
    fn import_decl(&mut self) -> R<Stmt> {
        if let Tok::Str(_) = self.peek() {
            let spec = self.specifier()?;
            self.semi()?;
            return Ok(Stmt::Import(spec, Vec::new()));
        }
        let mut names = Vec::new();
        if let Tok::Ident(n) = self.peek().clone() {
            if n != "from" || matches!(self.peek_at(1), Tok::Ident(w) if w == "from") {
                self.next();
                names.push(("default".into(), n.into()));
                self.eat(",");
            }
        }
        if self.eat("*") {
            if !self.eat_word("as") {
                return Err(format!("line {}: expected 'as'", self.line()));
            }
            names.push(("*".into(), self.ident()?));
        } else if self.is("{") {
            names.extend(self.name_list()?);
        }
        if !self.eat_word("from") {
            return Err(format!("line {}: expected 'from'", self.line()));
        }
        let spec = self.specifier()?;
        // Import attributes (`with { type: "json" }`) are read and ignored.
        if (self.is_word("with") || self.is_word("assert")) && !self.nl_before() {
            self.next();
            self.object()?;
        }
        self.semi()?;
        Ok(Stmt::Import(spec, names))
    }

    /// After `export`.
    fn export_decl(&mut self) -> R<Stmt> {
        let e = if self.eat_word("default") {
            let is_fn = self.is_word("function") || (self.is_word("async") && matches!(self.peek_at(1), Tok::Ident(w) if w == "function"));
            if is_fn {
                if self.eat_word("async") {
                    self.next_async = true;
                }
                self.next();
                self.next_gen = self.eat("*");
                let name: Rc<str> = match self.peek().clone() {
                    Tok::Ident(n) if !self.is("(") => {
                        self.next();
                        n.into()
                    }
                    _ => "default".into(),
                };
                let f = self.func_rest(Some(name.clone()))?;
                Export::Decl(Stmt::Func(f), vec![(name, "default".into())])
            } else if self.is_word("class") {
                self.next();
                let name: Rc<str> = match self.peek().clone() {
                    Tok::Ident(n) if n != "extends" => {
                        self.next();
                        n.into()
                    }
                    _ => "default".into(),
                };
                let (sup, members) = self.class_rest()?;
                Export::Decl(Stmt::Class(name.clone(), sup, members), vec![(name, "default".into())])
            } else {
                let v = self.assign()?;
                self.semi()?;
                Export::Default(v)
            }
        } else if self.eat("*") {
            let alias = if self.eat_word("as") { Some(self.module_name()?) } else { None };
            if !self.eat_word("from") {
                return Err(format!("line {}: expected 'from'", self.line()));
            }
            let spec = self.specifier()?;
            self.semi()?;
            match alias {
                Some(a) => Export::From(spec, vec![("*".into(), a)]),
                None => Export::All(spec),
            }
        } else if self.is("{") {
            let names = self.name_list()?;
            if self.eat_word("from") {
                let spec = self.specifier()?;
                self.semi()?;
                Export::From(spec, names)
            } else {
                self.semi()?;
                Export::Names(names)
            }
        } else {
            let s = self.stmt()?;
            let mut names = Vec::new();
            match &s {
                Stmt::Var(_, decls) => {
                    for (p, _) in decls {
                        let mut ns = Vec::new();
                        pattern_names(p, &mut ns);
                        names.extend(ns.into_iter().map(|n| (n.clone(), n)));
                    }
                }
                Stmt::Func(f) => names.extend(f.name.clone().map(|n| (n.clone(), n))),
                Stmt::Class(n, ..) => names.push((n.clone(), n.clone())),
                _ => return Err(format!("line {}: unexpected export", self.line())),
            }
            Export::Decl(s, names)
        };
        Ok(Stmt::Export(Box::new(e)))
    }

    fn var_decl(&mut self) -> R<Stmt> {
        let kind = match self.next() {
            Tok::Ident(k) if k == "var" => "var",
            Tok::Ident(k) if k == "let" => "let",
            _ => "const",
        };
        let mut decls = Vec::new();
        loop {
            let target = self.binding_target()?;
            let init = if self.eat("=") { Some(self.assign()?) } else { None };
            decls.push((target, init));
            if !self.eat(",") {
                break;
            }
        }
        Ok(Stmt::Var(kind, decls))
    }

    /// A name or a destructuring pattern.
    fn binding_target(&mut self) -> R<Expr> {
        if self.is("[") || self.is("{") {
            let e = self.primary()?;
            to_pattern(e).ok_or_else(|| format!("line {}: bad destructuring pattern", self.line()))
        } else {
            Ok(Expr::Ident(self.ident()?))
        }
    }

    fn for_stmt(&mut self) -> R<Stmt> {
        self.next();
        let is_await = self.eat_word("await");
        // `for await (… of x)`: the iterable is marked, for the compiler.
        let mark = move |of: bool, iter: Expr| if of && is_await { Expr::Unary("for await", Box::new(iter)) } else { iter };
        self.expect("(")?;
        let mut init = None;
        if !self.is(";") {
            let is_decl = self.is_word("var") || self.is_word("const") || (self.is_word("let") && matches!(self.peek_at(1), Tok::Ident(_) | Tok::Punct("[") | Tok::Punct("{")));
            if is_decl {
                let kind = match self.next() {
                    Tok::Ident(k) if k == "var" => "var",
                    Tok::Ident(k) if k == "let" => "let",
                    _ => "const",
                };
                let target = self.binding_target()?;
                if self.is_word("of") || self.is_word("in") {
                    let of = self.is_word("of");
                    self.next();
                    let iter = if of { self.assign()? } else { self.expr()? };
                    self.expect(")")?;
                    return Ok(Stmt::ForIn(kind, target, of, mark(of, iter), Box::new(self.stmt()?)));
                }
                let mut decls = vec![(target, if self.eat("=") { Some(self.assign_no_in()?) } else { None })];
                while self.eat(",") {
                    let t = self.binding_target()?;
                    let i = if self.eat("=") { Some(self.assign_no_in()?) } else { None };
                    decls.push((t, i));
                }
                init = Some(Box::new(Stmt::Var(kind, decls)));
            } else if self.is_word("yield") {
                // `for (yield x; …)` in a generator.
                init = Some(Box::new(Stmt::Expr(self.expr()?)));
            } else {
                let e = self.unary_and_postfix()?;
                if self.is_word("of") || self.is_word("in") {
                    let of = self.is_word("of");
                    self.next();
                    let iter = self.expr()?;
                    self.expect(")")?;
                    let target = to_pattern(e).ok_or("bad for-in target")?;
                    return Ok(Stmt::ForIn("", target, of, mark(of, iter), Box::new(self.stmt()?)));
                }
                // Not a for-in after all: finish the expression from what was read.
                let e = self.continue_expr(e)?;
                init = Some(Box::new(Stmt::Expr(e)));
            }
        }
        self.expect(";")?;
        let test = if self.is(";") { None } else { Some(self.expr()?) };
        self.expect(";")?;
        let update = if self.is(")") { None } else { Some(self.expr()?) };
        self.expect(")")?;
        Ok(Stmt::For(init, test, update, Box::new(self.stmt()?)))
    }

    fn func_rest(&mut self, name: Option<Rc<str>>) -> R<Rc<Func>> {
        let (is_async, is_gen) = (std::mem::take(&mut self.next_async), std::mem::take(&mut self.next_gen));
        let outer = std::mem::replace(&mut self.in_gen, is_gen);
        let line = self.line().packed();
        let from = self.func_start(self.i);
        let r = (|| {
            self.expect("(")?;
            let params = self.params()?;
            let body = self.block()?;
            let src = self.span(from);
            Ok(Rc::new(Func { name, params, body, arrow: false, expr_body: false, is_async, is_gen, line, src }))
        })();
        self.in_gen = outer;
        r
    }

    fn params(&mut self) -> R<Vec<Expr>> {
        let mut params = Vec::new();
        while !self.eat(")") {
            if self.eat("...") {
                params.push(Expr::Rest(Box::new(self.binding_target()?)));
            } else {
                let t = self.binding_target()?;
                params.push(if self.eat("=") { Expr::Default(Box::new(t), Box::new(self.assign()?)) } else { t });
            }
            if !self.is(")") {
                self.expect(",")?;
            }
        }
        Ok(params)
    }

    fn class_rest(&mut self) -> R<(Option<Expr>, Vec<(Expr, Member, bool)>)> {
        let mut from = self.i;
        if from > 0 && matches!(&self.toks[from - 1].tok, Tok::Ident(w) if w != "class") {
            from -= 1;
        }
        if from > 0 && matches!(&self.toks[from - 1].tok, Tok::Ident(w) if w == "class") {
            from -= 1;
        }
        let sup = if self.eat_word("extends") { Some(self.unary_and_postfix()?) } else { None };
        self.expect("{")?;
        let mut members = Vec::new();
        while !self.eat("}") {
            if self.eat(";") {
                continue;
            }
            let is_static = self.is_word("static") && !matches!(self.peek_at(1), Tok::Punct("(" | "=" | ";" | "}"));
            if is_static {
                self.next();
                if self.is("{") {
                    // A static initialisation block.
                    let body = self.block()?;
                    members.push((Expr::Str("".into()), Member::StaticBlock(body), true));
                    continue;
                }
            }
            let mut accessor = None;
            for w in ["get", "set"] {
                if self.is_word(w) && !matches!(self.peek_at(1), Tok::Punct("(" | "=" | ";" | "}")) {
                    self.next();
                    accessor = Some(w);
                }
            }
            let mut is_async = false;
            if !matches!(self.peek_at(1), Tok::Punct("(" | "=" | ";" | "}")) {
                is_async = self.eat_word("async");
            }
            let is_gen = self.eat("*");
            let key = if self.eat("[") {
                let k = self.assign()?;
                self.expect("]")?;
                k
            } else {
                match self.next() {
                    Tok::Ident(n) => Expr::Str(n.into()),
                    Tok::Str(s) => Expr::Str(s.into()),
                    Tok::Num(n) => Expr::Str(crate::interp::num_to_string(n).into()),
                    Tok::BigInt(n) => Expr::Str(n.into()),
                    t => return Err(format!("line {}: unexpected {} in class", self.line(), describe(&t))),
                }
            };
            if self.is("(") {
                let name = if let Expr::Str(n) = &key { Some(n.clone()) } else { None };
                self.next_async = is_async;
                self.next_gen = is_gen;
                let f = self.func_rest(name)?;
                let m = match accessor {
                    Some("get") => Member::Get(f),
                    Some(_) => Member::Set(f),
                    None => Member::Method(f),
                };
                members.push((key, m, is_static));
            } else {
                let init = if self.eat("=") { Some(self.assign()?) } else { None };
                self.semi()?;
                members.push((key, Member::Field(init), is_static));
            }
        }
        // A class's text is the whole class, kept on its constructor (made
        // here when the class has none).
        let span = self.span(from);
        let has_ctor = members.iter().any(|(k, m, st)| !st && matches!(m, Member::Method(_)) && matches!(k, Expr::Str(n) if &**n == "constructor"));
        if !has_ctor {
            let body = if sup.is_some() {
                vec![Stmt::Expr(Expr::Call(Box::new(Expr::Ident("super".into())), vec![Expr::Spread(Box::new(Expr::Ident("arguments".into())))], false))]
            } else {
                Vec::new()
            };
            let line = self.line().packed();
            let f = Func { name: None, params: Vec::new(), body, arrow: false, expr_body: false, is_async: false, is_gen: false, line, src: None };
            members.push((Expr::Str("constructor".into()), Member::Method(Rc::new(f)), false));
        }
        for (k, m, st) in members.iter_mut() {
            if let (Expr::Str(n), Member::Method(f), false) = (&*k, m, *st) {
                if &**n == "constructor" {
                    if let Some(f) = Rc::get_mut(f) {
                        f.src = span.clone();
                    }
                }
            }
        }
        Ok((sup, members))
    }

    // ---------------------------------------------------------- expressions

    pub fn expr(&mut self) -> R<Expr> {
        let first = self.assign()?;
        if !self.is(",") {
            return Ok(first);
        }
        let mut list = vec![first];
        while self.eat(",") {
            list.push(self.assign()?);
        }
        Ok(Expr::Seq(list))
    }

    fn assign_no_in(&mut self) -> R<Expr> {
        self.assign()
    }

    fn continue_expr(&mut self, left: Expr) -> R<Expr> {
        let assigns = ["=", "+=", "-=", "*=", "/=", "%=", "**=", "<<=", ">>=", ">>>=", "&=", "|=", "^=", "&&=", "||=", "??="].iter().any(|o| self.is(o));
        let e = if assigns {
            self.assign_rest(left)?
        } else {
            let b = self.binary_from(left, 0)?;
            self.conditional_rest(b)?
        };
        if self.is(",") {
            let mut list = vec![e];
            while self.eat(",") {
                list.push(self.assign()?);
            }
            return Ok(Expr::Seq(list));
        }
        Ok(e)
    }

    fn is_arrow_ahead(&self) -> bool {
        // `(` ... `)` `=>` with balanced brackets.
        if !self.is("(") {
            return false;
        }
        let mut depth = 0;
        let mut k = self.i;
        while k < self.toks.len() {
            match &self.toks[k].tok {
                Tok::Punct("(") | Tok::Punct("[") | Tok::Punct("{") => depth += 1,
                Tok::Punct(")") | Tok::Punct("]") | Tok::Punct("}") => {
                    depth -= 1;
                    if depth == 0 {
                        return matches!(self.toks.get(k + 1).map(|t| &t.tok), Some(Tok::Punct("=>")));
                    }
                }
                Tok::Eof => return false,
                _ => {}
            }
            k += 1;
        }
        false
    }

    fn assign(&mut self) -> R<Expr> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("the script nests too deeply".into());
        }
        let r = self.assign_inner();
        self.depth -= 1;
        r
    }

    fn assign_inner(&mut self) -> R<Expr> {
        // Arrow functions: `x => ...`, `(a, b) => ...`, `async x => ...`.
        let mut is_async = false;
        if self.is_word("async") && !self.toks[self.i + 1].nl {
            let save = self.i;
            self.next();
            let arrow = (matches!(self.peek(), Tok::Ident(_)) && matches!(self.peek_at(1), Tok::Punct("=>"))) || self.is_arrow_ahead();
            if arrow {
                is_async = true;
            } else {
                self.i = save;
            }
        }
        if self.in_gen && self.is_word("yield") {
            self.next();
            let delegate = self.eat("*");
            let ends = self.nl_before() || matches!(self.peek(), Tok::Punct(")" | "]" | "}" | "," | ";" | ":") | Tok::Eof);
            let arg = if ends && !delegate { None } else { Some(Box::new(self.assign()?)) };
            return Ok(Expr::Yield(arg, delegate));
        }
        self.next_async = is_async;
        if let Tok::Ident(n) = self.peek().clone() {
            if matches!(self.peek_at(1), Tok::Punct("=>")) && !RESERVED.contains(&n.as_str()) {
                self.next();
                self.next();
                return self.arrow_body(vec![Expr::Ident(n.into())]);
            }
        }
        if self.is_arrow_ahead() {
            self.next();
            // (Default values in the parameters are expressions of their own: they reset next_async.)
            let params = self.params()?;
            self.expect("=>")?;
            self.next_async = is_async;
            return self.arrow_body(params);
        }
        self.next_async = false;
        let left = self.conditional()?;
        self.assign_rest(left)
    }

    fn assign_rest(&mut self, left: Expr) -> R<Expr> {
        let ops = ["=", "+=", "-=", "*=", "/=", "%=", "**=", "<<=", ">>=", ">>>=", "&=", "|=", "^=", "&&=", "||=", "??="];
        let Some(op) = ops.iter().find(|o| self.is(o)).copied() else {
            // A conditional or binary expression may continue after a parsed prefix.
            return Ok(left);
        };
        self.next();
        let target = if op == "=" { to_pattern(left).ok_or(format!("line {}: can't assign to that", self.line()))? } else { left };
        if !matches!(target, Expr::Ident(_) | Expr::Member(..) | Expr::ArrayPat(_) | Expr::ObjectPat(_)) {
            return Err(format!("line {}: can't assign to that", self.line()));
        }
        Ok(Expr::Assign(intern(op), Box::new(target), Box::new(self.assign()?)))
    }

    /// Where an arrow function starts: walking back from its `=>` over the
    /// parameters (one name, or a bracketed list) and `async`.
    fn arrow_start(&self) -> Option<usize> {
        let arrow = (0..=self.i.min(self.toks.len() - 1)).rev().take(2).find(|&j| matches!(self.toks[j].tok, Tok::Punct("=>")))?;
        let mut j = arrow.checked_sub(1)?;
        if matches!(self.toks[j].tok, Tok::Punct(")")) {
            let mut depth = 0;
            loop {
                match self.toks[j].tok {
                    Tok::Punct(")") => depth += 1,
                    Tok::Punct("(") => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                j = j.checked_sub(1)?;
            }
        }
        if j > 0 && matches!(&self.toks[j - 1].tok, Tok::Ident(w) if w == "async") {
            j -= 1;
        }
        Some(j)
    }

    fn arrow_body(&mut self, params: Vec<Expr>) -> R<Expr> {
        let is_async = std::mem::take(&mut self.next_async);
        let outer = std::mem::replace(&mut self.in_gen, false);
        let line = self.line().packed();
        let from = self.arrow_start();
        let r = (|| {
            if self.is("{") {
                let body = self.block()?;
                let src = from.and_then(|f| self.span(f));
                Ok(Expr::Func(Rc::new(Func { name: None, params, body, arrow: true, expr_body: false, is_async, is_gen: false, line, src })))
            } else {
                let e = self.assign()?;
                let src = from.and_then(|f| self.span(f));
                Ok(Expr::Func(Rc::new(Func { name: None, params, body: vec![Stmt::Return(Some(e))], arrow: true, expr_body: true, is_async, is_gen: false, line, src })))
            }
        })();
        self.in_gen = outer;
        r
    }

    fn conditional(&mut self) -> R<Expr> {
        let c = self.binary(0)?;
        self.conditional_rest(c)
    }

    fn conditional_rest(&mut self, c: Expr) -> R<Expr> {
        if self.eat("?") {
            let a = self.assign()?;
            self.expect(":")?;
            let b = self.assign()?;
            return Ok(Expr::Cond(Box::new(c), Box::new(a), Box::new(b)));
        }
        Ok(c)
    }

    fn binary(&mut self, min: u8) -> R<Expr> {
        let left = self.unary_and_postfix()?;
        self.binary_from(left, min)
    }

    fn binary_from(&mut self, mut left: Expr, min: u8) -> R<Expr> {
        loop {
            let op = match self.peek() {
                Tok::Punct(p) => *p,
                Tok::Ident(w) if w == "instanceof" => "instanceof",
                Tok::Ident(w) if w == "in" => "in",
                _ => break,
            };
            let Some(prec) = binary_prec(op) else { break };
            if prec <= min && !(op == "**" && prec == min) {
                break;
            }
            self.next();
            // `**` is right-associative.
            let right = if op == "**" { self.binary(prec - 1)? } else { self.binary(prec)? };
            left = if matches!(op, "&&" | "||" | "??") { Expr::Logical(op, Box::new(left), Box::new(right)) } else { Expr::Binary(op, Box::new(left), Box::new(right)) };
        }
        Ok(left)
    }

    fn unary_and_postfix(&mut self) -> R<Expr> {
        let op = match self.peek() {
            Tok::Punct(p @ ("!" | "-" | "+" | "~")) => Some(*p),
            Tok::Ident(w) if w == "typeof" || w == "void" || w == "delete" => Some(intern(w)),
            Tok::Ident(w) if w == "await" && !matches!(self.peek_at(1), Tok::Punct(")" | "," | ";" | "=" | "." | "]" | "}" | ":")) => {
                self.next();
                let e = self.unary_and_postfix()?;
                return Ok(Expr::Await(Box::new(e)));
            }
            _ => None,
        };
        if let Some(op) = op {
            self.next();
            let e = self.unary_and_postfix()?;
            return Ok(Expr::Unary(op, Box::new(e)));
        }
        if self.is("++") || self.is("--") {
            let op = if self.eat("++") { "++" } else {
                self.next();
                "--"
            };
            let e = self.unary_and_postfix()?;
            return Ok(Expr::Update(op, true, Box::new(e)));
        }
        let e = self.call_member()?;
        if (self.is("++") || self.is("--")) && !self.nl_before() {
            let op = if self.eat("++") { "++" } else {
                self.next();
                "--"
            };
            return Ok(Expr::Update(op, false, Box::new(e)));
        }
        Ok(e)
    }

    fn args(&mut self) -> R<Vec<Expr>> {
        let mut args = Vec::new();
        while !self.eat(")") {
            if self.eat("...") {
                args.push(Expr::Spread(Box::new(self.assign()?)));
            } else {
                args.push(self.assign()?);
            }
            if !self.is(")") {
                self.expect(",")?;
            }
        }
        Ok(args)
    }

    fn call_member(&mut self) -> R<Expr> {
        let mut e = if self.eat_word("new") {
            if self.eat(".") {
                self.prop_name()?; // new.target
                Expr::NewTarget
            } else {
                let callee = self.member_only()?;
                let args = if self.eat("(") { self.args()? } else { Vec::new() };
                Expr::New(Box::new(callee), args)
            }
        } else {
            self.primary()?
        };
        loop {
            if self.eat(".") {
                let n = self.prop_name()?;
                e = Expr::Member(Box::new(e), Box::new(Expr::Str(n)), false);
            } else if self.eat("?.") {
                if self.eat("(") {
                    e = Expr::Call(Box::new(e), self.args()?, true);
                } else if self.eat("[") {
                    let k = self.expr()?;
                    self.expect("]")?;
                    e = Expr::Member(Box::new(e), Box::new(k), true);
                } else {
                    let n = self.prop_name()?;
                    e = Expr::Member(Box::new(e), Box::new(Expr::Str(n)), true);
                }
            } else if self.eat("[") {
                let k = self.expr()?;
                self.expect("]")?;
                e = Expr::Member(Box::new(e), Box::new(k), false);
            } else if self.eat("(") {
                e = Expr::Call(Box::new(e), self.args()?, false);
            } else if matches!(self.peek(), Tok::Template(..)) {
                // A tagged template: called with the pieces and the values.
                let Tok::Template(t) = self.next() else { unreachable!() };
                let (strs, exprs, raws) = *t;
                // The strings array carries `.raw`, the source text of each piece.
                let pieces = Expr::Array(strs.iter().map(|s| Expr::Str(s.as_str().into())).collect());
                let raw_pieces = Expr::Array(raws.iter().map(|s| Expr::Str(s.as_str().into())).collect());
                let raw = Expr::Object(vec![Prop::KeyValue(Expr::Str("raw".into()), raw_pieces)]);
                let assign = Expr::Member(Box::new(Expr::Ident("Object".into())), Box::new(Expr::Str("assign".into())), false);
                let parts = Expr::Call(Box::new(assign), vec![pieces, raw], false);
                let mut args = vec![parts];
                for src in exprs {
                    args.push(self.sub_expr(src)?);
                }
                e = Expr::Call(Box::new(e), args, false);
            } else {
                return Ok(e);
            }
        }
    }

    /// The callee of `new`: member accesses, but no calls.
    fn member_only(&mut self) -> R<Expr> {
        let mut e = if self.eat_word("new") {
            let callee = self.member_only()?;
            let args = if self.eat("(") { self.args()? } else { Vec::new() };
            Expr::New(Box::new(callee), args)
        } else {
            self.primary()?
        };
        loop {
            if self.eat(".") {
                let n = self.prop_name()?;
                e = Expr::Member(Box::new(e), Box::new(Expr::Str(n)), false);
            } else if self.eat("[") {
                let k = self.expr()?;
                self.expect("]")?;
                e = Expr::Member(Box::new(e), Box::new(k), false);
            } else {
                return Ok(e);
            }
        }
    }

    fn primary(&mut self) -> R<Expr> {
        let line = self.line();
        match self.next() {
            Tok::Num(n) => Ok(Expr::Num(n)),
            Tok::BigInt(n) => Ok(Expr::BigInt(n.into())),
            Tok::Str(s) => Ok(Expr::Str(s.into())),
            Tok::Template(t) => {
                let (strs, exprs, _) = *t;
                let mut es = Vec::new();
                for src in exprs {
                    es.push(self.sub_expr(src)?);
                }
                Ok(Expr::Template(strs, es))
            }
            Tok::Punct("(") => {
                let e = self.expr()?;
                self.expect(")")?;
                Ok(e)
            }
            Tok::Punct("[") => {
                let mut items = Vec::new();
                while !self.eat("]") {
                    if self.is(",") {
                        self.next();
                        items.push(Expr::Undefined); // a hole
                        continue;
                    }
                    if self.eat("...") {
                        items.push(Expr::Spread(Box::new(self.assign()?)));
                    } else {
                        items.push(self.assign()?);
                    }
                    if !self.is("]") {
                        self.expect(",")?;
                    }
                }
                Ok(Expr::Array(items))
            }
            Tok::Punct("{") => self.object(),
            Tok::Regex(r) => Ok(Expr::Regex(r.0.into(), r.1.into())),
            Tok::Ident(w) => match w.as_str() {
                "true" => Ok(Expr::Bool(true)),
                "false" => Ok(Expr::Bool(false)),
                "null" => Ok(Expr::Null),
                "undefined" => Ok(Expr::Undefined),
                "this" => Ok(Expr::This),
                "import" => {
                    if self.eat(".") {
                        let w = self.prop_name()?;
                        if &*w != "meta" {
                            return Err(format!("line {line}: unexpected import.{w}"));
                        }
                        return Ok(Expr::ImportMeta);
                    }
                    self.expect("(")?;
                    let spec = self.assign()?;
                    // A second argument (import options) is read and ignored.
                    if self.eat(",") && !self.is(")") {
                        self.assign()?;
                        self.eat(",");
                    }
                    self.expect(")")?;
                    Ok(Expr::Import(Box::new(spec)))
                }
                "function" => {
                    self.next_gen = self.eat("*");
                    let name = if let Tok::Ident(n) = self.peek() {
                        if !self.is("(") {
                            let n: Rc<str> = n.as_str().into();
                            self.next();
                            Some(n)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    Ok(Expr::Func(self.func_rest(name)?))
                }
                "async" if self.is_word("function") => {
                    self.next();
                    self.next_async = true;
                    self.primary_after_function()
                }
                "class" => {
                    let name: Rc<str> = if let Tok::Ident(n) = self.peek().clone() {
                        if n != "extends" {
                            self.next();
                            n.into()
                        } else {
                            "".into()
                        }
                    } else {
                        "".into()
                    };
                    let (sup, members) = self.class_rest()?;
                    // A class expression: a function made by a one-statement program.
                    Ok(Expr::Call(
                        Box::new(Expr::Func(Rc::new(Func {
                            name: None,
                            params: vec![],
                            body: vec![Stmt::Class(if name.is_empty() { "_class".into() } else { name.clone() }, sup, members), Stmt::Return(Some(Expr::Ident(if name.is_empty() { "_class".into() } else { name })))],
                            arrow: true,
                            expr_body: false,
                            is_async: false,
                            is_gen: false,
                            line: 0,
                            src: None,
                        }))),
                        vec![],
                        false,
                    ))
                }
                w if RESERVED.contains(&w) => Err(format!("line {line}: unexpected '{w}'")),
                // `#x in o`, the brand check.
                w if w.starts_with("\0#") => Ok(Expr::Str(w.into())),
                _ => Ok(Expr::Ident(w.into())),
            },
            t => Err(format!("line {line}: unexpected {}", describe(&t))),
        }
    }

    fn primary_after_function(&mut self) -> R<Expr> {
        self.next_gen = self.eat("*");
        let name = match self.peek().clone() {
            Tok::Ident(n) => {
                self.next();
                Some(n.into())
            }
            _ => None,
        };
        Ok(Expr::Func(self.func_rest(name)?))
    }

    fn object(&mut self) -> R<Expr> {
        let mut props = Vec::new();
        while !self.eat("}") {
            if self.eat("...") {
                props.push(Prop::Spread(self.assign()?));
            } else {
                let mut get_set = None;
                if (self.is_word("get") || self.is_word("set")) && !matches!(self.peek_at(1), Tok::Punct(":" | "(" | "," | "}")) {
                    get_set = Some(self.is_word("get"));
                    self.next();
                }
                let mut is_async = false;
                if self.is_word("async") && !matches!(self.peek_at(1), Tok::Punct(":" | "(" | "," | "}")) {
                    self.next();
                    is_async = true;
                }
                let is_gen = self.eat("*");
                let (key, shorthand) = if self.eat("[") {
                    let k = self.assign()?;
                    self.expect("]")?;
                    (k, None)
                } else {
                    match self.next() {
                        Tok::Ident(n) => (Expr::Str(n.as_str().into()), Some(n)),
                        Tok::Str(s) => (Expr::Str(s.into()), None),
                        Tok::Num(n) => (Expr::Str(crate::interp::num_to_string(n).into()), None),
                        Tok::BigInt(n) => (Expr::Str(n.into()), None),
                        t => return Err(format!("line {}: unexpected {} in object", self.line(), describe(&t))),
                    }
                };
                if let Some(getter) = get_set {
                    let f = self.func_rest(None)?;
                    props.push(if getter { Prop::Getter(key, f) } else { Prop::Setter(key, f) });
                } else if self.is("(") {
                    self.next_async = is_async;
                    self.next_gen = is_gen;
                    // A method is named after its key (by the compiler), but doesn't see that name.
                    props.push(Prop::KeyValue(key, Expr::Func(self.func_rest(None)?)));
                } else if self.eat(":") {
                    props.push(Prop::KeyValue(key, self.assign()?));
                } else if let Some(n) = shorthand {
                    // `{ a }`, or `{ a = 1 }` in a pattern.
                    if self.eat("=") {
                        let d = self.assign()?;
                        props.push(Prop::KeyValue(key, Expr::Default(Box::new(Expr::Ident(n.into())), Box::new(d))));
                    } else {
                        props.push(Prop::KeyValue(key, Expr::Ident(n.into())));
                    }
                } else {
                    return Err(format!("line {}: expected ':' in object", self.line()));
                }
            }
            if !self.is("}") {
                self.expect(",")?;
            }
        }
        Ok(Expr::Object(props))
    }
}

/// Reads an array or object literal as a destructuring pattern.
fn to_pattern(e: Expr) -> Option<Expr> {
    Some(match e {
        Expr::Ident(_) | Expr::Member(..) | Expr::ArrayPat(_) | Expr::ObjectPat(_) => e,
        Expr::Array(items) => Expr::ArrayPat(
            items
                .into_iter()
                .map(|it| match it {
                    Expr::Undefined => Some(None),
                    Expr::Spread(t) => to_pattern(*t).map(|t| Some(Expr::Rest(Box::new(t)))),
                    other => to_pattern(other).map(Some),
                })
                .collect::<Option<Vec<_>>>()?,
        ),
        Expr::Object(props) => Expr::ObjectPat(
            props
                .into_iter()
                .map(|p| match p {
                    Prop::KeyValue(k, v) => to_pattern(v).map(|v| (k, v)),
                    Prop::Spread(t) => to_pattern(t).map(|t| (Expr::Undefined, Expr::Rest(Box::new(t)))),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?,
        ),
        Expr::Assign("=", t, d) => Expr::Default(Box::new(to_pattern(*t)?), d),
        Expr::Default(t, d) => Expr::Default(Box::new(to_pattern(*t)?), d),
        _ => return None,
    })
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::Num(n) => format!("number {n}"),
        Tok::BigInt(n) => format!("BigInt {n}n"),
        Tok::Str(_) => "a string".into(),
        Tok::Template(..) => "a template".into(),
        Tok::Ident(w) => format!("'{w}'"),
        Tok::Punct(p) => format!("'{p}'"),
        Tok::Regex(..) => "a regular expression".into(),
        Tok::Eof => "the end of the script".into(),
    }
}

/// How deep statements and expressions may nest (a thread that runs scripts has the stack
/// for it; bundlers write long chains of `a ? b : c ? …`, each inside the last).
const MAX_DEPTH: u32 = 3000;

pub fn parse(src: &str) -> R<Vec<Stmt>> {
    Parser::new(src)?.program()
}

/// Parses a module: `import` and `export` declarations are allowed at its top.
pub fn parse_module(src: &str) -> R<Vec<Stmt>> {
    let mut p = Parser::new(src)?;
    p.module = true;
    p.program()
}

/// The names a pattern binds.
pub fn pattern_names(p: &Expr, out: &mut Vec<Rc<str>>) {
    match p {
        Expr::Ident(n) => out.push(n.clone()),
        Expr::Default(t, _) | Expr::Rest(t) => pattern_names(t, out),
        Expr::ArrayPat(items) => items.iter().flatten().for_each(|i| pattern_names(i, out)),
        Expr::ObjectPat(props) => props.iter().for_each(|(_, v)| pattern_names(v, out)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn punctuators_match_the_list() {
        // Every run of punctuator characters finds what the first match in PUNCTS would.
        let chars: Vec<u8> = "{}()[];,~:.<>=!+-*/%^&|?ab".bytes().collect();
        let n = chars.len();
        for k in 0..n * n * n * n {
            let s = [chars[k % n], chars[k / n % n], chars[k / n / n % n], chars[k / n / n / n % n]];
            let slow = PUNCTS.iter().find(|p| p.len() <= s.len() && p.bytes().zip(s.iter()).all(|(a, b)| a == *b)).copied();
            assert_eq!(punct_at(&s, 0), slow, "{s:?}");
            assert_eq!(punct_at(&s[..2], 0), PUNCTS.iter().find(|p| p.len() <= 2 && p.bytes().zip(s[..2].iter()).all(|(a, b)| a == *b)).copied(), "{s:?}");
        }
    }
}
