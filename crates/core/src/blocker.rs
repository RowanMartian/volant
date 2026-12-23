//! Volant's own content blocker: uBlock Origin's network filters and element
//! hiding, matched in Rust for the pages Volant's engine draws. (WebKit gets
//! the same filters as content rule lists; see [`crate::ublock`].)
//!
//! Network filters are indexed the way uBO indexes them: each filter by one
//! token its pattern must contain (`||ads.example.com^` by `example`), so a
//! request is only checked against the few filters that share a token with
//! its URL. Generic element hiding is indexed by the class or id a selector
//! needs, so a page only gets the selectors that could hide something on it.

use std::collections::{HashMap, HashSet};

/// What a request is for, as filters' type options name it.
pub mod ty {
    pub const OTHER: u16 = 1;
    pub const SCRIPT: u16 = 1 << 1;
    pub const IMAGE: u16 = 1 << 2;
    pub const STYLESHEET: u16 = 1 << 3;
    pub const FONT: u16 = 1 << 4;
    pub const XHR: u16 = 1 << 5;
    pub const FRAME: u16 = 1 << 6;
    pub const MEDIA: u16 = 1 << 7;
    pub const OBJECT: u16 = 1 << 8;
    pub const WEBSOCKET: u16 = 1 << 9;
    pub const PING: u16 = 1 << 10;
    pub const DOCUMENT: u16 = 1 << 11;
    pub const POPUP: u16 = 1 << 12;
    /// What a filter without type options applies to (not pages or popups themselves).
    pub const ANY: u16 = OTHER | SCRIPT | IMAGE | STYLESHEET | FONT | XHR | FRAME | MEDIA | OBJECT | WEBSOCKET | PING;
}

/// The types a filter option names (`script`, `~image`'s `image`, …).
pub fn type_bits(opt: &str) -> Option<u16> {
    Some(match opt {
        "script" => ty::SCRIPT,
        "image" => ty::IMAGE,
        "stylesheet" | "css" => ty::STYLESHEET,
        "font" => ty::FONT,
        "xmlhttprequest" | "xhr" => ty::XHR,
        "subdocument" | "frame" => ty::FRAME,
        "media" => ty::MEDIA,
        "object" | "object-subrequest" => ty::OBJECT,
        "websocket" => ty::WEBSOCKET,
        "ping" | "beacon" => ty::PING,
        "other" | "webrtc" => ty::OTHER,
        "document" | "doc" => ty::DOCUMENT,
        "popup" => ty::POPUP,
        "inline-script" | "inline-font" | "popunder" | "genericblock" => 0,
        _ => return None,
    })
}

/// A request's type from its address alone, for requests that don't say.
pub fn guess_type(url: &str) -> u16 {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let ext = path.rsplit('/').next().and_then(|f| f.rsplit_once('.')).map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "js" | "mjs" => ty::SCRIPT,
        "css" => ty::STYLESHEET,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "svg" | "ico" | "bmp" => ty::IMAGE,
        "woff" | "woff2" | "ttf" | "otf" | "eot" => ty::FONT,
        "mp4" | "webm" | "m3u8" | "mp3" | "m4a" | "ogg" | "ts" => ty::MEDIA,
        "html" | "htm" => ty::FRAME,
        _ => ty::OTHER,
    }
}

const HOST: u8 = 1; // `||`
const START: u8 = 2; // `|` at the start
const END: u8 = 4; // `|` at the end
const CASE: u8 = 8; // `$match-case`
const THIRD: u8 = 16; // `$third-party`
const FIRST: u8 = 32; // `$first-party`

/// One network filter, its pattern in the set's shared text.
#[derive(Clone, Copy)]
struct Rule {
    at: u32,
    len: u32,
    flags: u8,
    types: u16,
    /// Index into the set's domain conditions, or `u32::MAX`.
    dom: u32,
}

/// `$domain=` (the page) and `$to=` (the request) conditions.
#[derive(Default, Clone)]
struct Domains {
    page: Vec<Box<str>>,
    not_page: Vec<Box<str>>,
    to: Vec<Box<str>>,
    not_to: Vec<Box<str>>,
}

/// A filter as parsed, before it's added to a set.
#[derive(Clone, Default)]
pub struct NetFilter {
    pub pattern: String,
    pub host_anchor: bool,
    pub start_anchor: bool,
    pub end_anchor: bool,
    pub match_case: bool,
    /// `Some(true)`: third-party requests only; `Some(false)`: first-party only.
    pub third_party: Option<bool>,
    /// 0: the default (every type but pages and popups).
    pub types: u16,
    pub page: Vec<String>,
    pub not_page: Vec<String>,
    pub to: Vec<String>,
    pub not_to: Vec<String>,
}

impl NetFilter {
    /// The pattern part of a filter (`||ads.example.com^`, `/banner/*.gif|`), its anchors split off.
    pub fn with_pattern(p: &str) -> NetFilter {
        let mut f = NetFilter::default();
        let mut p = p;
        if let Some(r) = p.strip_prefix("||") {
            f.host_anchor = true;
            p = r;
        } else if let Some(r) = p.strip_prefix('|') {
            f.start_anchor = true;
            p = r;
        }
        if let Some(r) = p.strip_suffix('|') {
            f.end_anchor = true;
            p = r;
        }
        // `*` at either end adds nothing (and would only hide a token).
        let p = p.trim_start_matches('*');
        let p = if f.end_anchor { p } else { p.trim_end_matches('*') };
        f.pattern = p.to_string();
        f
    }
}

/// Filters of one kind (blocks, exceptions or `$important` blocks), indexed by token.
#[derive(Default)]
struct Set {
    text: String,
    rules: Vec<Rule>,
    domains: Vec<Domains>,
    index: HashMap<u64, Vec<u32>>,
    /// Filters with no usable token: checked for every request.
    any: Vec<u32>,
    /// Each filter's candidate tokens, until [`Set::seal`] picks the rarest.
    pending: Vec<(u32, Vec<(u64, bool)>)>,
}

/// Tokens too common in URLs to narrow anything down.
const COMMON: &[&str] = &["http", "https", "www", "com", "net", "org", "js", "html", "php", "cdn", "static", "assets", "min", "jpg", "png", "gif"];

fn tok_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'%'
}

fn hash(t: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &c in t {
        h ^= c.to_ascii_lowercase() as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// The tokens a request's URL must contain for this filter to match (any one
/// will do as its key), each marked when it's at an open end of the pattern
/// (`/ads` could be the start of `/adserver`: as in uBO, still a key, but a last resort).
fn tokens_of(p: &[u8], f: &NetFilter) -> Vec<(u64, bool)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < p.len() {
        if !tok_char(p[i]) {
            i += 1;
            continue;
        }
        let s = i;
        while i < p.len() && tok_char(p[i]) {
            i += 1;
        }
        // Not next to a `*`, which could stand for more of the token.
        if (s > 0 && p[s - 1] == b'*') || (i < p.len() && p[i] == b'*') || i - s < 2 {
            continue;
        }
        let open = (s == 0 && !(f.host_anchor || f.start_anchor)) || (i == p.len() && !f.end_anchor);
        out.push((hash(&p[s..i]), open));
    }
    out
}

impl Set {
    fn add(&mut self, f: &NetFilter) {
        let pat = if f.match_case { f.pattern.clone() } else { f.pattern.to_ascii_lowercase() };
        let at = self.text.len() as u32;
        self.text.push_str(&pat);
        let mut flags = 0;
        for (on, bit) in [(f.host_anchor, HOST), (f.start_anchor, START), (f.end_anchor, END), (f.match_case, CASE), (f.third_party == Some(true), THIRD), (f.third_party == Some(false), FIRST)] {
            if on {
                flags |= bit;
            }
        }
        let has_domains = !(f.page.is_empty() && f.not_page.is_empty() && f.to.is_empty() && f.not_to.is_empty());
        let dom = if has_domains {
            let b = |v: &[String]| v.iter().map(|d| d.to_ascii_lowercase().into_boxed_str()).collect();
            self.domains.push(Domains { page: b(&f.page), not_page: b(&f.not_page), to: b(&f.to), not_to: b(&f.not_to) });
            (self.domains.len() - 1) as u32
        } else {
            u32::MAX
        };
        let id = self.rules.len() as u32;
        self.rules.push(Rule { at, len: pat.len() as u32, flags, types: if f.types == 0 { ty::ANY } else { f.types }, dom });
        self.pending.push((id, tokens_of(pat.as_bytes(), f)));
    }

    /// Indexes each filter by its rarest token (common ones like `com` only as a last resort).
    fn seal(&mut self) {
        let common: std::collections::HashSet<u64> = COMMON.iter().map(|c| hash(c.as_bytes())).collect();
        let mut count: HashMap<u64, u32> = HashMap::new();
        for (_, ts) in &self.pending {
            for (t, _) in ts {
                *count.entry(*t).or_default() += 1;
            }
        }
        for (id, ts) in std::mem::take(&mut self.pending) {
            let best = ts.iter().min_by_key(|(t, open)| (*open, common.contains(t), count.get(t).copied().unwrap_or(0))).map(|(t, _)| *t);
            match best {
                Some(t) => self.index.entry(t).or_default().push(id),
                None => self.any.push(id),
            }
        }
    }

    fn len(&self) -> usize {
        self.rules.len()
    }

    fn matches(&self, r: &Req) -> bool {
        let check = |id: &u32| self.rule_matches(&self.rules[*id as usize], r);
        if self.any.iter().any(check) {
            return true;
        }
        r.tokens.iter().any(|t| self.index.get(t).is_some_and(|ids| ids.iter().any(check)))
    }

    fn rule_matches(&self, rule: &Rule, r: &Req) -> bool {
        if rule.types & r.ty == 0 {
            return false;
        }
        if rule.flags & (THIRD | FIRST) != 0 {
            let third = r.third_party();
            if (rule.flags & THIRD != 0 && !third) || (rule.flags & FIRST != 0 && third) {
                return false;
            }
        }
        // (The pattern first: domain lists can run to hundreds of sites.)
        let pat = &self.text.as_bytes()[rule.at as usize..(rule.at + rule.len) as usize];
        let url = if rule.flags & CASE != 0 { r.url.as_bytes() } else { r.lower.as_bytes() };
        if !pattern_matches(pat, rule.flags, url, r.host_span) {
            return false;
        }
        if rule.dom != u32::MAX {
            let d = &self.domains[rule.dom as usize];
            if !d.page.is_empty() && !d.page.iter().any(|x| host_in(r.page_host, x)) {
                return false;
            }
            if d.not_page.iter().any(|x| host_in(r.page_host, x)) {
                return false;
            }
            if !d.to.is_empty() && !d.to.iter().any(|x| host_in(r.host, x)) {
                return false;
            }
            if d.not_to.iter().any(|x| host_in(r.host, x)) {
                return false;
            }
        }
        true
    }
}

/// `host` is `domain` or under it; `domain` may be an entity (`google.*`).
fn host_in(host: &str, domain: &str) -> bool {
    if let Some(base) = domain.strip_suffix(".*") {
        // `example.*`: example.com, example.co.uk, www.example.de…
        let mut h = host;
        loop {
            if let Some(rest) = h.strip_prefix(base).and_then(|r| r.strip_prefix('.')) {
                if !rest.is_empty() && rest.split('.').count() <= 2 {
                    return true;
                }
            }
            match h.find('.') {
                Some(i) => h = &h[i + 1..],
                None => return false,
            }
        }
    }
    host == domain || (host.len() > domain.len() && host.ends_with(domain) && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
}

/// The separator `^` stands for: anything but a letter, digit or `_-.%`.
fn is_sep(c: u8) -> bool {
    !(c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b'%'))
}

/// Where `part` (no `*`) ends if it matches `u` at `i`.
fn part_at(u: &[u8], i: usize, part: &[u8]) -> Option<usize> {
    let mut j = i;
    for (k, &c) in part.iter().enumerate() {
        if c == b'^' {
            if j == u.len() {
                // The end of the address is a separator too (once: the rest must be `^` as well).
                return part[k..].iter().all(|&c| c == b'^').then_some(j);
            }
            if !is_sep(u[j]) {
                return None;
            }
        } else if j >= u.len() || u[j] != c {
            return None;
        }
        j += 1;
    }
    Some(j)
}

/// The first place at or after `from` where `part` matches: (start, end).
fn find_part(u: &[u8], from: usize, part: &[u8]) -> Option<(usize, usize)> {
    if part.is_empty() {
        return Some((from, from));
    }
    let first = part[0];
    let mut i = from;
    while i <= u.len() {
        if first == b'^' || (i < u.len() && u[i] == first) {
            if let Some(e) = part_at(u, i, part) {
                return Some((i, e));
            }
        }
        i += 1;
    }
    None
}

/// Whether the parts (the pattern split at `*`) match from `pos`, the first at
/// exactly `pos` when `anchored`, the last ending the address when `end`.
fn parts_match(u: &[u8], pos: usize, parts: &[&[u8]], anchored: bool, end: bool) -> bool {
    let n = parts.len();
    let mut i = pos;
    for (k, part) in parts.iter().enumerate() {
        let last = k == n - 1;
        if k == 0 && anchored {
            match part_at(u, i, part) {
                Some(e) if !(last && end) || e == u.len() => i = e,
                _ => return false,
            }
            continue;
        }
        if last && end {
            // The last part ends the address: try it there (a trailing `^` may match the end itself).
            let ok = (0..=part.len()).any(|cut| {
                let start = u.len().checked_sub(part.len() - cut);
                start.is_some_and(|s| s >= i && part_at(u, s, part) == Some(u.len()))
            });
            return ok;
        }
        match find_part(u, i, part) {
            Some((_, e)) => i = e,
            None => return false,
        }
    }
    true
}

fn pattern_matches(pat: &[u8], flags: u8, u: &[u8], host: (usize, usize)) -> bool {
    // (Split at `*` without allocating, for the usual few parts.)
    let mut buf: [&[u8]; 12] = [&[]; 12];
    let mut n = 0;
    let mut spill = Vec::new();
    for part in pat.split(|&c| c == b'*') {
        if n < buf.len() {
            buf[n] = part;
        } else {
            if spill.is_empty() {
                spill.extend_from_slice(&buf);
            }
            spill.push(part);
        }
        n += 1;
    }
    let parts: &[&[u8]] = if spill.is_empty() { &buf[..n] } else { &spill };
    let end = flags & END != 0;
    if flags & HOST != 0 {
        // At the start of the host or of one of its labels.
        let (hs, he) = host;
        if hs >= he {
            return false;
        }
        let mut s = hs;
        loop {
            if parts_match(u, s, parts, true, end) {
                return true;
            }
            match u[s..he].iter().position(|&c| c == b'.') {
                Some(d) => s += d + 1,
                None => return false,
            }
        }
    }
    parts_match(u, 0, parts, flags & START != 0, end)
}

/// A request, ready to match.
pub struct Req<'a> {
    url: &'a str,
    lower: String,
    host: &'a str,
    host_span: (usize, usize),
    page_host: &'a str,
    /// Worked out when a filter asks.
    third: std::cell::Cell<Option<bool>>,
    ty: u16,
    tokens: Vec<u64>,
}

impl<'a> Req<'a> {
    /// `url` asked for by a page at `page_host`, as `ty` (one of [`ty`]).
    pub fn new(url: &'a str, page_host: &'a str, ty: u16) -> Req<'a> {
        let lower = url.to_ascii_lowercase();
        let hs = url.find("://").map(|i| i + 3).unwrap_or(0);
        let rest = &url[hs..];
        let he = hs + rest.find(['/', '?', '#']).unwrap_or(rest.len());
        // (Without user info or port.)
        let authority = &url[hs..he];
        let hs = hs + authority.rfind('@').map(|i| i + 1).unwrap_or(0);
        let he = hs + url[hs..he].find(':').unwrap_or(he - hs);
        let host = &url[hs..he];
        let b = lower.as_bytes();
        let mut tokens = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if tok_char(b[i]) {
                let s = i;
                while i < b.len() && tok_char(b[i]) {
                    i += 1;
                }
                if i - s >= 2 {
                    tokens.push(hash(&b[s..i]));
                }
            } else {
                i += 1;
            }
        }
        tokens.sort_unstable();
        tokens.dedup();
        Req { url, lower, host, host_span: (hs, he), page_host, third: Default::default(), ty, tokens }
    }

    fn third_party(&self) -> bool {
        if let Some(t) = self.third.get() {
            return t;
        }
        let t = !self.page_host.is_empty() && crate::cookies::site_of(self.host) != crate::cookies::site_of(self.page_host);
        self.third.set(Some(t));
        t
    }
}

/// Every network filter, ready to check requests against.
#[derive(Default)]
pub struct Network {
    blocks: Set,
    allows: Set,
    important: Set,
    /// Settings' switches: remote fonts and pings blocked everywhere.
    pub block_fonts: bool,
    pub block_pings: bool,
}

impl Network {
    pub fn add(&mut self, f: &NetFilter, exception: bool, important: bool) {
        match (exception, important) {
            (true, _) => self.allows.add(f),
            (false, true) => self.important.add(f),
            (false, false) => self.blocks.add(f),
        }
    }

    pub fn len(&self) -> usize {
        self.blocks.len() + self.allows.len() + self.important.len()
    }

    /// Indexes what's been added; call once they all have been, before matching.
    pub fn seal(&mut self) {
        self.blocks.seal();
        self.allows.seal();
        self.important.seal();
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// (filters checked on every request, the largest token bucket), for tuning.
    pub fn shape(&self) -> (usize, usize) {
        let sets = [&self.blocks, &self.allows, &self.important];
        (sets.iter().map(|s| s.any.len()).sum(), sets.iter().flat_map(|s| s.index.values().map(Vec::len)).max().unwrap_or(0))
    }

    /// How many filters a request is checked against (for tuning).
    pub fn candidates(&self, r: &Req) -> usize {
        [&self.blocks, &self.allows, &self.important].iter().map(|s| s.any.len() + r.tokens.iter().filter_map(|t| s.index.get(t)).map(Vec::len).sum::<usize>()).sum()
    }

    /// Whether the request should be blocked.
    pub fn blocks(&self, r: &Req) -> bool {
        if (self.block_fonts && r.ty & ty::FONT != 0) || (self.block_pings && r.ty & ty::PING != 0) {
            return true;
        }
        if self.important.matches(r) {
            return true;
        }
        self.blocks.matches(r) && !self.allows.matches(r)
    }
}

/// Element hiding for pages Volant's engine draws (WebKit's comes from its rule lists).
#[derive(Default)]
pub struct Hiding {
    selectors: Vec<String>,
    ids: HashMap<String, u32>,
    /// Generic selectors by the class (`.ad`) or id (`#ad`) the hidden element must have.
    keyed: HashMap<String, Vec<u32>>,
    /// Generic selectors with no such key: tried on every page.
    unkeyed: Vec<u32>,
    /// Site-specific selectors, by site.
    sites: HashMap<String, Vec<u32>>,
    /// Selectors turned off on a site (`site#@#.ad`, `~site##.ad`).
    off: HashMap<String, Vec<u32>>,
}

/// The class or id an element must have for `selector` to hide it (from its last compound).
fn key_of(selector: &str) -> Option<String> {
    // The subject: what follows the last combinator outside brackets and parentheses.
    let b = selector.as_bytes();
    let (mut depth, mut start) = (0i32, 0usize);
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'[' | b'(' => depth += 1,
            b']' | b')' => depth -= 1,
            b' ' | b'>' | b'+' | b'~' if depth == 0 => start = i + 1,
            b',' if depth == 0 => return None, // a list: no single key
            _ => {}
        }
    }
    let last = &selector[start..];
    let lb = last.as_bytes();
    let mut depth = 0;
    for (i, &c) in lb.iter().enumerate() {
        match c {
            b'[' | b'(' => depth += 1,
            b']' | b')' => depth -= 1,
            b'.' | b'#' if depth == 0 => {
                let name: String = last[i + 1..].chars().take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_')).collect();
                if !name.is_empty() && !last[i + 1 + name.len()..].starts_with('\\') {
                    return Some(format!("{}{name}", c as char));
                }
            }
            _ => {}
        }
    }
    // Else a link's host (`a[href^="https://ads.example/"]`), anywhere in it but in `:not()` and the like.
    let mut depth = 0;
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'[' if depth == 0 => {
                let rest = &selector[i..];
                if let Some(v) = rest.strip_prefix("[href^=").or_else(|| rest.strip_prefix("[href=")) {
                    let v = v.trim_start_matches(['"', '\'']);
                    if let Some(h) = link_host(v.split(['"', '\'', ']']).next().unwrap_or("")) {
                        return Some(format!("@{h}"));
                    }
                }
            }
            _ => {}
        }
    }
    // Else an attribute the subject must have (not one most elements do), or its tag.
    let mut depth = 0;
    for (i, &c) in lb.iter().enumerate() {
        match c {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'[' if depth == 0 => {
                let name: String = last[i + 1..].trim_start().chars().take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_')).collect::<String>().to_ascii_lowercase();
                if !name.is_empty() && !matches!(name.as_str(), "class" | "id" | "style" | "href" | "src") {
                    return Some(format!("[{name}"));
                }
            }
            _ => {}
        }
    }
    let tag: String = last.chars().take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_')).collect();
    (!tag.is_empty()).then(|| tag.to_ascii_lowercase())
}

/// The host a link goes to (`https://host/…`, `//host/…`), lower-case; None if it's relative.
fn link_host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).or_else(|| url.strip_prefix("//"))?;
    let host = rest.split(['/', '?', '#', ':']).next().unwrap_or("");
    (host.contains('.')).then(|| host.to_ascii_lowercase())
}

/// What on a page picks the hiding filters that could apply to it: its
/// classes (".x"), ids ("#x"), tags, attribute names ("[x") and the hosts its links go to ("@host").
pub fn page_keys(dom: &crate::html::Dom) -> HashSet<String> {
    let mut keys = HashSet::new();
    for n in &dom.nodes {
        let crate::html::Data::Element { name, attrs } = &n.data else { continue };
        if !keys.contains(&**name) {
            keys.insert(name.to_ascii_lowercase());
        }
        for (k, v) in attrs {
            match &**k {
                "class" => {
                    for c in v.split_ascii_whitespace() {
                        keys.insert(format!(".{c}"));
                    }
                }
                "id" if !v.is_empty() => {
                    keys.insert(format!("#{v}"));
                }
                "href" => {
                    if let Some(h) = link_host(v) {
                        keys.insert(format!("@{h}"));
                    }
                }
                _ => {}
            }
            keys.insert(format!("[{}", k.to_ascii_lowercase()));
        }
    }
    keys
}

impl Hiding {
    fn id(&mut self, selector: &str) -> u32 {
        if let Some(&i) = self.ids.get(selector) {
            return i;
        }
        let i = self.selectors.len() as u32;
        self.selectors.push(selector.to_string());
        self.ids.insert(selector.to_string(), i);
        i
    }

    /// `##selector`, everywhere.
    pub fn add_generic(&mut self, selector: &str) {
        let i = self.id(selector);
        match key_of(selector) {
            Some(k) => self.keyed.entry(k).or_default().push(i),
            None => self.unkeyed.push(i),
        }
    }

    /// `site##selector`.
    pub fn add_site(&mut self, site: &str, selector: &str) {
        let i = self.id(selector);
        self.sites.entry(site.to_ascii_lowercase()).or_default().push(i);
    }

    /// `site#@#selector`, or the `~site` of `~site##selector`.
    pub fn add_off(&mut self, site: &str, selector: &str) {
        let i = self.id(selector);
        self.off.entry(site.to_ascii_lowercase()).or_default().push(i);
    }

    pub fn len(&self) -> usize {
        self.selectors.len()
    }

    pub fn is_empty(&self) -> bool {
        self.selectors.is_empty()
    }

    /// The selectors to hide on a page at `host`, given the classes and ids on
    /// it (`.class`, `#id`); `generic` and `specific` say which kinds apply there.
    pub fn selectors<'k>(&self, host: &str, keys_on_page: impl IntoIterator<Item = &'k str>, generic: bool, specific: bool) -> Vec<&str> {
        let keys = crate::ublock::SiteIndex::host_keys(host);
        let off: std::collections::HashSet<u32> = keys.iter().filter_map(|k| self.off.get(k)).flatten().copied().collect();
        let mut out: Vec<u32> = Vec::new();
        if specific {
            out.extend(keys.iter().filter_map(|k| self.sites.get(k)).flatten());
        }
        if generic {
            out.extend(self.unkeyed.iter());
            for k in keys_on_page {
                if let Some(ids) = self.keyed.get(k) {
                    out.extend(ids);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out.into_iter().filter(|i| !off.contains(i)).map(|i| self.selectors[i as usize].as_str()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(lines: &[&str]) -> Network {
        let c = crate::ublock::compile_native(&[("t", &lines.join("\n"))], crate::ublock::Options::default());
        c.native.network
    }

    fn blocked(n: &Network, url: &str, page: &str, t: u16) -> bool {
        n.blocks(&Req::new(url, page, t))
    }

    #[test]
    fn patterns() {
        let n = net(&["||ads.example.com^", "/banner/*/img^", "|https://track.", "swf|", "||cdn.net/ad.js$script"]);
        assert!(blocked(&n, "https://ads.example.com/x.js", "news.com", ty::SCRIPT));
        assert!(blocked(&n, "https://ads.example.com", "news.com", ty::SCRIPT));
        assert!(blocked(&n, "http://sub.ads.example.com/", "news.com", ty::IMAGE));
        assert!(!blocked(&n, "https://bads.example.com/", "news.com", ty::IMAGE));
        assert!(!blocked(&n, "https://ads.example.community/", "news.com", ty::IMAGE));
        assert!(blocked(&n, "https://x.com/banner/big/img?q", "news.com", ty::IMAGE));
        assert!(!blocked(&n, "https://x.com/banner/big/imgs", "news.com", ty::IMAGE));
        assert!(blocked(&n, "https://track.x.com/p", "news.com", ty::IMAGE));
        assert!(!blocked(&n, "http://y.com/?u=https://track.x.com", "news.com", ty::IMAGE));
        assert!(blocked(&n, "http://y.com/movie.swf", "news.com", ty::OBJECT));
        assert!(!blocked(&n, "http://y.com/movie.swf?x", "news.com", ty::OBJECT));
        assert!(blocked(&n, "https://cdn.net/ad.js", "news.com", ty::SCRIPT));
        assert!(!blocked(&n, "https://cdn.net/ad.js", "news.com", ty::IMAGE));
    }

    #[test]
    fn options_and_exceptions() {
        let n = net(&[
            "||tracker.io^$third-party",
            "||widgets.com^",
            "@@||widgets.com/needed^",
            "||evil.com^$important",
            "@@||evil.com^",
            "/pixel.gif$domain=shop.com|~safe.shop.com",
            "*$script,to=badcdn.org",
        ]);
        assert!(blocked(&n, "https://tracker.io/t.js", "news.com", ty::SCRIPT));
        assert!(!blocked(&n, "https://tracker.io/t.js", "www.tracker.io", ty::SCRIPT), "first-party");
        assert!(blocked(&n, "https://widgets.com/w.js", "a.com", ty::SCRIPT));
        assert!(!blocked(&n, "https://widgets.com/needed/w.js", "a.com", ty::SCRIPT));
        assert!(blocked(&n, "https://evil.com/", "a.com", ty::SCRIPT), "important beats the exception");
        assert!(blocked(&n, "https://x.org/pixel.gif", "www.shop.com", ty::IMAGE));
        assert!(!blocked(&n, "https://x.org/pixel.gif", "safe.shop.com", ty::IMAGE));
        assert!(!blocked(&n, "https://x.org/pixel.gif", "other.com", ty::IMAGE));
        assert!(blocked(&n, "https://s.badcdn.org/lib.js", "a.com", ty::SCRIPT));
        assert!(!blocked(&n, "https://s.badcdn.org/lib.css", "a.com", ty::STYLESHEET));
    }

    #[test]
    fn badfilter_and_case() {
        let n = net(&["||ads.net^", "||ads.net^$badfilter", "/AdFrame/x$match-case"]);
        assert!(!blocked(&n, "https://ads.net/a", "x.com", ty::IMAGE));
        assert!(blocked(&n, "https://x.com/AdFrame/x1", "y.com", ty::FRAME));
        assert!(!blocked(&n, "https://x.com/adframe/x1", "y.com", ty::FRAME));
    }

    #[test]
    fn hiding() {
        let c = crate::ublock::compile_native(
            &[("t", "##.ad-box\n##div[id^=\"google_ads\"]\nnews.com##.promo\nnews.com#@#.ad-box\n~shop.com##.sponsored\n")],
            crate::ublock::Options::default(),
        );
        let h = &c.native.hiding;
        let has = [".ad-box", ".sponsored", "#main", "div"];
        let mut on = h.selectors("blog.org", has, true, true);
        on.sort();
        assert_eq!(on, [".ad-box", ".sponsored", "div[id^=\"google_ads\"]"]);
        let mut news = h.selectors("www.news.com", has, true, true);
        news.sort();
        assert_eq!(news, [".promo", ".sponsored", "div[id^=\"google_ads\"]"]);
        assert!(!h.selectors("shop.com", has, true, true).contains(&".sponsored"));
        assert_eq!(h.selectors("news.com", has, false, true), [".promo"]);
        assert!(!h.selectors("blog.org", [], true, true).contains(&".ad-box"), "nothing on the page has the class");
        assert_eq!(key_of("div.a > span.b[x]"), Some(".b".into()));
        assert_eq!(key_of("#top-ad"), Some("#top-ad".into()));
        assert_eq!(key_of("a[href*=\"x.y\"]"), Some("a".into()));
        assert_eq!(key_of("a[href^=\"https://Ads.Example/x\"] > img"), Some("@ads.example".into()));
        assert_eq!(key_of("a:not([href^=\"https://ok.org/\"])"), Some("a".into()));
        assert_eq!(key_of("[data-ad-slot]"), Some("[data-ad-slot".into()));
        assert_eq!(key_of("AD-SLOT"), Some("ad-slot".into()));
        assert_eq!(key_of("*:not(.x)"), None);
        let dom = crate::html::parse("<div class='a b' id=m data-ad-slot=1><a href='https://Ads.Example/q'>x</a></div>");
        let keys = page_keys(&dom);
        for k in [".a", ".b", "#m", "[data-ad-slot", "@ads.example", "a", "div"] {
            assert!(keys.contains(k), "{k}");
        }
    }
}
