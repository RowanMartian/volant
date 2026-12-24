//! Reading mail from a server: IMAP4rev1, the part of it that takes. It goes
//! over any [`Connection`]; the app's are the system's TLS.

use crate::http::Connection;
use std::time::Duration;

/// A piece of what a server says.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Word(Vec<u8>),
    List(Vec<Item>),
}

impl Item {
    pub fn text(&self) -> String {
        match self {
            Item::Word(w) => String::from_utf8_lossy(w).into_owned(),
            Item::List(_) => String::new(),
        }
    }
    fn is(&self, word: &str) -> bool {
        matches!(self, Item::Word(w) if w.eq_ignore_ascii_case(word.as_bytes()))
    }
    fn num(&self) -> Option<u32> {
        self.text().parse().ok()
    }
    fn list(&self) -> &[Item] {
        if let Item::List(l) = self { l } else { &[] }
    }
}

/// What a folder is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Role {
    Inbox,
    Sent,
    Archive,
    Junk,
    Trash,
}

pub const ROLES: [Role; 5] = [Role::Inbox, Role::Sent, Role::Archive, Role::Junk, Role::Trash];

impl Role {
    pub fn name(self) -> &'static str {
        ["inbox", "sent", "archive", "junk", "trash"][self as usize]
    }
    pub fn title(self) -> &'static str {
        ["Inbox", "Sent", "Archive", "Junk", "Trash"][self as usize]
    }
    pub fn from(name: &str) -> Option<Self> {
        ROLES.into_iter().find(|r| r.name() == name)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folder {
    pub exists: u32,
    /// When this changes, the numbers of its messages mean others.
    pub validity: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fetched {
    pub uid: u32,
    pub seen: bool,
    pub flagged: bool,
    pub size: u32,
    /// When it came.
    pub date: String,
    /// Its headers, or all of it.
    pub body: Option<Vec<u8>>,
}

/// Whether a server is on this very computer.
pub fn is_here(host: &str) -> bool {
    host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|a| a.is_loopback())
}

/// Why something didn't work.
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    /// The server wouldn't have it, in its words.
    No(String),
    /// The connection went.
    Gone(String),
}

impl Why {
    pub fn text(&self) -> &str {
        match self {
            Why::No(t) | Why::Gone(t) => t,
        }
    }
}

pub struct Client<C> {
    conn: C,
    have: Vec<u8>,
    at: usize,
    tag: u32,
    can: Vec<String>,
    patience: Duration,
}

/// The most a server may send as one answer.
const MOST: usize = 64 << 20;

type Lines = Vec<Vec<Item>>;

impl<C: Connection> Client<C> {
    pub fn new(conn: C) -> Result<Self, Why> {
        let mut c = Self { conn, have: Vec::new(), at: 0, tag: 0, can: Vec::new(), patience: Duration::from_secs(30) };
        let hello = c.line()?;
        if hello.get(1).is_some_and(|w| w.is("BYE")) {
            return Err(Why::No(said(&hello[2..])));
        }
        Ok(c)
    }

    fn byte(&mut self) -> Result<u8, Why> {
        while self.at >= self.have.len() {
            self.have.clear();
            self.at = 0;
            match self.conn.recv(self.patience) {
                Ok(Some(b)) => self.have = b,
                Ok(None) => return Err(Why::Gone("The mail server closed the connection".into())),
                Err(e) => return Err(Why::Gone(e)),
            }
        }
        self.at += 1;
        Ok(self.have[self.at - 1])
    }

    fn bytes(&mut self, n: usize) -> Result<Vec<u8>, Why> {
        if n > MOST {
            return Err(Why::Gone("The mail server sent too much at once".into()));
        }
        let mut out = Vec::with_capacity(n);
        while out.len() < n {
            out.push(self.byte()?);
            let more = (n - out.len()).min(self.have.len() - self.at);
            out.extend_from_slice(&self.have[self.at..self.at + more]);
            self.at += more;
        }
        Ok(out)
    }

    /// One response: a line, and the blocks of bytes that are in it.
    fn line(&mut self) -> Result<Vec<Item>, Why> {
        let mut open: Vec<Vec<Item>> = vec![Vec::new()];
        let mut word: Vec<u8> = Vec::new();
        // BODY[HEADER.FIELDS (FROM TO)] is one word.
        let mut inside = 0;
        let mut total = 0;
        loop {
            let c = self.byte()?;
            total += 1;
            if total > MOST || open.len() > 64 {
                return Err(Why::Gone("The mail server’s answer makes no sense".into()));
            }
            if inside > 0 && c != b'\n' {
                inside += (c == b'[') as i32 - (c == b']') as i32;
                word.push(c);
                continue;
            }
            let ends = matches!(c, b' ' | b'(' | b')' | b'\r' | b'\n' | b'"') || (c == b'{' && word.is_empty());
            if ends && !word.is_empty() {
                open.last_mut().unwrap().push(Item::Word(std::mem::take(&mut word)));
            }
            match c {
                b' ' | b'\r' => {}
                b'(' => open.push(Vec::new()),
                b')' => {
                    let done = open.pop().unwrap_or_default();
                    match open.last_mut() {
                        Some(l) => l.push(Item::List(done)),
                        // One too many, as in a sentence ending "(Success)".
                        None => open.push(done),
                    }
                }
                b'"' => {
                    let mut s = Vec::new();
                    loop {
                        match self.byte()? {
                            b'"' => break,
                            b'\\' => s.push(self.byte()?),
                            // It isn't closed: it was only a mark in a sentence.
                            b'\n' => {
                                open.last_mut().unwrap().push(Item::Word(s));
                                while open.len() > 1 {
                                    let l = open.pop().unwrap();
                                    open.last_mut().unwrap().push(Item::List(l));
                                }
                                return Ok(open.pop().unwrap());
                            }
                            c => s.push(c),
                        }
                    }
                    open.last_mut().unwrap().push(Item::Word(s));
                }
                b'{' if word.is_empty() => {
                    let mut n = Vec::new();
                    loop {
                        match self.byte()? {
                            b'}' => break,
                            c if c.is_ascii_digit() || c == b'+' => n.push(c),
                            c => {
                                n.push(c);
                                break;
                            }
                        }
                    }
                    match String::from_utf8_lossy(&n).trim_end_matches('+').parse::<usize>() {
                        Ok(n) => {
                            while self.byte()? != b'\n' {}
                            total += n;
                            let b = self.bytes(n)?;
                            open.last_mut().unwrap().push(Item::Word(b));
                        }
                        Err(_) => {
                            word.push(b'{');
                            word.extend(n);
                        }
                    }
                }
                b'\n' => {
                    while open.len() > 1 {
                        let l = open.pop().unwrap();
                        open.last_mut().unwrap().push(Item::List(l));
                    }
                    return Ok(open.pop().unwrap());
                }
                c => {
                    word.push(c);
                    if c == b'[' {
                        inside = 1;
                    }
                }
            }
        }
    }

    fn send(&mut self, b: &[u8]) -> Result<(), Why> {
        self.conn.send(b).map_err(Why::Gone)
    }

    /// Runs a command: pieces of it are sent as they are, `Err` ones as values,
    /// whatever's in them. Returns what the server said on the way.
    fn run(&mut self, command: &[Result<&str, &str>]) -> Result<(Lines, Vec<Item>), Why> {
        self.tag += 1;
        let tag = format!("v{}", self.tag);
        let mut lines = Vec::new();
        let mut out = format!("{tag} ").into_bytes();
        for piece in command {
            match piece {
                Ok(s) => out.extend_from_slice(s.as_bytes()),
                Err(v) if v.bytes().all(|c| (32..127).contains(&c)) => {
                    out.push(b'"');
                    for c in v.bytes() {
                        if matches!(c, b'"' | b'\\') {
                            out.push(b'\\');
                        }
                        out.push(c);
                    }
                    out.push(b'"');
                }
                Err(v) => {
                    // As a block of bytes, once the server's ready for it.
                    out.extend_from_slice(format!("{{{}}}\r\n", v.len()).as_bytes());
                    self.send(&std::mem::take(&mut out))?;
                    loop {
                        let l = self.line()?;
                        if l.first().is_some_and(|w| w.is("+")) {
                            break;
                        }
                        if l.first().is_some_and(|w| w.is(&tag)) {
                            return Err(Why::No(said(&l[1..])));
                        }
                        lines.push(l);
                    }
                    out.extend_from_slice(v.as_bytes());
                }
            }
        }
        out.extend_from_slice(b"\r\n");
        self.send(&out)?;
        loop {
            let l = self.line()?;
            match l.first() {
                Some(w) if w.is(&tag) => {
                    return if l.get(1).is_some_and(|w| w.is("OK")) { Ok((lines, l)) } else { Err(Why::No(said(l.get(2..).unwrap_or(&[])))) };
                }
                Some(w) if w.is("*") && l.get(1).is_some_and(|w| w.is("BYE")) => {
                    // (It says why, and hangs up.)
                    if !command.first().is_some_and(|c| *c == Ok("LOGOUT")) {
                        return Err(Why::Gone(said(&l[2..])));
                    }
                }
                Some(w) if w.is("+") => return Err(Why::Gone("The mail server wanted more to go on".into())),
                _ => lines.push(l),
            }
        }
    }

    pub fn login(&mut self, user: &str, pass: &str) -> Result<(), Why> {
        self.run(&[Ok("LOGIN "), Err(user), Ok(" "), Err(pass)])?;
        let (lines, _) = self.run(&[Ok("CAPABILITY")])?;
        self.can = lines.iter().filter(|l| l.get(1).is_some_and(|w| w.is("CAPABILITY"))).flat_map(|l| l[2..].iter().map(|w| w.text().to_ascii_uppercase())).collect();
        Ok(())
    }

    fn can(&self, what: &str) -> bool {
        self.can.iter().any(|c| c == what)
    }

    /// The folders there are for each thing, by their names on the server.
    pub fn folders(&mut self) -> Result<Vec<(Role, String)>, Why> {
        let (lines, _) = self.run(&[Ok("LIST \"\" \"*\"")])?;
        let all: Vec<(Vec<String>, String)> = lines
            .iter()
            .filter(|l| l.get(1).is_some_and(|w| w.is("LIST")) && l.len() >= 5)
            .map(|l| (l[2].list().iter().map(|f| f.text().to_ascii_lowercase()).collect(), l[4].text()))
            .filter(|(flags, _): &(Vec<String>, _)| !flags.iter().any(|f| f == "\\noselect" || f == "\\nonexistent"))
            .collect();
        let mut found = vec![(Role::Inbox, "INBOX".to_string())];
        for (role, flag, names) in [
            (Role::Sent, &["\\sent"][..], &["sent", "sent messages", "sent mail", "sent items"][..]),
            (Role::Archive, &["\\all", "\\archive"], &["archive", "archives", "all mail"]),
            (Role::Junk, &["\\junk"], &["junk", "spam", "junk mail", "junk e-mail", "bulk mail"]),
            (Role::Trash, &["\\trash"], &["trash", "deleted messages", "deleted items", "bin"]),
        ] {
            // What the server says it's for; else, what it's called.
            let is = |name: &str| names.contains(&name.rsplit(['/', '.']).next().unwrap_or(name).to_lowercase().as_str());
            // (Gmail has no archive of its own: it's all there is. But a folder made for it goes first.)
            let by_flag = flag.iter().rev().find_map(|f| all.iter().find(|a| a.0.iter().any(|x| x == f)));
            if let Some((_, name)) = by_flag.or_else(|| all.iter().find(|a| is(&a.1))) {
                found.push((role, name.clone()));
            }
        }
        Ok(found)
    }

    /// Opens a folder, to read or change what's in it.
    pub fn select(&mut self, folder: &str) -> Result<Folder, Why> {
        let (lines, _) = self.run(&[Ok("SELECT "), Err(folder)])?;
        let mut f = Folder::default();
        for l in &lines {
            if l.get(2).is_some_and(|w| w.is("EXISTS")) {
                f.exists = l[1].num().unwrap_or(0);
            }
            // * OK [UIDVALIDITY 1234] …
            if let Some(v) = l.get(2).map(Item::text).and_then(|t| t.strip_prefix("[UIDVALIDITY ")?.trim_end_matches(']').parse().ok()) {
                f.validity = v;
            }
        }
        Ok(f)
    }

    fn fetch(&mut self, command: &str) -> Result<Vec<Fetched>, Why> {
        let (lines, _) = self.run(&[Ok(command)])?;
        Ok(lines.iter().filter(|l| l.get(2).is_some_and(|w| w.is("FETCH"))).filter_map(|l| fetched(l.get(3)?.list())).filter(|f| f.uid > 0).collect())
    }

    /// Who, what and when, of the messages from the `from`th to the `to`th.
    pub fn headings(&mut self, from: u32, to: u32) -> Result<Vec<Fetched>, Why> {
        self.fetch(&format!("FETCH {from}:{to} (UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER.FIELDS (FROM TO CC SUBJECT DATE CONTENT-TYPE)])"))
    }

    /// Which they are, and what's marked: all that changes about them.
    pub fn flags(&mut self, from: u32, to: u32) -> Result<Vec<Fetched>, Why> {
        self.fetch(&format!("FETCH {from}:{to} (UID FLAGS)"))
    }

    /// [`Client::headings`], of the messages with these numbers.
    pub fn headings_of(&mut self, uids: &[u32]) -> Result<Vec<Fetched>, Why> {
        self.fetch(&format!("UID FETCH {} (UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER.FIELDS (FROM TO CC SUBJECT DATE CONTENT-TYPE)])", set(uids)))
    }

    /// All of a message. It isn't marked as read by that.
    pub fn message(&mut self, uid: u32) -> Result<Option<Vec<u8>>, Why> {
        Ok(self.fetch(&format!("UID FETCH {uid} (UID BODY.PEEK[])"))?.into_iter().find(|f| f.uid == uid).and_then(|f| f.body))
    }

    pub fn mark(&mut self, uids: &[u32], flag: &str, on: bool) -> Result<(), Why> {
        self.run(&[Ok(&format!("UID STORE {} {}FLAGS.SILENT ({flag})", set(uids), if on { '+' } else { '-' }))]).map(|_| ())
    }

    pub fn take_to(&mut self, uids: &[u32], folder: &str) -> Result<(), Why> {
        let uids = set(uids);
        if self.can("MOVE") {
            return self.run(&[Ok(&format!("UID MOVE {uids} ")), Err(folder)]).map(|_| ());
        }
        self.run(&[Ok(&format!("UID COPY {uids} ")), Err(folder)])?;
        self.run(&[Ok(&format!("UID STORE {uids} +FLAGS.SILENT (\\Deleted)"))])?;
        // Only these: anything else that's marked so is someone else's business.
        if self.can("UIDPLUS") {
            self.run(&[Ok(&format!("UID EXPUNGE {uids}"))])?;
        }
        Ok(())
    }

    /// The messages that have these words in them, the newest last.
    pub fn search(&mut self, words: &str) -> Result<Vec<u32>, Why> {
        let (lines, _) = if words.is_ascii() { self.run(&[Ok("UID SEARCH TEXT "), Err(words)])? } else { self.run(&[Ok("UID SEARCH CHARSET UTF-8 TEXT "), Err(words)])? };
        let mut all: Vec<u32> = lines.iter().filter(|l| l.get(1).is_some_and(|w| w.is("SEARCH"))).flat_map(|l| l[2..].iter().filter_map(Item::num)).collect();
        all.sort_unstable();
        Ok(all)
    }

    /// Asks for nothing, to see if it's still there.
    pub fn is_there(&mut self) -> bool {
        let patience = std::mem::replace(&mut self.patience, Duration::from_secs(8));
        let there = self.run(&[Ok("NOOP")]).is_ok();
        self.patience = patience;
        there
    }

    pub fn leave(&mut self) {
        let _ = self.run(&[Ok("LOGOUT")]);
    }
}

fn said(items: &[Item]) -> String {
    let words: Vec<String> = items
        .iter()
        .map(|i| match i {
            Item::Word(w) => String::from_utf8_lossy(w).into_owned(),
            Item::List(l) => format!("({})", said(l)),
        })
        // [AUTHENTICATIONFAILED]: for programs.
        .filter(|w| !(w.starts_with('[') && w.ends_with(']')))
        .collect();
    words.join(" ")
}

/// 1:3,7 for 1, 2, 3 and 7.
fn set(uids: &[u32]) -> String {
    let mut all = uids.to_vec();
    all.sort_unstable();
    all.dedup();
    let mut out: Vec<(u32, u32)> = Vec::new();
    for u in all {
        match out.last_mut() {
            Some(r) if r.1 + 1 == u => r.1 = u,
            _ => out.push((u, u)),
        }
    }
    out.iter().map(|(a, b)| if a == b { a.to_string() } else { format!("{a}:{b}") }).collect::<Vec<_>>().join(",")
}

fn fetched(items: &[Item]) -> Option<Fetched> {
    let mut f = Fetched::default();
    for pair in items.chunks(2) {
        let [key, value] = pair else { break };
        let key = key.text().to_ascii_uppercase();
        match key.as_str() {
            "UID" => f.uid = value.num()?,
            "FLAGS" => {
                f.seen = value.list().iter().any(|w| w.is("\\Seen"));
                f.flagged = value.list().iter().any(|w| w.is("\\Flagged"));
            }
            "RFC822.SIZE" => f.size = value.num().unwrap_or(0),
            "INTERNALDATE" => f.date = value.text(),
            k if k.starts_with("BODY[") => {
                if let Item::Word(w) = value {
                    f.body = Some(w.clone());
                }
            }
            _ => {}
        }
    }
    Some(f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// A server that answers each thing it's sent with the next of its lines.
    struct Script {
        says: VecDeque<&'static [u8]>,
        heard: Vec<u8>,
        /// How many bytes come at a time.
        step: usize,
        now: VecDeque<u8>,
    }

    impl Connection for Script {
        fn send(&mut self, data: &[u8]) -> Result<(), String> {
            self.heard.extend_from_slice(data);
            self.now.extend(self.says.pop_front().unwrap_or(b"").iter());
            Ok(())
        }
        fn recv(&mut self, _: Duration) -> Result<Option<Vec<u8>>, String> {
            let n = self.step.min(self.now.len());
            Ok((n > 0).then(|| self.now.drain(..n).collect()))
        }
    }

    fn client(step: usize, says: &[&'static [u8]]) -> Client<Script> {
        Client::new(Script { says: says.iter().copied().collect(), heard: Vec::new(), step, now: b"* OK [CAPABILITY IMAP4rev1] ready (hi)\r\n".iter().copied().collect() }).unwrap()
    }

    #[test]
    fn a_whole_visit() {
        for step in [1, 7, 4096] {
            let mut c = client(step, &[
                b"v1 OK in\r\n",
                b"* CAPABILITY IMAP4rev1 MOVE UIDPLUS\r\nv2 OK done\r\n",
                b"* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n* LIST (\\HasNoChildren \\Sent) \"/\" \"[Gmail]/Sent Mail\"\r\n* LIST (\\All) \"/\" \"[Gmail]/All Mail\"\r\n* LIST (\\Noselect) \"/\" \"[Gmail]\"\r\n* LIST () \"/\" {5}\r\nTrash\r\nv3 OK Success\r\n",
                b"* FLAGS (\\Seen \\Flagged)\r\n* 23 EXISTS\r\n* OK [UIDVALIDITY 99] UIDs valid.\r\nv4 OK [READ-WRITE] INBOX selected. (Success)\r\n",
                b"* 22 FETCH (UID 100 FLAGS (\\Seen) INTERNALDATE \"01-Jul-2003 10:52:37 +0200\" RFC822.SIZE 4321 BODY[HEADER.FIELDS (FROM SUBJECT)] {19}\r\nSubject: (a) \"b\r\n\r\n)\r\n* 23 FETCH (UID 104 FLAGS () BODY[HEADER.FIELDS (FROM)] \"\")\r\nv5 OK Success\r\n",
                b"* 23 FETCH (UID 104 BODY[] {3}\r\n\xff)(\r\n)\r\nv6 OK\r\n",
                b"v7 OK\r\n",
                b"* 23 EXPUNGE\r\nv8 OK moved\r\n",
                b"+ go on\r\n",
                b"* SEARCH 7 3\r\nv9 OK\r\n",
            ]);
            c.login("me@example.com", "a \"b\\c").unwrap();
            assert_eq!(c.folders().unwrap(), [(Role::Inbox, "INBOX".into()), (Role::Sent, "[Gmail]/Sent Mail".into()), (Role::Archive, "[Gmail]/All Mail".into()), (Role::Trash, "Trash".into())]);
            assert_eq!(c.select("INBOX").unwrap(), Folder { exists: 23, validity: 99 });
            let h = c.headings(22, 23).unwrap();
            assert_eq!(h[0], Fetched { uid: 100, seen: true, flagged: false, size: 4321, date: "01-Jul-2003 10:52:37 +0200".into(), body: Some(b"Subject: (a) \"b\r\n\r\n".to_vec()) });
            assert_eq!((h[1].uid, h[1].seen, h.len()), (104, false, 2));
            assert_eq!(c.message(104).unwrap().unwrap(), b"\xff)(");
            c.mark(&[3, 1, 2, 9], "\\Seen", true).unwrap();
            c.take_to(&[104], "Trash").unwrap();
            assert_eq!(c.search("blå").unwrap(), [3, 7]);
            let heard = String::from_utf8_lossy(&c.conn.heard).into_owned();
            assert!(heard.contains("v1 LOGIN \"me@example.com\" \"a \\\"b\\\\c\"\r\n"), "{heard}");
            assert!(heard.contains("UID STORE 1:3,9 +FLAGS.SILENT (\\Seen)\r\n") && heard.contains("UID MOVE 104 \"Trash\"\r\n") && heard.ends_with("TEXT {4}\r\nblå\r\n"), "{heard}");
        }
    }

    #[test]
    fn what_goes_wrong_is_said() {
        let mut c = client(64, &[b"v1 NO [AUTHENTICATIONFAILED] Invalid credentials (Failure)\r\n"]);
        assert_eq!(c.login("a", "b"), Err(Why::No("Invalid credentials (Failure)".into())));
        let mut c = client(64, &[b"* BYE too many\r\n"]);
        assert_eq!(c.login("a", "b"), Err(Why::Gone("too many".into())));
        let mut c = client(64, &[]);
        assert!(matches!(c.select("x"), Err(Why::Gone(_))));
        // More than there is any sense in.
        let mut c = client(64, &[b"* 1 FETCH (BODY[] {99999999999}\r\n"]);
        assert!(matches!(c.message(1), Err(Why::Gone(_))));
    }
}
