//! Mail messages: headers, encoded words, parts, charsets, attachments. Mail in
//! the wild breaks every rule there is, so nothing here fails: what can't be
//! understood is shown as it came.

use crate::html;

/// Turns bytes of a charset that isn't one of the common few into text.
pub type Charset<'a> = &'a dyn Fn(&str, &[u8]) -> Option<String>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    pub name: String,
    pub email: String,
}

impl Person {
    /// What to call them.
    pub fn shown(&self) -> &str {
        if self.name.is_empty() { &self.email } else { &self.name }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attachment {
    pub name: String,
    pub mime: String,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub from: Person,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub subject: String,
    pub date: u64,
    pub text: String,
    /// With the pictures it brought along put in.
    pub html: Option<String>,
    pub attachments: Vec<Attachment>,
}

// ---------------------------------------------------------------- bytes

pub fn base64(s: &[u8]) -> Vec<u8> {
    let (mut out, mut acc, mut bits) = (Vec::with_capacity(s.len() / 4 * 3), 0u32, 0);
    for &c in s {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => {
                // Some join pieces that each end by themselves.
                (acc, bits) = (0, 0);
                continue;
            }
            _ => continue,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

pub fn to_base64(b: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

fn hex(c: u8) -> Option<u8> {
    (c as char).to_digit(16).map(|d| d as u8)
}

/// Quoted-printable. `word`: in a header, where _ is a space.
fn quoted(s: &[u8], word: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        match s[i] {
            b'=' => match (s.get(i + 1).copied(), s.get(i + 2).copied()) {
                (Some(a), Some(b)) if hex(a).is_some() && hex(b).is_some() => {
                    out.push(hex(a).unwrap_or(0) << 4 | hex(b).unwrap_or(0));
                    i += 2;
                }
                _ => {
                    // A line that goes on: nothing but spaces up to its end.
                    let end = s[i + 1..].iter().position(|c| !matches!(c, b' ' | b'\t' | b'\r')).map_or(s.len(), |n| i + 1 + n);
                    if s.get(end).is_none_or(|c| *c == b'\n') { i = end } else { out.push(b'=') }
                }
            },
            b'_' if word => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    out
}

/// What Windows-1252 has where Latin-1 has control codes.
const W1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

fn latin(b: &[u8]) -> String {
    b.iter().map(|&c| if (0x80..0xa0).contains(&c) { W1252[c as usize - 0x80] } else { c as char }).collect()
}

/// Bytes as text, in the charset they say they're in.
pub fn decode(charset: &str, b: &[u8], more: Charset) -> String {
    let name = charset.trim().trim_matches('"').to_ascii_lowercase();
    match name.as_str() {
        "iso-8859-1" | "latin1" | "windows-1252" | "cp1252" => latin(b),
        "" | "utf-8" | "utf8" | "us-ascii" | "ascii" | "unknown-8bit" | "unknown" => match std::str::from_utf8(b) {
            Ok(t) => t.to_string(),
            // It said so, and mostly is: only what's broken is lost.
            Err(_) if name.starts_with("utf") => String::from_utf8_lossy(b).into_owned(),
            Err(_) => latin(b),
        },
        _ => more(&name, b).unwrap_or_else(|| std::str::from_utf8(b).map(String::from).unwrap_or_else(|_| latin(b))),
    }
}

// ---------------------------------------------------------------- headers

/// `=?utf-8?B?…?=` and its like, in a header's text.
pub fn words(s: &[u8], more: Charset) -> String {
    let mut out = String::new();
    // Bytes in one charset: a letter can be split between two words.
    let mut held: Option<(String, Vec<u8>)> = None;
    let mut rest = s;
    let flush = |held: &mut Option<(String, Vec<u8>)>, out: &mut String| {
        if let Some((cs, b)) = held.take() {
            out.push_str(&decode(&cs, &b, more));
        }
    };
    while !rest.is_empty() {
        let at = rest.windows(2).position(|w| w == b"=?");
        let plain = &rest[..at.unwrap_or(rest.len())];
        // (Spaces between two such words aren't there.)
        let parsed = at.and_then(|at| {
            let mut p = rest[at + 2..].splitn(4, |c| *c == b'?');
            let (cs, how, text, tail) = (p.next()?, p.next()?, p.next()?, p.next()?);
            let tail = tail.strip_prefix(b"=")?;
            let cs = std::str::from_utf8(cs).ok()?.split('*').next()?.to_string();
            let bytes = match how {
                b"B" | b"b" => base64(text),
                b"Q" | b"q" => quoted(text, true),
                _ => return None,
            };
            Some((cs, bytes, tail))
        });
        if !(held.is_some() && parsed.is_some() && plain.iter().all(u8::is_ascii_whitespace)) {
            flush(&mut held, &mut out);
            out.push_str(&decode("", plain, more));
        }
        match (at, parsed) {
            (_, Some((cs, bytes, tail))) => {
                match &mut held {
                    Some((c, b)) if c.eq_ignore_ascii_case(&cs) => b.extend(bytes),
                    _ => {
                        flush(&mut held, &mut out);
                        held = Some((cs, bytes));
                    }
                }
                rest = tail;
            }
            (Some(at), None) => {
                flush(&mut held, &mut out);
                out.push_str("=?");
                rest = &rest[at + 2..];
            }
            (None, None) => break,
        }
    }
    flush(&mut held, &mut out);
    // One line, whatever was in it.
    out.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// A part's headers, unfolded, and what comes after them.
pub fn split(raw: &[u8]) -> (Vec<(String, Vec<u8>)>, &[u8]) {
    let mut headers: Vec<(String, Vec<u8>)> = Vec::new();
    let mut at = 0;
    while at < raw.len() {
        let end = raw[at..].iter().position(|c| *c == b'\n').map_or(raw.len(), |n| at + n + 1);
        let line = raw[at..end].trim_ascii_end();
        if line.is_empty() && !raw[at..end].iter().any(|c| matches!(c, b' ' | b'\t')) {
            at = end;
            break;
        }
        if raw[at] == b' ' || raw[at] == b'\t' {
            if let Some(h) = headers.last_mut() {
                h.1.push(b' ');
                h.1.extend_from_slice(line.trim_ascii());
            }
        } else if let Some(colon) = line.iter().position(|c| *c == b':') {
            headers.push((String::from_utf8_lossy(&line[..colon]).trim().to_ascii_lowercase(), line[colon + 1..].trim_ascii().to_vec()));
        }
        at = end;
    }
    (headers, &raw[at..])
}

fn header<'a>(h: &'a [(String, Vec<u8>)], name: &str) -> &'a [u8] {
    h.iter().find(|h| h.0 == name).map_or(b"", |h| &h.1)
}

/// `text/html; charset="utf-8"`: what it is, and one of its parameters.
fn param(value: &[u8], name: &str, more: Charset) -> Option<String> {
    let mut pieces = Vec::new();
    let (mut start, mut inside, mut skip) = (0, false, false);
    for (i, c) in value.iter().enumerate() {
        match c {
            _ if skip => skip = false,
            b'\\' if inside => skip = true,
            b'"' => inside = !inside,
            b';' if !inside => {
                pieces.push(&value[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    pieces.push(&value[start..]);
    // name="x", or name*=utf-8''x, or name*0="x"; name*1="y".
    let mut parts: Vec<(u32, bool, Vec<u8>)> = Vec::new();
    for p in &pieces[1..] {
        let Some(eq) = p.iter().position(|c| *c == b'=') else { continue };
        let key = String::from_utf8_lossy(&p[..eq]).trim().to_ascii_lowercase();
        let mut v = p[eq + 1..].trim_ascii();
        let mut plain;
        if let Some(q) = v.strip_prefix(b"\"") {
            plain = Vec::new();
            let mut it = q.iter();
            while let Some(c) = it.next() {
                match c {
                    b'"' => break,
                    b'\\' => plain.extend(it.next()),
                    c => plain.push(*c),
                }
            }
            v = &plain;
        }
        let Some(rest) = key.strip_prefix(name) else { continue };
        let coded = rest.ends_with('*');
        match rest.trim_matches('*') {
            "" => parts.push((0, coded, v.to_vec())),
            n if rest.starts_with('*') => parts.push((n.parse().ok()?, coded, v.to_vec())),
            _ => {}
        }
    }
    parts.sort_by_key(|p| p.0);
    let first = parts.first()?;
    if !parts.iter().any(|p| p.1) {
        return Some(words(&parts.iter().flat_map(|p| p.2.clone()).collect::<Vec<_>>(), more));
    }
    let mut charset = String::new();
    let mut from = first.2.splitn(3, |c| *c == b'\'');
    let mut bytes = Vec::new();
    for (i, (_, coded, v)) in parts.iter().enumerate() {
        let mut v = &v[..];
        if i == 0 && *coded {
            if let (Some(cs), Some(_), Some(rest)) = (from.next(), from.next(), from.next()) {
                charset = String::from_utf8_lossy(cs).into_owned();
                v = rest;
            }
        }
        if *coded { bytes.extend(quoted(&v.iter().map(|c| if *c == b'%' { b'=' } else { *c }).collect::<Vec<_>>(), false)) } else { bytes.extend_from_slice(v) }
    }
    Some(decode(&charset, &bytes, more))
}

/// `Ada Lovelace <ada@example.com>, "Byron, G." <g@example.com>`.
pub fn people(value: &[u8], more: Charset) -> Vec<Person> {
    let mut all = Vec::new();
    let mut one = |piece: &[u8]| {
        let piece = piece.trim_ascii();
        if piece.is_empty() {
            return;
        }
        let (name, email) = match (piece.iter().rposition(|c| *c == b'<'), piece.iter().rposition(|c| *c == b'>')) {
            (Some(a), Some(b)) if a < b => (&piece[..a], &piece[a + 1..b]),
            _ => (&b""[..], piece),
        };
        let name = words(name, more).replace("\\\"", "\"");
        let name = name.trim().trim_matches(|c| c == '"' || c == '\'').trim().to_string();
        let email = decode("", email, more).trim().to_string();
        all.push(Person { name: if name == email { String::new() } else { name }, email });
    };
    let (mut start, mut inside, mut deep) = (0, false, 0);
    for (i, c) in value.iter().enumerate() {
        match c {
            b'"' => inside = !inside,
            b'<' if !inside => deep += 1,
            b'>' if !inside => deep -= 1,
            // "Friends: a@x, b@y;" is a group.
            b':' if !inside && deep == 0 => start = i + 1,
            b',' | b';' if !inside && deep <= 0 => {
                one(&value[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    one(&value[start.min(value.len())..]);
    all
}

/// Seconds since 1970 of "Tue, 1 Jul 2003 10:52:37 +0200", or IMAP's "01-Jul-2003 10:52:37 +0200".
pub fn date(s: &str) -> Option<u64> {
    let s = s.split_once(',').map_or(s, |(_, r)| r);
    let (day, rest) = s.trim().split_once([' ', '-'])?;
    let (month, rest) = rest.trim().split_once([' ', '-'])?;
    let (year, rest) = rest.trim().split_once(' ')?;
    let (time, zone) = rest.trim().split_once(' ').unwrap_or((rest.trim(), ""));
    let month = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].iter().position(|m| month.to_ascii_lowercase().starts_with(m))? as i64 + 1;
    let (day, mut year): (i64, i64) = (day.trim().parse().ok()?, year.parse().ok()?);
    if year < 100 {
        year += if year < 50 { 2000 } else { 1900 };
    }
    let mut t = time.split(':').map(|n| n.trim().parse::<i64>().unwrap_or(0));
    let secs = t.next()? * 3600 + t.next()? * 60 + t.next().unwrap_or(0);
    let zone = zone.trim().split([' ', '(']).next().unwrap_or("");
    let off = match zone.strip_prefix(['+', '-']).and_then(|z| z.parse::<i64>().ok()) {
        Some(z) => (z / 100 * 3600 + z % 100 * 60) * if zone.starts_with('-') { -1 } else { 1 },
        None => (match zone {
            "EDT" => -4,
            "EST" | "CDT" => -5,
            "CST" | "MDT" => -6,
            "MST" | "PDT" => -7,
            "PST" => -8,
            _ => 0,
        }) * 3600,
    };
    // Days since 1970 (by counting years from March).
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + day - 1 - 719_468;
    u64::try_from(days * 86400 + secs - off).ok()
}

// ---------------------------------------------------------------- the message

/// The headers a list of messages needs.
pub fn heading(raw: &[u8], more: Charset) -> Message {
    let (h, _) = split(raw);
    headed(&h, more)
}

fn headed(h: &[(String, Vec<u8>)], more: Charset) -> Message {
    Message {
        from: people(header(h, "from"), more).into_iter().next().unwrap_or_default(),
        to: people(header(h, "to"), more),
        cc: people(header(h, "cc"), more),
        subject: words(header(h, "subject"), more),
        date: date(&String::from_utf8_lossy(header(h, "date"))).unwrap_or(0),
        ..Message::default()
    }
}

pub fn parse(raw: &[u8], more: Charset) -> Message {
    let (h, body) = split(raw);
    let mut m = headed(&h, more);
    let mut inline = Vec::new();
    part(&h, body, &mut m, &mut inline, false, 0, more);
    if let Some(html) = &mut m.html {
        for (id, a) in inline {
            let cid = format!("cid:{id}");
            if html.contains(&cid) && a.mime.bytes().all(|c| c.is_ascii_alphanumeric() || b"/+-.".contains(&c)) {
                *html = html.replace(&cid, &format!("data:{};base64,{}", a.mime, to_base64(&a.data)));
            } else {
                m.attachments.push(a);
            }
        }
    } else {
        m.attachments.extend(inline.into_iter().map(|i| i.1));
    }
    if m.text.trim().is_empty() {
        m.text = m.html.as_deref().map(to_text).unwrap_or_default();
    }
    m
}

/// `other`: there's already a version of this that will do ("alternative").
fn part(h: &[(String, Vec<u8>)], body: &[u8], m: &mut Message, inline: &mut Vec<(String, Attachment)>, other: bool, deep: u8, more: Charset) {
    let kind = header(h, "content-type");
    let mime = String::from_utf8_lossy(kind.split(|c| *c == b';').next().unwrap_or(b"")).trim().to_ascii_lowercase();
    let mime = if mime.contains('/') { mime } else { "text/plain".into() };
    if mime.starts_with("multipart/") && deep < 12 {
        let Some(boundary) = param(kind, "boundary", more).filter(|b| !b.is_empty()) else { return };
        let mark = format!("--{boundary}").into_bytes();
        let (mut start, mut at) = (None, 0);
        while at <= body.len() {
            let end = body[at..].iter().position(|c| *c == b'\n').map_or(body.len(), |n| at + n + 1);
            let line = &body[at..end];
            let marked = line.starts_with(&mark) && matches!(line[mark.len()..].trim_ascii(), b"" | b"--");
            if marked || end == body.len() {
                if let Some(s) = start {
                    let piece: &[u8] = &body[s..if marked { at } else { end }];
                    let piece = piece.strip_suffix(b"\n").unwrap_or(piece);
                    let (h, b) = split(piece.strip_suffix(b"\r").unwrap_or(piece));
                    part(&h, b, m, inline, mime.ends_with("alternative"), deep + 1, more);
                }
                start = Some(end);
                if marked && line[mark.len()..].starts_with(b"--") {
                    return;
                }
            }
            if end == body.len() {
                return;
            }
            at = end;
        }
        return;
    }
    let coding = String::from_utf8_lossy(header(h, "content-transfer-encoding")).trim().to_ascii_lowercase();
    let data = match coding.as_str() {
        "base64" => base64(body),
        "quoted-printable" => quoted(body, false),
        _ => body.to_vec(),
    };
    let place = header(h, "content-disposition");
    let name = param(place, "filename", more).or_else(|| param(kind, "name", more)).unwrap_or_default();
    let attached = place.trim_ascii_start().to_ascii_lowercase().starts_with(b"attachment");
    let text = || decode(&param(kind, "charset", more).unwrap_or_default(), &data, more);
    match mime.as_str() {
        "text/html" if !attached && name.is_empty() => match &mut m.html {
            Some(all) if !other => all.push_str(&text()),
            all => *all = Some(text()),
        },
        "text/plain" if !attached && name.is_empty() => {
            let t = text().replace("\r\n", "\n");
            // Text beside HTML that isn't another version of it belongs to the page too.
            if let (Some(html), false) = (&mut m.html, other) {
                html.push_str("<pre>");
                html::escape_into(&t, html, false);
                html.push_str("</pre>");
            }
            if !m.text.is_empty() {
                m.text.push('\n');
            }
            m.text += &t;
        }
        _ => {
            let id = String::from_utf8_lossy(header(h, "content-id")).trim().trim_matches(['<', '>']).to_string();
            let name = name.rsplit(['/', '\\']).next().unwrap_or("").to_string();
            let name = if !name.is_empty() { name } else if mime == "message/rfc822" { format!("{}.eml", heading(&data, more).subject.replace('/', "-")) } else if mime == "text/calendar" { "invite.ics".into() } else { format!("attachment.{}", mime.rsplit('/').next().unwrap_or("bin")) };
            let a = Attachment { name, mime, data };
            if !id.is_empty() && !attached || (!id.is_empty() && a.mime.starts_with("image/")) { inline.push((id, a)) } else { m.attachments.push(a) }
        }
    }
}

/// What a page says, without the page.
pub fn to_text(page: &str) -> String {
    let mut out = String::new();
    let mut rest = page;
    while let Some(at) = rest.find('<') {
        html::decode_into(&rest[..at], &mut out);
        rest = &rest[at..];
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |n| &rest[n + 3..]);
            continue;
        }
        let name: String = rest[1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '/').collect::<String>().to_ascii_lowercase();
        if name.is_empty() && !rest.starts_with("<!") && !rest.starts_with("<?") {
            out.push('<');
            rest = &rest[1..];
            continue;
        }
        rest = rest.find('>').map_or("", |n| &rest[n + 1..]);
        match name.as_str() {
            "style" | "script" | "title" | "template" => {
                let end = format!("</{name}");
                rest = rest.to_ascii_lowercase().find(&end).map_or("", |n| &rest[n..]);
            }
            "br" | "/p" | "/div" | "/tr" | "/li" | "/h1" | "/h2" | "/h3" | "/h4" | "/table" | "hr" => out.push('\n'),
            "/td" | "/th" => out.push(' '),
            _ => {}
        }
    }
    html::decode_into(rest, &mut out);
    let mut text = String::new();
    let mut gap = 0;
    for line in out.lines() {
        // (The padding that keeps other apps' previews short.)
        let line = line.split(|c: char| c.is_whitespace() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{34f}' | '\u{ad}' | '\u{feff}' | '\u{2060}')).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            gap += 1;
            continue;
        }
        if !text.is_empty() {
            text.push_str(if gap > 0 { "\n\n" } else { "\n" });
        }
        gap = 0;
        text += &line;
    }
    text
}

/// The start of a message, in a line.
pub fn preview(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines().filter(|l| !l.trim_start().starts_with('>')) {
        for w in line.split_whitespace().filter(|w| !w.starts_with("http") && w.chars().any(char::is_alphanumeric)) {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(w);
            if out.chars().count() > 140 {
                return out.chars().take(140).collect();
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str, _: &[u8]) -> Option<String> {
        None
    }

    #[test]
    fn headers_say_what_they_mean() {
        let w = |s: &str| words(s.as_bytes(), &none);
        assert_eq!(w("=?UTF-8?B?w4XDhMOW?= and =?iso-8859-1?q?caf=E9_noir?="), "ÅÄÖ and café noir");
        assert_eq!(w("=?utf-8?Q?gr=C3?= =?utf-8?Q?=BCn?="), "grün");
        assert_eq!(w("=?utf-8?Q?one?=\r\n =?utf-8?Q?_two?="), "one two");
        assert_eq!(w("a =? b =?x?"), "a =? b =?x?");
        assert_eq!(w("5 €"), "5 €");
        let p = people("Ada Lovelace <ada@example.com>, \"Byron, G.\" <g@example.com>, c@example.com, Friends: d@x.org, e@x.org;".as_bytes(), &none);
        assert_eq!(p.iter().map(|p| (p.name.as_str(), p.email.as_str())).collect::<Vec<_>>(), [("Ada Lovelace", "ada@example.com"), ("Byron, G.", "g@example.com"), ("", "c@example.com"), ("", "d@x.org"), ("", "e@x.org")]);
    }

    #[test]
    fn dates() {
        assert_eq!(date("Tue, 1 Jul 2003 10:52:37 +0200"), Some(1_057_049_557));
        assert_eq!(date("01-Jul-2003 10:52:37 +0200"), Some(1_057_049_557));
        assert_eq!(date("1 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(date("Thu, 29 Feb 2024 23:59:59 -0000 (UTC)"), Some(1_709_251_199));
        assert_eq!(date("whenever"), None);
    }

    #[test]
    fn a_message_with_everything() {
        let raw = b"From: =?utf-8?q?J=C3=BCrgen?= <j@example.com>\r\nTo: me@example.com\r\nSubject: Photos\r\n from the\r\n trip\r\nDate: Tue, 1 Jul 2003 10:52:37 +0200\r\nContent-Type: multipart/mixed; boundary=\"A b\"\r\n\r\nignored\r\n--A b\r\nContent-Type: multipart/alternative; boundary=B\r\n\r\n--B\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nHello =\r\nthere=21\r\n--B\r\nContent-Type: multipart/related; boundary=C\r\n\r\n--C\r\nContent-Type: text/html; charset=iso-8859-1\r\n\r\n<p>caf\xe9 <img src=\"cid:pic@1\"></p>\r\n--C\r\nContent-Type: image/png\r\nContent-ID: <pic@1>\r\nContent-Transfer-Encoding: base64\r\n\r\niVBO\r\n Rw==\r\n--C--\r\n--B--\r\n--A b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename*0*=utf-8''r%C3%A9; filename*1=\"sum.pdf\"\r\n\r\n%PDF\r\n--A b--\r\nbye";
        let m = parse(raw, &none);
        assert_eq!((m.from.name.as_str(), m.subject.as_str(), m.text.as_str()), ("Jürgen", "Photos from the trip", "Hello there!"));
        assert_eq!(m.html.as_deref(), Some("<p>café <img src=\"data:image/png;base64,iVBORw==\"></p>"));
        assert_eq!(m.attachments, [Attachment { name: "résum.pdf".into(), mime: "application/pdf".into(), data: b"%PDF".to_vec() }]);
    }

    #[test]
    fn odd_ones_still_show() {
        assert_eq!(parse(b"Subject: x\n\nplain", &none).text, "plain");
        assert_eq!(parse(b"", &none), Message::default());
        assert_eq!(parse(b"Content-Type: multipart/mixed; boundary=x\n\n--x\n\nno end", &none).text, "no end");
        assert_eq!(parse(b"Content-Type: multipart/mixed\n\nno boundary", &none).text, "");
        // Names can't lead out of a folder.
        let m = parse(b"Content-Type: image/png; name=\"../../.bashrc\"\n\nx", &none);
        assert_eq!(m.attachments[0].name, ".bashrc");
        // Deep nesting ends.
        let mut deep = String::new();
        for i in 0..200 {
            deep += &format!("Content-Type: multipart/mixed; boundary=b{i}\n\n--b{i}\n");
        }
        parse(deep.as_bytes(), &none);
    }

    #[test]
    fn pages_as_text() {
        let t = to_text("<html><head><title>T</title><style>p{color:red}</style></head><body><p>One &amp; two</p><div>Three<br>four</div><!-- no --><script>x</script>5 < 6 &zwnj; </body>");
        assert_eq!(t, "One & two\nThree\nfour\n5 < 6");
        assert_eq!(preview("> quoted\nHello,\n\n---\nsee https://x.example/abc now"), "Hello, see now");
        for n in 0..5 {
            let b: Vec<u8> = (0..n).map(|i| i * 70).collect();
            assert_eq!(base64(to_base64(&b).as_bytes()), b);
        }
    }
}
