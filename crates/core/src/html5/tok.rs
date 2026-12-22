//! The HTML tokenizer, as the WHATWG HTML standard describes it (13.2.5):
//! every state, character references included, over UTF-8 text whose
//! newlines are already normalized. The tree builder drives it, switching
//! its state for raw text elements and telling it when CDATA is allowed.

use crate::entities;

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Doctype { name: Option<String>, public_id: Option<String>, system_id: Option<String>, force_quirks: bool },
    Start { name: String, attrs: Vec<(String, String)>, self_closing: bool },
    End { name: String },
    Comment(String),
    /// `<?target data>`.
    Pi { target: String, data: String },
    /// A run of characters (never empty).
    Chars(String),
    Eof,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Data,
    Rcdata,
    Rawtext,
    ScriptData,
    Plaintext,
    TagOpen,
    EndTagOpen,
    TagName,
    RcdataLt,
    RcdataEndOpen,
    RcdataEndName,
    RawtextLt,
    RawtextEndOpen,
    RawtextEndName,
    ScriptLt,
    ScriptEndOpen,
    ScriptEndName,
    ScriptEscapeStart,
    ScriptEscapeStartDash,
    ScriptEscaped,
    ScriptEscapedDash,
    ScriptEscapedDashDash,
    ScriptEscapedLt,
    ScriptEscapedEndOpen,
    ScriptEscapedEndName,
    ScriptDoubleEscapeStart,
    ScriptDoubleEscaped,
    ScriptDoubleEscapedDash,
    ScriptDoubleEscapedDashDash,
    ScriptDoubleEscapedLt,
    ScriptDoubleEscapeEnd,
    BeforeAttrName,
    AttrName,
    AfterAttrName,
    BeforeAttrValue,
    AttrValueDouble,
    AttrValueSingle,
    AttrValueUnquoted,
    AfterAttrValueQuoted,
    SelfClosingStartTag,
    BogusComment,
    MarkupDeclarationOpen,
    CommentStart,
    CommentStartDash,
    Comment,
    CommentLt,
    CommentLtBang,
    CommentLtBangDash,
    CommentLtBangDashDash,
    CommentEndDash,
    CommentEnd,
    CommentEndBang,
    Doctype,
    BeforeDoctypeName,
    DoctypeName,
    AfterDoctypeName,
    AfterDoctypePublicKeyword,
    BeforeDoctypePublicId,
    DoctypePublicIdDouble,
    DoctypePublicIdSingle,
    AfterDoctypePublicId,
    BetweenDoctypeIds,
    AfterDoctypeSystemKeyword,
    BeforeDoctypeSystemId,
    DoctypeSystemIdDouble,
    DoctypeSystemIdSingle,
    AfterDoctypeSystemId,
    BogusDoctype,
    Cdata,
    CdataBracket,
    CdataEnd,
}

pub struct Tokenizer<'a> {
    src: &'a str,
    pos: usize,
    pub state: State,
    /// Where an attribute value or tag name state returns to after `&`.
    return_state: State,
    /// The last start tag's name, for "appropriate end tag" checks.
    pub last_start: String,
    /// Set by the tree builder: the adjusted current node is foreign, so
    /// `<![CDATA[` starts a CDATA section.
    pub cdata_ok: bool,
    // The token being built.
    tag_name: String,
    tag_end: bool,
    self_closing: bool,
    attrs: Vec<(String, String)>,
    attr_name: String,
    attr_value: String,
    comment: String,
    doctype: (Option<String>, Option<String>, Option<String>, bool),
    /// Text that might yet be an end tag (`</` + letters in raw text).
    temp: String,
    /// Characters waiting to go out as one token.
    chars: String,
    pending: std::collections::VecDeque<Token>,
    eof_sent: bool,
}

fn is_ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0c' | ' ')
}

impl<'a> Tokenizer<'a> {
    pub fn new(src: &'a str) -> Self {
        Tokenizer {
            src,
            pos: 0,
            state: State::Data,
            return_state: State::Data,
            last_start: String::new(),
            cdata_ok: false,
            tag_name: String::new(),
            tag_end: false,
            self_closing: false,
            attrs: Vec::new(),
            attr_name: String::new(),
            attr_value: String::new(),
            comment: String::new(),
            doctype: (None, None, None, false),
            temp: String::new(),
            chars: String::new(),
            pending: std::collections::VecDeque::new(),
            eof_sent: false,
        }
    }

    fn peek(&self) -> Option<char> {
        let b = *self.src.as_bytes().get(self.pos)?;
        if b < 0x80 {
            Some(b as char)
        } else {
            self.src[self.pos..].chars().next()
        }
    }

    fn adv(&mut self, c: char) {
        self.pos += c.len_utf8();
    }

    /// Consumes `s` if the input continues with it (ASCII case-insensitively when asked).
    fn eat(&mut self, s: &str, ci: bool) -> bool {
        let rest = &self.src.as_bytes()[self.pos..];
        if rest.len() >= s.len() && (if ci { rest[..s.len()].eq_ignore_ascii_case(s.as_bytes()) } else { &rest[..s.len()] == s.as_bytes() }) {
            self.pos += s.len();
            true
        } else {
            false
        }
    }

    fn emit_chars(&mut self) {
        if !self.chars.is_empty() {
            let t = std::mem::take(&mut self.chars);
            self.pending.push_back(Token::Chars(t));
        }
    }

    fn emit(&mut self, t: Token) {
        self.emit_chars();
        self.pending.push_back(t);
    }

    fn start_tag(&mut self, end: bool) {
        self.tag_name.clear();
        self.tag_end = end;
        self.self_closing = false;
        self.attrs.clear();
    }

    fn start_attr(&mut self) {
        self.finish_attr();
        self.attr_name.clear();
        self.attr_value.clear();
    }

    /// Adds the attribute being read (the first of a name wins).
    fn finish_attr(&mut self) {
        if !self.attr_name.is_empty() {
            let name = std::mem::take(&mut self.attr_name);
            let value = std::mem::take(&mut self.attr_value);
            if !self.attrs.iter().any(|(n, _)| *n == name) {
                self.attrs.push((name, value));
            }
        }
    }

    fn emit_tag(&mut self) {
        self.finish_attr();
        let name = std::mem::take(&mut self.tag_name);
        if self.tag_end {
            self.emit(Token::End { name });
        } else {
            self.last_start.clear();
            self.last_start.push_str(&name);
            let attrs = std::mem::take(&mut self.attrs);
            self.emit(Token::Start { name, attrs, self_closing: self.self_closing });
        }
        self.state = State::Data;
    }

    fn emit_comment(&mut self) {
        let c = std::mem::take(&mut self.comment);
        self.emit(Token::Comment(c));
    }

    /// At the `?` of `<?`: reads a processing instruction, `<?target data>`
    /// (a trailing `?` before the `>` is not data). The target is an ASCII
    /// letter or `_`, then letters, digits, `-` and `_`, and not one starting
    /// with `xml`. Answers false for anything else, which is a bogus comment;
    /// one cut off by the end of the input is dropped.
    fn processing_instruction(&mut self) -> bool {
        let b = self.src.as_bytes();
        let start = self.pos + 1;
        let Some(&first) = b.get(start) else {
            self.pos = b.len();
            self.state = State::Data;
            return true;
        };
        if !(first.is_ascii_alphabetic() || first == b'_') {
            return false;
        }
        let name_ok = |c: u8| c.is_ascii_alphanumeric() || c == b'-' || c == b'_';
        let end = start + b[start..].iter().take_while(|&&c| name_ok(c)).count();
        match b.get(end) {
            None => {}
            Some(&c) if c == b'?' || c == b'>' || matches!(c, b'\t' | b'\n' | b'\x0c' | b' ') => {
                if b[start..end].len() >= 3 && b[start..start + 3].eq_ignore_ascii_case(b"xml") {
                    return false;
                }
            }
            Some(_) => return false,
        }
        let data_start = end + b[end..].iter().take_while(|&&c| matches!(c, b'\t' | b'\n' | b'\x0c' | b' ')).count();
        let Some(gt) = b[data_start..].iter().position(|&c| c == b'>').map(|i| data_start + i) else {
            self.pos = b.len();
            self.state = State::Data;
            return true;
        };
        let target = self.src[start..end].to_string();
        let raw = &self.src[data_start..gt];
        let data = raw.strip_suffix('?').unwrap_or(raw).replace('\0', "\u{fffd}");
        self.pos = gt + 1;
        self.state = State::Data;
        self.emit(Token::Pi { target, data });
        true
    }

    fn emit_doctype(&mut self) {
        let (name, public_id, system_id, force_quirks) = std::mem::replace(&mut self.doctype, (None, None, None, false));
        self.emit(Token::Doctype { name, public_id, system_id, force_quirks });
    }

    fn appropriate_end(&self) -> bool {
        !self.last_start.is_empty() && self.tag_name == self.last_start
    }

    /// The next token.
    pub fn next(&mut self) -> Token {
        loop {
            if let Some(t) = self.pending.pop_front() {
                return t;
            }
            if self.eof_sent {
                return Token::Eof;
            }
            self.step();
        }
    }

    /// Text up to the next byte in `stops` (all ASCII), appended to the
    /// characters waiting to be emitted; NULs become `nul` when given.
    fn run(&mut self, stops: &[u8]) {
        let b = self.src.as_bytes();
        let start = self.pos;
        let mut i = start;
        while i < b.len() && !stops.contains(&b[i]) {
            i += 1;
        }
        self.chars.push_str(&self.src[start..i]);
        self.pos = i;
    }

    fn step(&mut self) {
        use State::*;
        let c = self.peek();
        match self.state {
            Data => match c {
                Some('&') => {
                    self.adv('&');
                    self.return_state = Data;
                    self.char_ref(false);
                }
                Some('<') => {
                    self.adv('<');
                    self.state = TagOpen;
                }
                Some('\0') => {
                    self.adv('\0');
                    self.chars.push('\0');
                }
                Some(_) => self.run(b"&<\0"),
                None => self.eof(),
            },
            Rcdata => match c {
                Some('&') => {
                    self.adv('&');
                    self.return_state = Rcdata;
                    self.char_ref(false);
                }
                Some('<') => {
                    self.adv('<');
                    self.state = RcdataLt;
                }
                Some('\0') => {
                    self.adv('\0');
                    self.chars.push('\u{fffd}');
                }
                Some(_) => self.run(b"&<\0"),
                None => self.eof(),
            },
            Rawtext | ScriptData => match c {
                Some('<') => {
                    self.adv('<');
                    self.state = if self.state == Rawtext { RawtextLt } else { ScriptLt };
                }
                Some('\0') => {
                    self.adv('\0');
                    self.chars.push('\u{fffd}');
                }
                Some(_) => self.run(b"<\0"),
                None => self.eof(),
            },
            Plaintext => match c {
                Some('\0') => {
                    self.adv('\0');
                    self.chars.push('\u{fffd}');
                }
                Some(_) => self.run(b"\0"),
                None => self.eof(),
            },
            TagOpen => match c {
                Some('!') => {
                    self.adv('!');
                    self.state = MarkupDeclarationOpen;
                }
                Some('/') => {
                    self.adv('/');
                    self.state = EndTagOpen;
                }
                Some(c) if c.is_ascii_alphabetic() => {
                    self.start_tag(false);
                    self.state = TagName;
                }
                Some('?') => {
                    if !self.processing_instruction() {
                        self.comment.clear();
                        self.state = BogusComment;
                    }
                }
                _ => {
                    self.chars.push('<');
                    self.state = Data;
                }
            },
            EndTagOpen => match c {
                Some(c) if c.is_ascii_alphabetic() => {
                    self.start_tag(true);
                    self.state = TagName;
                }
                Some('>') => {
                    self.adv('>');
                    self.state = Data;
                }
                None => {
                    self.chars.push_str("</");
                    self.eof();
                }
                Some(_) => {
                    self.comment.clear();
                    self.state = BogusComment;
                }
            },
            TagName => match c {
                Some(c) if is_ws(c) => {
                    self.adv(c);
                    self.state = BeforeAttrName;
                }
                Some('/') => {
                    self.adv('/');
                    self.state = SelfClosingStartTag;
                }
                Some('>') => {
                    self.adv('>');
                    self.emit_tag();
                }
                Some('\0') => {
                    self.adv('\0');
                    self.tag_name.push('\u{fffd}');
                }
                Some(c) => {
                    self.adv(c);
                    self.tag_name.push(c.to_ascii_lowercase());
                }
                None => self.eof(),
            },
            RcdataLt | RawtextLt | ScriptLt => {
                let (end_open, back) = match self.state {
                    RcdataLt => (RcdataEndOpen, Rcdata),
                    RawtextLt => (RawtextEndOpen, Rawtext),
                    _ => (ScriptEndOpen, ScriptData),
                };
                if c == Some('/') {
                    self.adv('/');
                    self.temp.clear();
                    self.state = end_open;
                } else if c == Some('!') && self.state == ScriptLt {
                    self.adv('!');
                    self.chars.push_str("<!");
                    self.state = ScriptEscapeStart;
                } else {
                    self.chars.push('<');
                    self.state = back;
                }
            }
            RcdataEndOpen | RawtextEndOpen | ScriptEndOpen | ScriptEscapedEndOpen => {
                let (name, back) = match self.state {
                    RcdataEndOpen => (RcdataEndName, Rcdata),
                    RawtextEndOpen => (RawtextEndName, Rawtext),
                    ScriptEndOpen => (ScriptEndName, ScriptData),
                    _ => (ScriptEscapedEndName, ScriptEscaped),
                };
                if c.is_some_and(|c| c.is_ascii_alphabetic()) {
                    self.start_tag(true);
                    self.state = name;
                } else {
                    self.chars.push_str("</");
                    self.state = back;
                }
            }
            RcdataEndName | RawtextEndName | ScriptEndName | ScriptEscapedEndName => {
                let back = match self.state {
                    RcdataEndName => Rcdata,
                    RawtextEndName => Rawtext,
                    ScriptEndName => ScriptData,
                    _ => ScriptEscaped,
                };
                match c {
                    Some(ch) if is_ws(ch) && self.appropriate_end() => {
                        self.adv(ch);
                        self.state = BeforeAttrName;
                    }
                    Some('/') if self.appropriate_end() => {
                        self.adv('/');
                        self.state = SelfClosingStartTag;
                    }
                    Some('>') if self.appropriate_end() => {
                        self.adv('>');
                        self.emit_tag();
                    }
                    Some(ch) if ch.is_ascii_alphabetic() => {
                        self.adv(ch);
                        self.tag_name.push(ch.to_ascii_lowercase());
                        self.temp.push(ch);
                    }
                    _ => {
                        self.chars.push_str("</");
                        let t = std::mem::take(&mut self.temp);
                        self.chars.push_str(&t);
                        self.state = back;
                    }
                }
            }
            ScriptEscapeStart | ScriptEscapeStartDash => {
                if c == Some('-') {
                    self.adv('-');
                    self.chars.push('-');
                    self.state = if self.state == ScriptEscapeStart { ScriptEscapeStartDash } else { ScriptEscapedDashDash };
                } else {
                    self.state = ScriptData;
                }
            }
            ScriptEscaped | ScriptDoubleEscaped => {
                let double = self.state == ScriptDoubleEscaped;
                match c {
                    Some('-') => {
                        self.adv('-');
                        self.chars.push('-');
                        self.state = if double { ScriptDoubleEscapedDash } else { ScriptEscapedDash };
                    }
                    Some('<') => {
                        self.adv('<');
                        if double {
                            self.chars.push('<');
                        }
                        self.state = if double { ScriptDoubleEscapedLt } else { ScriptEscapedLt };
                    }
                    Some('\0') => {
                        self.adv('\0');
                        self.chars.push('\u{fffd}');
                    }
                    Some(_) => self.run(b"-<\0"),
                    None => self.eof(),
                }
            }
            ScriptEscapedDash | ScriptDoubleEscapedDash => {
                let double = self.state == ScriptDoubleEscapedDash;
                match c {
                    Some('-') => {
                        self.adv('-');
                        self.chars.push('-');
                        self.state = if double { ScriptDoubleEscapedDashDash } else { ScriptEscapedDashDash };
                    }
                    Some('<') => {
                        self.adv('<');
                        if double {
                            self.chars.push('<');
                        }
                        self.state = if double { ScriptDoubleEscapedLt } else { ScriptEscapedLt };
                    }
                    Some(ch) => {
                        self.adv(ch);
                        self.chars.push(if ch == '\0' { '\u{fffd}' } else { ch });
                        self.state = if double { ScriptDoubleEscaped } else { ScriptEscaped };
                    }
                    None => self.eof(),
                }
            }
            ScriptEscapedDashDash | ScriptDoubleEscapedDashDash => {
                let double = self.state == ScriptDoubleEscapedDashDash;
                match c {
                    Some('-') => {
                        self.adv('-');
                        self.chars.push('-');
                    }
                    Some('<') => {
                        self.adv('<');
                        if double {
                            self.chars.push('<');
                        }
                        self.state = if double { ScriptDoubleEscapedLt } else { ScriptEscapedLt };
                    }
                    Some('>') => {
                        self.adv('>');
                        self.chars.push('>');
                        self.state = ScriptData;
                    }
                    Some(ch) => {
                        self.adv(ch);
                        self.chars.push(if ch == '\0' { '\u{fffd}' } else { ch });
                        self.state = if double { ScriptDoubleEscaped } else { ScriptEscaped };
                    }
                    None => self.eof(),
                }
            }
            ScriptEscapedLt => match c {
                Some('/') => {
                    self.adv('/');
                    self.temp.clear();
                    self.state = ScriptEscapedEndOpen;
                }
                Some(ch) if ch.is_ascii_alphabetic() => {
                    self.temp.clear();
                    self.chars.push('<');
                    self.state = ScriptDoubleEscapeStart;
                }
                _ => {
                    self.chars.push('<');
                    self.state = ScriptEscaped;
                }
            },
            ScriptDoubleEscapeStart | ScriptDoubleEscapeEnd => {
                let start = self.state == ScriptDoubleEscapeStart;
                match c {
                    Some(ch) if is_ws(ch) || ch == '/' || ch == '>' => {
                        self.adv(ch);
                        self.chars.push(ch);
                        let script = self.temp == "script";
                        self.state = match (start, script) {
                            (true, true) => ScriptDoubleEscaped,
                            (true, false) => ScriptEscaped,
                            (false, true) => ScriptEscaped,
                            (false, false) => ScriptDoubleEscaped,
                        };
                    }
                    Some(ch) if ch.is_ascii_alphabetic() => {
                        self.adv(ch);
                        self.temp.push(ch.to_ascii_lowercase());
                        self.chars.push(ch);
                    }
                    _ => self.state = if start { ScriptEscaped } else { ScriptDoubleEscaped },
                }
            }
            ScriptDoubleEscapedLt => {
                if c == Some('/') {
                    self.adv('/');
                    self.chars.push('/');
                    self.temp.clear();
                    self.state = ScriptDoubleEscapeEnd;
                } else {
                    self.state = ScriptDoubleEscaped;
                }
            }
            BeforeAttrName => match c {
                Some(ch) if is_ws(ch) => self.adv(ch),
                Some('/') | Some('>') | None => self.state = AfterAttrName,
                Some('=') => {
                    self.adv('=');
                    self.start_attr();
                    self.attr_name.push('=');
                    self.state = AttrName;
                }
                Some(_) => {
                    self.start_attr();
                    self.state = AttrName;
                }
            },
            AttrName => match c {
                Some(ch) if is_ws(ch) || ch == '/' || ch == '>' => self.state = AfterAttrName,
                None => self.state = AfterAttrName,
                Some('=') => {
                    self.adv('=');
                    self.state = BeforeAttrValue;
                }
                Some('\0') => {
                    self.adv('\0');
                    self.attr_name.push('\u{fffd}');
                }
                Some(ch) => {
                    self.adv(ch);
                    self.attr_name.push(ch.to_ascii_lowercase());
                }
            },
            AfterAttrName => match c {
                Some(ch) if is_ws(ch) => self.adv(ch),
                Some('/') => {
                    self.adv('/');
                    self.state = SelfClosingStartTag;
                }
                Some('=') => {
                    self.adv('=');
                    self.state = BeforeAttrValue;
                }
                Some('>') => {
                    self.adv('>');
                    self.emit_tag();
                }
                None => self.eof(),
                Some(_) => {
                    self.start_attr();
                    self.state = AttrName;
                }
            },
            BeforeAttrValue => match c {
                Some(ch) if is_ws(ch) => self.adv(ch),
                Some('"') => {
                    self.adv('"');
                    self.state = AttrValueDouble;
                }
                Some('\'') => {
                    self.adv('\'');
                    self.state = AttrValueSingle;
                }
                Some('>') => {
                    self.adv('>');
                    self.emit_tag();
                }
                _ => self.state = AttrValueUnquoted,
            },
            AttrValueDouble | AttrValueSingle => {
                let q = if self.state == AttrValueDouble { '"' } else { '\'' };
                match c {
                    Some(ch) if ch == q => {
                        self.adv(ch);
                        self.state = AfterAttrValueQuoted;
                    }
                    Some('&') => {
                        self.adv('&');
                        self.return_state = self.state;
                        self.char_ref(true);
                    }
                    Some('\0') => {
                        self.adv('\0');
                        self.attr_value.push('\u{fffd}');
                    }
                    Some(_) => {
                        let b = self.src.as_bytes();
                        let start = self.pos;
                        let mut i = start;
                        while i < b.len() && b[i] != q as u8 && b[i] != b'&' && b[i] != 0 {
                            i += 1;
                        }
                        self.attr_value.push_str(&self.src[start..i]);
                        self.pos = i;
                    }
                    None => self.eof(),
                }
            }
            AttrValueUnquoted => match c {
                Some(ch) if is_ws(ch) => {
                    self.adv(ch);
                    self.state = BeforeAttrName;
                }
                Some('&') => {
                    self.adv('&');
                    self.return_state = AttrValueUnquoted;
                    self.char_ref(true);
                }
                Some('>') => {
                    self.adv('>');
                    self.emit_tag();
                }
                Some('\0') => {
                    self.adv('\0');
                    self.attr_value.push('\u{fffd}');
                }
                Some(ch) => {
                    self.adv(ch);
                    self.attr_value.push(ch);
                }
                None => self.eof(),
            },
            AfterAttrValueQuoted => match c {
                Some(ch) if is_ws(ch) => {
                    self.adv(ch);
                    self.state = BeforeAttrName;
                }
                Some('/') => {
                    self.adv('/');
                    self.state = SelfClosingStartTag;
                }
                Some('>') => {
                    self.adv('>');
                    self.emit_tag();
                }
                None => self.eof(),
                Some(_) => self.state = BeforeAttrName,
            },
            SelfClosingStartTag => match c {
                Some('>') => {
                    self.adv('>');
                    self.self_closing = true;
                    self.emit_tag();
                }
                None => self.eof(),
                Some(_) => self.state = BeforeAttrName,
            },
            BogusComment => match c {
                Some('>') => {
                    self.adv('>');
                    self.emit_comment();
                    self.state = Data;
                }
                None => {
                    self.emit_comment();
                    self.eof();
                }
                Some('\0') => {
                    self.adv('\0');
                    self.comment.push('\u{fffd}');
                }
                Some(ch) => {
                    self.adv(ch);
                    self.comment.push(ch);
                }
            },
            MarkupDeclarationOpen => {
                if self.eat("--", false) {
                    self.comment.clear();
                    self.state = CommentStart;
                } else if self.eat("doctype", true) {
                    self.state = Doctype;
                } else if self.cdata_ok && self.eat("[CDATA[", false) {
                    self.state = Cdata;
                } else if self.eat("[CDATA[", false) {
                    self.comment.clear();
                    self.comment.push_str("[CDATA[");
                    self.state = BogusComment;
                } else {
                    self.comment.clear();
                    self.state = BogusComment;
                }
            }
            CommentStart => match c {
                Some('-') => {
                    self.adv('-');
                    self.state = CommentStartDash;
                }
                Some('>') => {
                    self.adv('>');
                    self.emit_comment();
                    self.state = Data;
                }
                _ => self.state = Comment,
            },
            CommentStartDash => match c {
                Some('-') => {
                    self.adv('-');
                    self.state = CommentEnd;
                }
                Some('>') => {
                    self.adv('>');
                    self.emit_comment();
                    self.state = Data;
                }
                None => {
                    self.emit_comment();
                    self.eof();
                }
                Some(_) => {
                    self.comment.push('-');
                    self.state = Comment;
                }
            },
            Comment => match c {
                Some('<') => {
                    self.adv('<');
                    self.comment.push('<');
                    self.state = CommentLt;
                }
                Some('-') => {
                    self.adv('-');
                    self.state = CommentEndDash;
                }
                Some('\0') => {
                    self.adv('\0');
                    self.comment.push('\u{fffd}');
                }
                None => {
                    self.emit_comment();
                    self.eof();
                }
                Some(_) => {
                    let b = self.src.as_bytes();
                    let start = self.pos;
                    let mut i = start;
                    while i < b.len() && !matches!(b[i], b'<' | b'-' | 0) {
                        i += 1;
                    }
                    self.comment.push_str(&self.src[start..i]);
                    self.pos = i;
                }
            },
            CommentLt => match c {
                Some('!') => {
                    self.adv('!');
                    self.comment.push('!');
                    self.state = CommentLtBang;
                }
                Some('<') => {
                    self.adv('<');
                    self.comment.push('<');
                }
                _ => self.state = Comment,
            },
            CommentLtBang => {
                if c == Some('-') {
                    self.adv('-');
                    self.state = CommentLtBangDash;
                } else {
                    self.state = Comment;
                }
            }
            CommentLtBangDash => {
                if c == Some('-') {
                    self.adv('-');
                    self.state = CommentLtBangDashDash;
                } else {
                    self.state = CommentEndDash;
                }
            }
            CommentLtBangDashDash => self.state = CommentEnd,
            CommentEndDash => match c {
                Some('-') => {
                    self.adv('-');
                    self.state = CommentEnd;
                }
                None => {
                    self.emit_comment();
                    self.eof();
                }
                Some(_) => {
                    self.comment.push('-');
                    self.state = Comment;
                }
            },
            CommentEnd => match c {
                Some('>') => {
                    self.adv('>');
                    self.emit_comment();
                    self.state = Data;
                }
                Some('!') => {
                    self.adv('!');
                    self.state = CommentEndBang;
                }
                Some('-') => {
                    self.adv('-');
                    self.comment.push('-');
                }
                None => {
                    self.emit_comment();
                    self.eof();
                }
                Some(_) => {
                    self.comment.push_str("--");
                    self.state = Comment;
                }
            },
            CommentEndBang => match c {
                Some('-') => {
                    self.adv('-');
                    self.comment.push_str("--!");
                    self.state = CommentEndDash;
                }
                Some('>') => {
                    self.adv('>');
                    self.emit_comment();
                    self.state = Data;
                }
                None => {
                    self.emit_comment();
                    self.eof();
                }
                Some(_) => {
                    self.comment.push_str("--!");
                    self.state = Comment;
                }
            },
            Doctype => match c {
                Some(ch) if is_ws(ch) => {
                    self.adv(ch);
                    self.state = BeforeDoctypeName;
                }
                Some('>') => self.state = BeforeDoctypeName,
                None => {
                    self.doctype = (None, None, None, true);
                    self.emit_doctype();
                    self.eof();
                }
                Some(_) => self.state = BeforeDoctypeName,
            },
            BeforeDoctypeName => match c {
                Some(ch) if is_ws(ch) => self.adv(ch),
                Some('>') => {
                    self.adv('>');
                    self.doctype = (None, None, None, true);
                    self.emit_doctype();
                    self.state = Data;
                }
                None => {
                    self.doctype = (None, None, None, true);
                    self.emit_doctype();
                    self.eof();
                }
                Some(ch) => {
                    self.adv(ch);
                    let ch = if ch == '\0' { '\u{fffd}' } else { ch.to_ascii_lowercase() };
                    self.doctype = (Some(ch.to_string()), None, None, false);
                    self.state = DoctypeName;
                }
            },
            DoctypeName => match c {
                Some(ch) if is_ws(ch) => {
                    self.adv(ch);
                    self.state = AfterDoctypeName;
                }
                Some('>') => {
                    self.adv('>');
                    self.emit_doctype();
                    self.state = Data;
                }
                None => {
                    self.doctype.3 = true;
                    self.emit_doctype();
                    self.eof();
                }
                Some(ch) => {
                    self.adv(ch);
                    let ch = if ch == '\0' { '\u{fffd}' } else { ch.to_ascii_lowercase() };
                    self.doctype.0.get_or_insert_with(String::new).push(ch);
                }
            },
            AfterDoctypeName => match c {
                Some(ch) if is_ws(ch) => self.adv(ch),
                Some('>') => {
                    self.adv('>');
                    self.emit_doctype();
                    self.state = Data;
                }
                None => {
                    self.doctype.3 = true;
                    self.emit_doctype();
                    self.eof();
                }
                Some(_) => {
                    if self.eat("public", true) {
                        self.state = AfterDoctypePublicKeyword;
                    } else if self.eat("system", true) {
                        self.state = AfterDoctypeSystemKeyword;
                    } else {
                        self.doctype.3 = true;
                        self.state = BogusDoctype;
                    }
                }
            },
            AfterDoctypePublicKeyword | AfterDoctypeSystemKeyword => {
                let public = self.state == AfterDoctypePublicKeyword;
                match c {
                    Some(ch) if is_ws(ch) => {
                        self.adv(ch);
                        self.state = if public { BeforeDoctypePublicId } else { BeforeDoctypeSystemId };
                    }
                    Some(q @ ('"' | '\'')) => {
                        self.adv(q);
                        self.open_id(public, q);
                    }
                    _ => self.doctype_tail(c, public, true),
                }
            }
            BeforeDoctypePublicId | BeforeDoctypeSystemId => {
                let public = self.state == BeforeDoctypePublicId;
                match c {
                    Some(ch) if is_ws(ch) => self.adv(ch),
                    Some(q @ ('"' | '\'')) => {
                        self.adv(q);
                        self.open_id(public, q);
                    }
                    _ => self.doctype_tail(c, public, true),
                }
            }
            DoctypePublicIdDouble | DoctypePublicIdSingle | DoctypeSystemIdDouble | DoctypeSystemIdSingle => {
                let public = matches!(self.state, DoctypePublicIdDouble | DoctypePublicIdSingle);
                let q = if matches!(self.state, DoctypePublicIdDouble | DoctypeSystemIdDouble) { '"' } else { '\'' };
                match c {
                    Some(ch) if ch == q => {
                        self.adv(ch);
                        self.state = if public { AfterDoctypePublicId } else { AfterDoctypeSystemId };
                    }
                    Some('>') => {
                        self.adv('>');
                        self.doctype.3 = true;
                        self.emit_doctype();
                        self.state = Data;
                    }
                    None => {
                        self.doctype.3 = true;
                        self.emit_doctype();
                        self.eof();
                    }
                    Some(ch) => {
                        self.adv(ch);
                        let ch = if ch == '\0' { '\u{fffd}' } else { ch };
                        let id = if public { &mut self.doctype.1 } else { &mut self.doctype.2 };
                        id.get_or_insert_with(String::new).push(ch);
                    }
                }
            }
            AfterDoctypePublicId | BetweenDoctypeIds => {
                let after = self.state == AfterDoctypePublicId;
                match c {
                    Some(ch) if is_ws(ch) => {
                        self.adv(ch);
                        self.state = BetweenDoctypeIds;
                    }
                    Some('>') => {
                        self.adv('>');
                        self.emit_doctype();
                        self.state = Data;
                    }
                    Some(q @ ('"' | '\'')) => {
                        let _ = after;
                        self.adv(q);
                        self.open_id(false, q);
                    }
                    None => {
                        self.doctype.3 = true;
                        self.emit_doctype();
                        self.eof();
                    }
                    Some(_) => {
                        self.doctype.3 = true;
                        self.state = BogusDoctype;
                    }
                }
            }
            AfterDoctypeSystemId => match c {
                Some(ch) if is_ws(ch) => self.adv(ch),
                Some('>') => {
                    self.adv('>');
                    self.emit_doctype();
                    self.state = Data;
                }
                None => {
                    self.doctype.3 = true;
                    self.emit_doctype();
                    self.eof();
                }
                Some(_) => self.state = BogusDoctype,
            },
            BogusDoctype => match c {
                Some('>') => {
                    self.adv('>');
                    self.emit_doctype();
                    self.state = Data;
                }
                None => {
                    self.emit_doctype();
                    self.eof();
                }
                Some(ch) => self.adv(ch),
            },
            Cdata => match c {
                Some(']') => {
                    self.adv(']');
                    self.state = CdataBracket;
                }
                None => self.eof(),
                Some(_) => self.run(b"]"),
            },
            CdataBracket => {
                if c == Some(']') {
                    self.adv(']');
                    self.state = CdataEnd;
                } else {
                    self.chars.push(']');
                    self.state = Cdata;
                }
            }
            CdataEnd => match c {
                Some(']') => {
                    self.adv(']');
                    self.chars.push(']');
                }
                Some('>') => {
                    self.adv('>');
                    self.state = Data;
                }
                _ => {
                    self.chars.push_str("]]");
                    self.state = Cdata;
                }
            },
        }
    }

    /// A doctype public or system identifier starts (its quote `q` read).
    fn open_id(&mut self, public: bool, q: char) {
        use State::*;
        if public {
            self.doctype.1 = Some(String::new());
            self.state = if q == '"' { DoctypePublicIdDouble } else { DoctypePublicIdSingle };
        } else {
            self.doctype.2 = Some(String::new());
            self.state = if q == '"' { DoctypeSystemIdDouble } else { DoctypeSystemIdSingle };
        }
    }

    /// After a doctype keyword or before its identifier: `>`, the end, or anything else.
    fn doctype_tail(&mut self, c: Option<char>, _public: bool, _missing: bool) {
        match c {
            Some('>') => {
                self.adv('>');
                self.doctype.3 = true;
                self.emit_doctype();
                self.state = State::Data;
            }
            None => {
                self.doctype.3 = true;
                self.emit_doctype();
                self.eof();
            }
            Some(_) => {
                self.doctype.3 = true;
                self.state = State::BogusDoctype;
            }
        }
    }

    fn eof(&mut self) {
        // A tag or doctype in progress at the end is dropped (or emitted, for doctypes above).
        self.emit_chars();
        self.pending.push_back(Token::Eof);
        self.eof_sent = true;
    }

    fn in_attr(&self) -> bool {
        matches!(self.return_state, State::AttrValueDouble | State::AttrValueSingle | State::AttrValueUnquoted)
    }

    fn flush_ref(&mut self, s: &str) {
        if self.in_attr() {
            self.attr_value.push_str(s);
        } else {
            self.chars.push_str(s);
        }
    }

    /// A character reference, its `&` consumed: what it stands for (or the
    /// text as it was) goes where the return state's text goes.
    fn char_ref(&mut self, in_attr: bool) {
        let rest = &self.src[self.pos..];
        let b = rest.as_bytes();
        match b.first() {
            Some(c) if c.is_ascii_alphanumeric() => {
                if let Some((len, chars)) = entities::longest(rest) {
                    let semi = rest.as_bytes()[len - 1] == b';';
                    let next = b.get(len).copied();
                    if in_attr && !semi && next.is_some_and(|n| n == b'=' || n.is_ascii_alphanumeric()) {
                        // Historical: `&amp=` in an attribute stays as written.
                        let taken = &self.src[self.pos..self.pos + len];
                        let s = format!("&{taken}");
                        self.pos += len;
                        self.flush_ref(&s);
                    } else {
                        self.pos += len;
                        self.flush_ref(chars);
                    }
                } else {
                    // Not a known name: the `&` and the alphanumerics stay as text.
                    let n = b.iter().take_while(|c| c.is_ascii_alphanumeric()).count();
                    let s = format!("&{}", &rest[..n]);
                    self.pos += n;
                    self.flush_ref(&s);
                }
            }
            Some(b'#') => {
                let hex = matches!(b.get(1), Some(b'x' | b'X'));
                let start = if hex { 2 } else { 1 };
                let digits = b[start..].iter().take_while(|c| if hex { c.is_ascii_hexdigit() } else { c.is_ascii_digit() }).count();
                if digits == 0 {
                    let s = format!("&{}", &rest[..start]);
                    self.pos += start;
                    self.flush_ref(&s);
                    return;
                }
                let text = &rest[start..start + digits];
                let mut v: u32 = 0;
                for ch in text.chars() {
                    let d = ch.to_digit(16).unwrap_or(0);
                    v = v.saturating_mul(if hex { 16 } else { 10 }).saturating_add(d);
                    if v > 0x10ffff {
                        v = 0x110000;
                    }
                }
                let mut used = start + digits;
                if b.get(used) == Some(&b';') {
                    used += 1;
                }
                self.pos += used;
                let c = numeric(v);
                let mut buf = [0u8; 4];
                let s = c.encode_utf8(&mut buf).to_string();
                self.flush_ref(&s);
            }
            _ => self.flush_ref("&"),
        }
        self.state = self.return_state;
    }
}

/// What a numeric character reference stands for (13.2.5.80).
fn numeric(v: u32) -> char {
    const C1: [(u32, u32); 27] = [
        (0x80, 0x20ac), (0x82, 0x201a), (0x83, 0x0192), (0x84, 0x201e), (0x85, 0x2026), (0x86, 0x2020), (0x87, 0x2021), (0x88, 0x02c6), (0x89, 0x2030),
        (0x8a, 0x0160), (0x8b, 0x2039), (0x8c, 0x0152), (0x8e, 0x017d), (0x91, 0x2018), (0x92, 0x2019), (0x93, 0x201c), (0x94, 0x201d), (0x95, 0x2022),
        (0x96, 0x2013), (0x97, 0x2014), (0x98, 0x02dc), (0x99, 0x2122), (0x9a, 0x0161), (0x9b, 0x203a), (0x9c, 0x0153), (0x9e, 0x017e), (0x9f, 0x0178),
    ];
    if v == 0 || v > 0x10ffff || (0xd800..=0xdfff).contains(&v) {
        return '\u{fffd}';
    }
    if let Some(&(_, r)) = C1.iter().find(|(k, _)| *k == v) {
        return char::from_u32(r).unwrap_or('\u{fffd}');
    }
    char::from_u32(v).unwrap_or('\u{fffd}')
}
