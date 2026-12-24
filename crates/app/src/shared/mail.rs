//! Mail: every account's messages in one list. Each account has a thread of
//! its own, with a connection it keeps while there's use for it. What's been
//! read is kept in the private folder, so it's there at once the next time.
//!
//! Passwords are in the system's own store, like those for websites. Nothing
//! in a message runs, and nothing it links to loads unless asked for.

use super::locker::{self, Store};
use super::pages::{tell, News};
use super::{files, stash};
use crate::os::{net, now, on_main, ui, vault, with, Browser};
use canard::logins::Login;
use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_int, c_void, CString};
use std::sync::{mpsc, Arc};
use std::time::Instant;
use volant_core::imap::{Client, Role, Why, ROLES};
use volant_core::json::{self, Obj, Value};
use volant_core::mime::{self, Message, Person};

/// Messages a folder starts with, and gets more of at a time.
const PAGE: u32 = 60;
/// Messages up to this size are fetched before they're opened, and how many.
const SMALL: u32 = 200 << 10;
const AHEAD: usize = 40;
const EVERY_SECS: u64 = 300;

/// A mail service, and what it takes to read mail there.
pub struct Service {
    pub id: &'static str,
    pub name: &'static str,
    pub domains: &'static str,
    host: &'static str,
    port: u16,
    /// What to do to get a password for it.
    pub how: &'static str,
    /// Where that's done.
    pub at: &'static str,
}

pub const SERVICES: [Service; 7] = [
    Service { id: "gmail", name: "Gmail", domains: "gmail.com googlemail.com", host: "imap.gmail.com", port: 993, how: "Gmail wants an app password here, not your usual one. Turn on 2-Step Verification, then make one for Volant.", at: "https://myaccount.google.com/apppasswords" },
    Service { id: "icloud", name: "iCloud", domains: "icloud.com me.com mac.com", host: "imap.mail.me.com", port: 993, how: "iCloud wants an app-specific password. Make one under Sign-In and Security, then App-Specific Passwords.", at: "https://account.apple.com/" },
    Service { id: "proton", name: "Proton Mail", domains: "proton.me protonmail.com pm.me", host: "127.0.0.1", port: 1143, how: "Proton Mail needs its Bridge app on this computer, which comes with paid plans. In Bridge’s advanced settings, change the connection mode for IMAP to SSL. Then use the password Bridge shows for your account.", at: "https://proton.me/mail/bridge" },
    Service { id: "yahoo", name: "Yahoo", domains: "yahoo.com ymail.com rocketmail.com yahoo.co.uk yahoo.ca yahoo.fr yahoo.de aol.com", host: "imap.mail.yahoo.com", port: 993, how: "Yahoo wants an app password. Make one under Account Security.", at: "https://login.yahoo.com/account/security" },
    Service { id: "fastmail", name: "Fastmail", domains: "fastmail.com fastmail.fm", host: "imap.fastmail.com", port: 993, how: "Fastmail wants an app password. Make one under Settings, then Privacy & Security.", at: "https://app.fastmail.com/settings/security" },
    Service { id: "outlook", name: "Outlook", domains: "outlook.com hotmail.com live.com msn.com", host: "outlook.office365.com", port: 993, how: "Microsoft no longer lets other apps sign in to Outlook.com with a password, so Volant can’t read it yet.", at: "https://outlook.live.com/mail/" },
    Service { id: "other", name: "Other", domains: "", host: "", port: 993, how: "Use the IMAP server your mail service names in its help, and the password it wants for mail apps.", at: "" },
];

pub fn service(id: &str) -> &'static Service {
    SERVICES.iter().find(|s| s.id == id).unwrap_or(&SERVICES[6])
}

/// Whose an address is.
#[cfg(any(target_os = "linux", test))]
pub fn service_of(email: &str) -> &'static Service {
    let domain = email.rsplit_once('@').map(|(_, d)| d.trim().to_ascii_lowercase()).unwrap_or_default();
    SERVICES.iter().find(|s| s.domains.split(' ').any(|d| d == domain) && !domain.is_empty()).unwrap_or(&SERVICES[6])
}

#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub id: u32,
    pub service: &'static str,
    pub email: String,
    host: String,
    port: u16,
}

impl Account {
    fn login(&self) -> Login {
        Login { site: self.host.clone(), name: self.email.clone() }
    }
}

/// A message, as a list has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Head {
    pub uid: u32,
    pub from: Person,
    pub to: String,
    pub subject: String,
    /// Its first words, once it's been fetched.
    pub preview: Option<String>,
    pub date: u64,
    pub seen: bool,
    pub flagged: bool,
    pub attached: bool,
    size: u32,
}

/// One folder of one account.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folder {
    name: String,
    validity: u32,
    /// How many it has on the server.
    pub exists: u32,
    /// The oldest first, as on the server.
    pub heads: Vec<Head>,
}

/// How an account is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Health {
    #[default]
    Fine,
    Busy,
    /// Why not.
    Bad(String),
}

/// Which message: its account, its folder, its number there.
pub type Which = (u32, Role, u32);

#[derive(Default)]
pub struct State {
    pub accounts: Vec<Account>,
    pub folders: HashMap<(u32, Role), Folder>,
    pub health: HashMap<u32, Health>,
    /// The accounts were read from the folder.
    pub loaded: bool,
    /// A new account is being tried.
    pub adding: bool,
    threads: HashMap<u32, mpsc::Sender<Job>>,
    /// The message that's open.
    pub open: Option<(Which, Arc<Message>)>,
    /// What was looked for on the servers, and what they had.
    pub found: Option<(String, Vec<(u32, Role, Head)>)>,
    checked: u64,
    /// Folders someone has looked at.
    wanted: HashSet<Role>,
    /// These aren't on any server (for the smoke test).
    pub pretend: bool,
}

// ---------------------------------------------------------------- charsets

#[cfg_attr(target_os = "macos", link(name = "iconv"))]
extern "C" {
    fn iconv_open(to: *const c_char, from: *const c_char) -> *mut c_void;
    fn iconv(c: *mut c_void, from: *mut *const u8, left: *mut usize, to: *mut *mut u8, room: *mut usize) -> usize;
    fn iconv_close(c: *mut c_void) -> c_int;
}

/// Any charset the system knows, as text.
fn charset(name: &str, b: &[u8]) -> Option<String> {
    let name = match name {
        "gb2312" => "gb18030",
        "ks_c_5601-1987" => "cp949",
        n => n,
    };
    let from = CString::new(name).ok()?;
    let mut out = vec![0u8; b.len() * 4 + 16];
    // SAFETY: iconv is told how much there is, and how much room.
    let have = unsafe {
        let c = iconv_open(c"UTF-8".as_ptr(), from.as_ptr());
        if c as isize == -1 {
            return None;
        }
        let (mut at, mut left, mut to, mut room) = (b.as_ptr(), b.len(), out.as_mut_ptr(), out.len());
        while left > 0 && iconv(c, &mut at, &mut left, &mut to, &mut room) == usize::MAX && left > 0 && room > 4 {
            // A byte that means nothing there.
            *to = b'?';
            (at, left, to, room) = (at.add(1), left - 1, to.add(1), room - 1);
        }
        iconv_close(c);
        out.len() - room
    };
    out.truncate(have);
    Some(String::from_utf8_lossy(&out).into_owned())
}

// ---------------------------------------------------------------- what's kept

const ACCOUNTS: &str = "mail.accounts";

fn index(account: u32, role: Role) -> String {
    format!("mail.folder.{account}.{}", role.name())
}

fn body(account: u32, role: Role, validity: u32, uid: u32) -> String {
    format!("mail.message.{account}.{}.{validity}.{uid}", role.name())
}

fn save_accounts(b: &Browser) {
    if b.mail.pretend {
        return;
    }
    let all = json::array(b.mail.accounts.iter().map(|a| Obj::new().num("id", a.id).str("service", a.service).str("email", &a.email).str("host", &a.host).num("port", a.port).done()));
    if let Some(s) = &b.locker.store {
        let _ = s.write(ACCOUNTS, all.as_bytes());
    }
}

fn load_accounts(text: &str) -> Vec<Account> {
    let v = json::parse(text).unwrap_or(Value::Null);
    let n = |a: &Value, k: &str| if let Some(Value::Num(n)) = a.get(k) { *n as u32 } else { 0 };
    v.as_array().iter().filter_map(|a| Some(Account { id: n(a, "id"), service: service(a.str_at("service")?).id, email: a.str_at("email")?.into(), host: a.str_at("host")?.into(), port: n(a, "port") as u16 })).collect()
}

fn folder_json(f: &Folder) -> String {
    let heads = f.heads.iter().map(|h| {
        let o = Obj::new().num("uid", h.uid).str("name", &h.from.name).str("email", &h.from.email).str("to", &h.to).str("subject", &h.subject).num("date", h.date).bool("seen", h.seen).bool("flagged", h.flagged).bool("attached", h.attached).num("size", h.size);
        if let Some(p) = &h.preview { o.str("preview", p) } else { o }.done()
    });
    Obj::new().str("name", &f.name).num("validity", f.validity).num("exists", f.exists).raw("heads", &json::array(heads)).done()
}

fn load_folder(text: &str) -> Option<Folder> {
    let v = json::parse(text)?;
    let n = |a: &Value, k: &str| if let Some(Value::Num(n)) = a.get(k) { *n as u64 } else { 0 };
    let t = |a: &Value, k: &str| a.str_at(k).unwrap_or("").to_string();
    let b = |a: &Value, k: &str| a.get(k) == Some(&Value::Bool(true));
    let heads = v.get("heads")?.as_array().iter().map(|h| Head {
        uid: n(h, "uid") as u32,
        from: Person { name: t(h, "name"), email: t(h, "email") },
        to: t(h, "to"),
        subject: t(h, "subject"),
        preview: h.str_at("preview").map(String::from),
        date: n(h, "date"),
        seen: b(h, "seen"),
        flagged: b(h, "flagged"),
        attached: b(h, "attached"),
        size: n(h, "size") as u32,
    });
    Some(Folder { name: t(&v, "name"), validity: n(&v, "validity") as u32, exists: n(&v, "exists") as u32, heads: heads.collect() })
}

// ---------------------------------------------------------------- an account's thread

enum Job {
    /// Brings a folder up to date, with this many messages or more.
    Sync(Role, u32),
    Fetch(Role, u32, Reply),
    Mark(Role, Vec<u32>, &'static str, bool),
    Move(Role, Vec<u32>, Role),
    Search(String),
}

type Reply = Box<dyn FnOnce(&mut Browser, Result<Arc<Message>, String>) + Send>;

struct Worker {
    account: Account,
    store: Arc<Store>,
    client: Option<Client<net::MailConn>>,
    used: Instant,
    names: Vec<(Role, String)>,
    /// The folder that's selected.
    at: Option<Role>,
    folders: HashMap<Role, Folder>,
}

/// The first try at a connection: says why, if it doesn't work.
fn connect(a: &Account, pass: &str) -> Result<Client<net::MailConn>, Why> {
    let conn = net::mail_connect(&a.host, a.port).map_err(|e| {
        Why::Gone(if a.service == "proton" { "Proton Mail Bridge isn’t answering. Is it running, with its IMAP connection mode set to SSL?".into() } else { e })
    })?;
    let mut c = Client::new(conn)?;
    match c.login(&a.email, pass) {
        // Some of Apple's servers want the name alone.
        Err(Why::No(_)) if a.service == "icloud" => c.login(a.email.split('@').next().unwrap_or(""), pass)?,
        done => done?,
    }
    Ok(c)
}

impl Worker {
    fn client(&mut self) -> Result<&mut Client<net::MailConn>, Why> {
        // A connection nobody has used for a while may be gone without a word.
        if self.used.elapsed().as_secs() > 60 && self.client.as_mut().is_some_and(|c| !c.is_there()) {
            self.client = None;
        }
        self.used = Instant::now();
        if self.client.is_none() {
            let pass = vault::get(&self.account.login()).map_err(|e| Why::No(format!("Its password isn’t in the system’s password store ({e}). Remove the account and add it again.")))?;
            self.at = None;
            self.client = Some(connect(&self.account, &pass)?);
        }
        self.client.as_mut().ok_or_else(|| Why::Gone(String::new()))
    }

    fn go_to(&mut self, role: Role) -> Result<bool, Why> {
        self.client()?;
        if self.names.is_empty() {
            self.names = self.client()?.folders()?;
        }
        let Some(name) = self.names.iter().find(|n| n.0 == role).map(|n| n.1.clone()) else { return Ok(false) };
        let found = self.client()?.select(&name)?;
        self.at = Some(role);
        let f = self.folders.entry(role).or_default();
        if f.validity != found.validity || f.name != name {
            for h in &f.heads {
                self.store.remove(&body(self.account.id, role, f.validity, h.uid));
            }
            *f = Folder { name, validity: found.validity, ..Folder::default() };
        }
        f.exists = found.exists;
        Ok(true)
    }

    fn show(&mut self, role: Role, save: bool) {
        let (id, f) = (self.account.id, self.folders.get(&role).cloned().unwrap_or_default());
        if save {
            let _ = self.store.write(&index(id, role), folder_json(&f).as_bytes());
        }
        self.say(move |b| {
            b.mail.folders.insert((id, role), f);
            tell(b, News::Mail(Some(role)));
            ui::update_bar(b);
        });
    }

    /// Runs `f` with the browser, unless the account went meanwhile.
    fn say(&self, f: impl FnOnce(&mut Browser) + Send + 'static) {
        let (id, store) = (self.account.id, self.store.clone());
        on_main(move || with(move |b| {
            if b.locker.store.as_ref().is_some_and(|s| Arc::ptr_eq(s, &store)) && b.mail.threads.contains_key(&id) {
                f(b)
            }
        }));
    }

    fn sync(&mut self, role: Role, want: u32) -> Result<(), Why> {
        if !self.go_to(role)? {
            self.show(role, false);
            return Ok(());
        }
        let f = &self.folders[&role];
        let (exists, want) = (f.exists, want.max(PAGE).max(f.heads.len() as u32));
        if exists == 0 {
            self.folders.get_mut(&role).unwrap().heads.clear();
            self.show(role, true);
            return Ok(());
        }
        let from = exists.saturating_sub(want) + 1;
        let there = self.client()?.flags(from, exists)?;
        let known: HashMap<u32, Head> = self.folders.get_mut(&role).unwrap().heads.drain(..).map(|h| (h.uid, h)).collect();
        let new: Vec<u32> = there.iter().map(|f| f.uid).filter(|u| !known.contains_key(u)).collect();
        let mut fresh: HashMap<u32, Head> = HashMap::new();
        for some in new.chunks(200) {
            for f in self.client()?.headings_of(some)? {
                let raw = f.body.unwrap_or_default();
                let m = mime::heading(&raw, &charset);
                fresh.insert(f.uid, Head {
                    uid: f.uid,
                    to: m.to.iter().map(|p| p.shown()).collect::<Vec<_>>().join(", "),
                    from: m.from,
                    subject: m.subject,
                    // When it came. (What it says itself may be anything.)
                    date: mime::date(&f.date).or(Some(m.date)).filter(|d| *d > 0).unwrap_or_default(),
                    attached: String::from_utf8_lossy(&raw).to_ascii_lowercase().contains("multipart/mixed"),
                    size: f.size,
                    ..Head::default()
                });
            }
        }
        let gone: Vec<u32> = known.keys().copied().filter(|u| !there.iter().any(|f| f.uid == *u)).collect();
        let heads = there.iter().filter_map(|f| {
            let mut h = known.get(&f.uid).cloned().or_else(|| fresh.remove(&f.uid))?;
            (h.seen, h.flagged) = (f.seen, f.flagged);
            Some(h)
        }).collect();
        let validity = self.folders[&role].validity;
        self.folders.get_mut(&role).unwrap().heads = heads;
        for uid in gone {
            self.store.remove(&body(self.account.id, role, validity, uid));
        }
        self.show(role, true);
        self.ahead(role)
    }

    /// Fetches the newest messages that are small, so that they open at once,
    /// and the list can say how they start.
    fn ahead(&mut self, role: Role) -> Result<(), Why> {
        let f = &self.folders[&role];
        let todo: Vec<u32> = f.heads.iter().rev().take(AHEAD).filter(|h| h.preview.is_none() && h.size <= SMALL).map(|h| h.uid).collect();
        for (i, uid) in todo.iter().enumerate() {
            self.message(role, *uid)?;
            if i % 8 == 7 || i + 1 == todo.len() {
                self.show(role, i + 1 == todo.len());
            }
        }
        Ok(())
    }

    fn message(&mut self, role: Role, uid: u32) -> Result<Arc<Message>, Why> {
        let validity = self.folders.get(&role).map_or(0, |f| f.validity);
        let name = body(self.account.id, role, validity, uid);
        let raw = match self.store.read(&name) {
            Ok(raw) => raw,
            Err(_) => {
                if self.at != Some(role) {
                    self.go_to(role)?;
                }
                let raw = self.client()?.message(uid)?.ok_or_else(|| Why::No("That message isn’t there any more.".into()))?;
                let _ = self.store.write(&name, &raw);
                raw
            }
        };
        let m = mime::parse(&raw, &charset);
        if let Some(h) = self.folders.get_mut(&role).and_then(|f| f.heads.iter_mut().find(|h| h.uid == uid)) {
            h.preview = Some(mime::preview(&m.text));
            h.attached = !m.attachments.is_empty();
        }
        Ok(Arc::new(m))
    }

    fn search(&mut self, words: &str) -> Result<Vec<(Role, Head)>, Why> {
        let mut found = Vec::new();
        // All there is, where there's a folder with that; or else those one looks in.
        for role in [Role::Archive, Role::Inbox, Role::Sent] {
            if !self.go_to(role)? {
                continue;
            }
            let uids = self.client()?.search(words)?;
            let newest = &uids[uids.len().saturating_sub(60)..];
            if newest.is_empty() {
                continue;
            }
            for f in self.client()?.headings_of(newest)? {
                let m = mime::heading(&f.body.unwrap_or_default(), &charset);
                found.push((role, Head { uid: f.uid, to: m.to.iter().map(|p| p.shown()).collect::<Vec<_>>().join(", "), from: m.from, subject: m.subject, date: mime::date(&f.date).unwrap_or(m.date), seen: f.seen, flagged: f.flagged, size: f.size, ..Head::default() }));
            }
            if self.account.service == "gmail" {
                break;
            }
        }
        Ok(found)
    }

    fn run(mut self, jobs: mpsc::Receiver<Job>) {
        let id = self.account.id;
        for job in jobs {
            let quiet = matches!(job, Job::Fetch(..));
            if !quiet {
                self.say(move |b| health(b, id, Health::Busy));
            }
            let mut result = Ok(());
            // Once more, if the connection had gone.
            let mut reply = None;
            let mut job = Some(job);
            for try_ in 0..2 {
                result = match job.take() {
                    Some(Job::Sync(role, want)) => {
                        let r = self.sync(role, want);
                        job = Some(Job::Sync(role, want));
                        r
                    }
                    Some(Job::Fetch(role, uid, then)) => match self.message(role, uid) {
                        Ok(m) => {
                            reply = Some((then, Ok(m)));
                            self.show(role, true);
                            Ok(())
                        }
                        Err(e @ Why::Gone(_)) if try_ == 0 => {
                            job = Some(Job::Fetch(role, uid, then));
                            Err(e)
                        }
                        Err(e) => {
                            reply = Some((then, Err(e.text().to_string())));
                            Ok(())
                        }
                    },
                    Some(Job::Mark(role, uids, flag, on)) => {
                        let r = self.go_to(role).and_then(|_| self.client()?.mark(&uids, flag, on));
                        if let (Ok(()), Some(f)) = (&r, self.folders.get_mut(&role)) {
                            for h in f.heads.iter_mut().filter(|h| uids.contains(&h.uid)) {
                                if flag == "\\Seen" { h.seen = on } else { h.flagged = on }
                            }
                            self.show(role, true);
                        }
                        job = Some(Job::Mark(role, uids, flag, on));
                        r
                    }
                    Some(Job::Move(role, uids, to)) => {
                        let r = self.go_to(role).and_then(|_| {
                            let name = self.names.iter().find(|n| n.0 == to).map(|n| n.1.clone()).ok_or_else(|| Why::No(format!("There’s no folder for {} there.", to.title())))?;
                            self.client()?.take_to(&uids, &name)
                        }).and_then(|_| self.sync(role, 0));
                        job = Some(Job::Move(role, uids, to));
                        r
                    }
                    Some(Job::Search(words)) => {
                        let r = self.search(&words).map(|found| {
                            let w = words.clone();
                            self.say(move |b| {
                                if let Some((_, all)) = b.mail.found.as_mut().filter(|f| f.0 == w) {
                                    all.extend(found.into_iter().map(|(r, h)| (id, r, h)));
                                    all.sort_by_key(|x| std::cmp::Reverse(x.2.date));
                                    tell(b, News::Mail(None));
                                }
                            });
                        });
                        job = Some(Job::Search(words));
                        r
                    }
                    None => break,
                };
                match &result {
                    Err(Why::Gone(_)) => (self.client, self.at) = (None, None),
                    _ => break,
                }
            }
            if let Some((then, got)) = reply {
                self.say(move |b| then(b, got));
            }
            if !quiet || result.is_err() {
                let now = match result {
                    Ok(()) => Health::Fine,
                    Err(e) => Health::Bad(e.text().to_string()),
                };
                self.say(move |b| health(b, id, now));
            }
        }
        if let Some(c) = &mut self.client {
            c.leave();
        }
    }
}

fn health(b: &mut Browser, id: u32, now: Health) {
    if b.mail.health.insert(id, now.clone()) != Some(now) {
        tell(b, News::Mail(None));
    }
}

fn ask(b: &mut Browser, account: u32, job: Job) {
    if b.mail.pretend {
        return;
    }
    let Some(store) = b.locker.store.clone() else { return };
    let Some(a) = b.mail.accounts.iter().find(|a| a.id == account).cloned() else { return };
    let folders = &b.mail.folders;
    let to = b.mail.threads.entry(account).or_insert_with(|| {
        let (tx, rx) = mpsc::channel();
        let folders = ROLES.into_iter().filter_map(|r| Some((r, folders.get(&(account, r))?.clone()))).collect();
        std::thread::spawn(move || Worker { account: a, store, client: None, used: Instant::now(), names: Vec::new(), at: None, folders }.run(rx));
        tx
    });
    let _ = to.send(job);
}

// ---------------------------------------------------------------- what pages ask for

/// The folder was opened: reads what's kept.
pub fn opened(b: &mut Browser) {
    locker::work(b, |s| {
        let accounts = s.read_text(ACCOUNTS).map(|t| load_accounts(&t)).unwrap_or_default();
        let folders: Vec<_> = accounts.iter().flat_map(|a| ROLES.map(|r| (a.id, r))).filter_map(|k| Some((k, load_folder(&s.read_text(&index(k.0, k.1))?)?))).collect();
        (accounts, folders)
    }, |b, (accounts, folders)| {
        if b.mail.pretend {
            return;
        }
        (b.mail.accounts, b.mail.loaded) = (accounts, true);
        b.mail.folders.extend(folders);
        tell(b, News::Mail(None));
        ui::update_bar(b);
        if !b.mail.wanted.is_empty() {
            check(b);
        }
    });
}

/// The folder is written another way now: the threads start over with that.
pub fn moved(b: &mut Browser) {
    b.mail.threads.clear();
}

/// Someone's looking at a folder: brings it up to date.
pub fn look(b: &mut Browser, role: Role) {
    b.mail.wanted.insert(role);
    for id in ids(b) {
        ask(b, id, Job::Sync(role, 0));
    }
    if role == Role::Inbox {
        b.mail.checked = now();
    }
}

/// Looks for new mail in every folder that's been looked at.
pub fn check(b: &mut Browser) {
    for role in ROLES {
        if b.mail.wanted.contains(&role) {
            look(b, role);
        }
    }
}

/// Once a minute.
pub fn tick(b: &mut Browser) {
    if b.locker.store.is_some() && !b.mail.wanted.is_empty() && now().saturating_sub(b.mail.checked) >= EVERY_SECS {
        look(b, Role::Inbox);
    }
}

fn ids(b: &Browser) -> Vec<u32> {
    b.mail.accounts.iter().map(|a| a.id).collect()
}

/// More of a folder, further back.
pub fn more(b: &mut Browser, role: Role) {
    for id in ids(b) {
        if let Some(f) = b.mail.folders.get(&(id, role)).filter(|f| (f.heads.len() as u32) < f.exists) {
            let want = f.heads.len() as u32 + PAGE;
            ask(b, id, Job::Sync(role, want));
        }
    }
}

pub fn has_more(b: &Browser, role: Role, account: Option<u32>) -> bool {
    b.mail.folders.iter().any(|((id, r), f)| *r == role && account.is_none_or(|a| a == *id) && (f.heads.len() as u32) < f.exists)
}

/// Mail nobody has read yet.
pub fn unread(b: &Browser, account: Option<u32>) -> usize {
    b.mail.folders.iter().filter(|((id, r), _)| *r == Role::Inbox && account.is_none_or(|a| a == *id)).map(|(_, f)| f.heads.iter().filter(|h| !h.seen).count()).sum()
}

/// A folder's messages, of every account or one, the newest first.
pub fn list<'a>(b: &'a Browser, role: Role, account: Option<u32>, words: &str, new: bool) -> Vec<(u32, Role, &'a Head)> {
    let words: Vec<String> = words.to_lowercase().split_whitespace().map(String::from).collect();
    let fits = |h: &Head| {
        let t = format!("{} {} {} {} {}", h.from.name, h.from.email, h.to, h.subject, h.preview.as_deref().unwrap_or("")).to_lowercase();
        (!new || !h.seen) && words.iter().all(|w| t.contains(w))
    };
    let mut all: Vec<_> = b.mail.folders.iter().filter(|((id, r), _)| *r == role && account.is_none_or(|a| a == *id)).flat_map(|((id, r), f)| f.heads.iter().map(|h| (*id, *r, h))).filter(|x| fits(x.2)).collect();
    all.sort_by_key(|x| (std::cmp::Reverse(x.2.date), x.0, std::cmp::Reverse(x.2.uid)));
    all
}

pub fn head(b: &Browser, w: Which) -> Option<&Head> {
    let kept = b.mail.folders.get(&(w.0, w.1)).and_then(|f| f.heads.iter().find(|h| h.uid == w.2));
    kept.or_else(|| b.mail.found.as_ref()?.1.iter().find(|f| (f.0, f.1, f.2.uid) == w).map(|f| &f.2))
}

/// Opens a message, which marks it as read. The pages are told once it's here.
pub fn open(b: &mut Browser, w: Which) {
    if let Some((_, m)) = b.mail.open.clone().filter(|o| o.0 == w) {
        return tell(b, News::MailOpen(w, Ok(m)));
    }
    let then = move |b: &mut Browser, got: Result<Arc<Message>, String>| {
        if let Ok(m) = &got {
            b.mail.open = Some((w, m.clone()));
        }
        tell(b, News::MailOpen(w, got));
    };
    ask(b, w.0, Job::Fetch(w.1, w.2, Box::new(then)));
    if head(b, w).is_some_and(|h| !h.seen) {
        mark(b, w, "seen", true);
    }
}

/// `what`: "seen" or "flagged".
pub fn mark(b: &mut Browser, w: Which, what: &str, on: bool) {
    let set = |h: &mut Head| if what == "seen" { h.seen = on } else { h.flagged = on };
    if let Some(h) = b.mail.folders.get_mut(&(w.0, w.1)).and_then(|f| f.heads.iter_mut().find(|h| h.uid == w.2)) {
        set(h);
    }
    if let Some(f) = b.mail.found.as_mut().and_then(|f| f.1.iter_mut().find(|f| (f.0, f.1, f.2.uid) == w)) {
        set(&mut f.2);
    }
    ask(b, w.0, Job::Mark(w.1, vec![w.2], if what == "seen" { "\\Seen" } else { "\\Flagged" }, on));
    tell(b, News::Mail(Some(w.1)));
    ui::update_bar(b);
}

/// To the archive, or the trash.
pub fn put(b: &mut Browser, w: Which, to: Role) {
    if w.1 == to {
        return;
    }
    if let Some(f) = b.mail.folders.get_mut(&(w.0, w.1)) {
        let had = f.heads.len();
        f.heads.retain(|h| h.uid != w.2);
        f.exists -= (had - f.heads.len()) as u32;
    }
    if let Some(f) = &mut b.mail.found {
        f.1.retain(|f| (f.0, f.1, f.2.uid) != w);
    }
    if b.mail.open.as_ref().is_some_and(|o| o.0 == w) {
        b.mail.open = None;
    }
    ask(b, w.0, Job::Move(w.1, vec![w.2], to));
    tell(b, News::Mail(Some(w.1)));
    ui::update_bar(b);
}

/// Looks for words in all there is, on the servers. None: back to the folders.
pub fn search(b: &mut Browser, words: &str) {
    let words = words.trim().to_string();
    b.mail.found = (!words.is_empty()).then(|| (words.clone(), Vec::new()));
    if !words.is_empty() {
        for id in ids(b) {
            ask(b, id, Job::Search(words.clone()));
        }
    }
    tell(b, News::Mail(None));
}

/// Adds an account, once signing in to it has worked.
pub fn add(b: &mut Browser, service_id: &str, email: &str, pass: &str, server: &str) {
    let s = service(service_id);
    let email = email.trim().to_string();
    let (host, port) = match server.trim().rsplit_once(':') {
        _ if !s.host.is_empty() && server.trim().is_empty() => (s.host.to_string(), s.port),
        Some((h, p)) if p.parse::<u16>().is_ok() => (h.to_string(), p.parse().unwrap_or(s.port)),
        _ => (server.trim().to_string(), s.port),
    };
    let wrong = if s.id == "outlook" {
        s.how
    } else if !email.contains('@') {
        "That isn’t an email address."
    } else if pass.is_empty() {
        "It needs a password."
    } else if host.is_empty() {
        "It needs the name of its IMAP server."
    } else if b.mail.accounts.iter().any(|a| a.email.eq_ignore_ascii_case(&email)) {
        "That account is here already."
    } else {
        ""
    };
    if !wrong.is_empty() || b.locker.store.is_none() || b.mail.adding {
        return tell(b, News::MailAdded(wrong));
    }
    b.mail.adding = true;
    tell(b, News::MailAdded(""));
    // (Google shows its app passwords in four groups.)
    let pass = if matches!(s.id, "gmail" | "yahoo") { pass.replace(char::is_whitespace, "") } else { pass.trim().to_string() };
    let a = Account { id: b.mail.accounts.iter().map(|a| a.id).max().unwrap_or(0) + 1, service: s.id, email, host, port };
    locker::work(b, move |_| {
        connect(&a, &pass).map(|mut c| c.leave()).map_err(|e| match e {
            Why::No(said) => format!("{} didn’t accept that: {said}", if a.service == "other" { a.host.as_str() } else { s.name }),
            Why::Gone(why) => format!("It didn’t work: {why}"),
        })?;
        vault::put(&a.login(), &pass).map_err(|e| format!("Its password couldn’t be kept in the system’s password store: {e}"))?;
        Ok::<_, String>(a)
    }, |b, got| {
        b.mail.adding = false;
        match got {
            Ok(a) => {
                b.mail.accounts.push(a);
                save_accounts(b);
                tell(b, News::MailAdded("ok"));
                look(b, Role::Inbox);
            }
            Err(e) => tell(b, News::MailAdded(&e)),
        }
        tell(b, News::Mail(None));
    });
}

/// Takes an account out of Volant. (Its mail stays where it is.)
pub fn remove(b: &mut Browser, id: u32) {
    let Some(at) = b.mail.accounts.iter().position(|a| a.id == id) else { return };
    let a = b.mail.accounts.remove(at);
    b.mail.threads.remove(&id);
    b.mail.health.remove(&id);
    b.mail.folders.retain(|k, _| k.0 != id);
    b.mail.open = None;
    b.mail.found = None;
    save_accounts(b);
    locker::work(b, move |s| {
        let _ = vault::remove(&a.login());
        // (Its thread may still be writing the last of it.)
        for wait in [0, 2] {
            std::thread::sleep(std::time::Duration::from_secs(wait));
            for name in s.names(&format!("mail.folder.{id}.")).into_iter().chain(s.names(&format!("mail.message.{id}."))) {
                s.remove(&name);
            }
        }
    }, |_, _| {});
    tell(b, News::Mail(None));
    ui::update_bar(b);
}

/// Saves something that came with the message that's open: in Downloads, or in the vault.
pub fn save(b: &mut Browser, n: usize, to_vault: bool) {
    let Some(a) = b.mail.open.as_ref().and_then(|o| o.1.attachments.get(n)).cloned() else { return };
    if to_vault {
        return stash::add_bytes(b, &a.name, a.data);
    }
    let at = files::unique_path(&b.paths.downloads, &files::safe_name(&a.name));
    let said = match std::fs::write(&at, &a.data) {
        Ok(()) => format!("“{}” is in Downloads", at.file_name().unwrap_or_default().to_string_lossy()),
        Err(e) => format!("It couldn’t be saved: {e}"),
    };
    tell(b, News::Say(&said));
}

// ---------------------------------------------------------------- what a message looks like

/// Whether a message would load things from elsewhere, if it could.
pub fn calls_out(m: &Message) -> bool {
    let Some(html) = &m.html else { return false };
    let t = html.to_ascii_lowercase();
    ["src=\"http", "src='http", "src=http", "url(http", "url('http", "url(\"http", "url(&quot;http", "background=\"http", "srcset=\"http"].iter().any(|x| t.contains(x))
}

/// A message as a page of its own, which can't run anything, or load anything
/// but (if `pictures`) pictures.
pub fn page(m: &Message, pictures: bool, dark: bool) -> String {
    let from = if pictures { "data: https: http:" } else { "data:" };
    let head = format!("<!doctype html><html><head><meta charset=utf-8><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src {from}; style-src 'unsafe-inline'; form-action 'none'; base-uri 'none'\"><meta name=referrer content=no-referrer><meta http-equiv=x-dns-prefetch-control content=off><base target=_blank>");
    match &m.html {
        Some(html) => format!("{head}<style>html{{background:#fff;color-scheme:light}}body{{font:14px/1.55 -apple-system,system-ui,sans-serif;color:#1d1d1f;margin:20px;overflow-wrap:anywhere}}img{{max-width:100%;height:auto}}</style></head><body>{}", tamed(html)),
        None => {
            let (text, quote) = if dark { ("#f5f5f7", "#a1a1a6") } else { ("#1d1d1f", "#6e6e73") };
            let link = if dark { "#4aa6ff" } else { "#0078f0" };
            format!("{head}<style>html{{background:transparent;color-scheme:{}}}body{{font:14px/1.6 -apple-system,system-ui,sans-serif;color:{text};margin:20px;white-space:pre-wrap;overflow-wrap:anywhere}}a{{color:{link}}}.q{{color:{quote}}}</style></head><body>{}", if dark { "dark" } else { "light" }, linked(&m.text))
        }
    }
}

/// A message's HTML without the tags that could reach out of the page in spite
/// of the rules in its head: another base, a jump elsewhere, a connection
/// made ahead of time.
fn tamed(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..=at]);
        rest = &rest[at + 1..];
        let name: String = rest.chars().take_while(|c| c.is_ascii_alphabetic()).take(8).collect::<String>().to_ascii_lowercase();
        if matches!(name.as_str(), "link" | "meta" | "base" | "script" | "iframe" | "object" | "embed") {
            out.push_str("x-");
        }
    }
    out.push_str(rest);
    out
}

/// A message, as the Mac's page lists it.
#[cfg(any(target_os = "macos", test))]
fn head_json(account: u32, role: Role, h: &Head) -> String {
    use volant_core::json::{array, string};
    array([
        string(&word(&(account, role, h.uid))),
        string(h.from.shown()),
        string(&h.to),
        string(&h.subject),
        string(h.preview.as_deref().unwrap_or("")),
        h.date.to_string(),
        (h.seen as u8).to_string(),
        (h.flagged as u8).to_string(),
        (h.attached as u8).to_string(),
    ])
}

/// Which message, in a word: `account.folder.number`.
#[cfg(any(target_os = "macos", test))]
pub fn word(w: &Which) -> String {
    format!("{}.{}.{}", w.0, w.1.name(), w.2)
}

/// The accounts and how they are, what was found, and a folder: this one, or all
/// that anyone has looked at.
#[cfg(any(target_os = "macos", test))]
pub fn json(m: &State, role: Option<Role>) -> String {
    use volant_core::json::{array, string, Obj};
    let accounts = m.accounts.iter().map(|a| {
        let bad = if let Some(Health::Bad(why)) = m.health.get(&a.id) { why.as_str() } else { "" };
        array([a.id.to_string(), string(&a.email), string(a.service), string(bad)])
    });
    let mut folders = Obj::new();
    for r in volant_core::imap::ROLES.into_iter().filter(|r| role.is_none_or(|x| x == *r)) {
        let of: Vec<(u32, &Folder)> = m.folders.iter().filter(|((_, x), _)| *x == r).map(|((id, _), f)| (*id, f)).collect();
        let mut heads: Vec<(u32, &Head)> = of.iter().flat_map(|(id, f)| f.heads.iter().map(|h| (*id, h))).collect();
        heads.sort_by_key(|(id, h)| (std::cmp::Reverse(h.date), *id, std::cmp::Reverse(h.uid)));
        let folder = Obj::new()
            .bool("more", of.iter().any(|(_, f)| (f.heads.len() as u32) < f.exists))
            .raw("unread", &array(of.iter().map(|(id, f)| format!("[{id},{}]", f.heads.iter().filter(|h| !h.seen).count()))))
            .raw("list", &array(heads.into_iter().map(|(id, h)| head_json(id, r, h))));
        folders = folders.raw(r.name(), &folder.done());
    }
    let found = m.found.as_ref().map_or("null".into(), |(q, all)| array([string(q), array(all.iter().map(|(id, r, h)| head_json(*id, *r, h)))]));
    Obj::new()
        .raw("accounts", &array(accounts))
        .bool("busy", m.health.values().any(|h| *h == Health::Busy))
        .raw("found", &found)
        .raw("folders", &folders.done())
        .done()
}

/// Text as HTML, its addresses made links, and what it quotes set back.
fn linked(text: &str) -> String {
    let mut out = String::new();
    for line in text.trim_end().lines() {
        let quoted = line.starts_with('>');
        if quoted {
            out.push_str("<span class=q>");
        }
        let mut rest = line;
        while let Some(at) = rest.find("https://").into_iter().chain(rest.find("http://")).min() {
            volant_core::html::escape_into(&rest[..at], &mut out, false);
            let end = rest[at..].find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"')).map_or(rest.len(), |n| at + n);
            let url = rest[at..end].trim_end_matches(['.', ',', ')', ']', ';', ':', '!', '?']);
            out.push_str("<a href=\"");
            volant_core::html::escape_into(url, &mut out, true);
            out.push_str("\">");
            volant_core::html::escape_into(url, &mut out, false);
            out.push_str("</a>");
            rest = &rest[at + url.len()..];
        }
        volant_core::html::escape_into(rest, &mut out, false);
        if quoted {
            out.push_str("</span>");
        }
        out.push('\n');
    }
    out
}

/// Mail that's nobody's, for the smoke test's pictures.
pub fn pretend(b: &mut Browser) {
    let t = now();
    b.mail.pretend = true;
    b.mail.folders.clear();
    b.mail.loaded = true;
    b.mail.accounts = [("gmail", "ada@gmail.com"), ("icloud", "ada@icloud.com"), ("proton", "ada@proton.me")].iter().zip(1..).map(|((s, e), id)| Account { id, service: service(s).id, email: e.to_string(), host: String::new(), port: 0 }).collect();
    let all: [(u32, &str, &str, &str, &str, u64, bool, bool, bool); 9] = [
        (1, "Mira Solberg", "mira@example.com", "Photos from the ridge", "The light lasted about four minutes. I kept twelve of them, and the third is the one I’d print.", 9, false, true, true),
        (2, "Harbour Library", "desk@library.example", "Your book is ready to collect", "Stick and Rudder is on the shelf by the door until Saturday. Bring your card.", 48, false, false, false),
        (3, "Jonas Weir", "jonas@example.com", "Re: Saturday", "Ten works. I’ll bring the big thermos and the bad map.", 95, true, false, false),
        (1, "Fjord Weather", "daily@weather.example", "Tomorrow: clear from noon", "Low cloud until eleven, then clear. Wind from the west, light.", 300, true, false, false),
        (2, "Kitchen Notes", "hello@kitchen.example", "Lemon and olive oil cake", "It keeps for four days, if it gets the chance. The recipe is short.", 1500, false, false, false),
        (1, "Railway Tickets", "tickets@rail.example", "Your ticket: Oslo to Bergen", "Coach 4, seat 31, on the left, which is the side with the view.", 1700, true, true, true),
        (3, "Ines Halloran", "ines@example.com", "Draft two", "I took your notes on the ending. The middle is still too long, but it knows it.", 2900, true, false, true),
        (1, "Studio", "billing@studio.example", "Invoice 0042", "Thanks for your work in November. The invoice is attached.", 4400, true, false, true),
        (2, "Atlas Society", "news@atlas.example", "Maps that lied on purpose", "Trap streets, paper towns, and one island that lasted a century.", 7300, true, false, false),
    ];
    for (i, (account, name, email, subject, preview, ago, seen, flagged, attached)) in all.into_iter().enumerate() {
        let f = b.mail.folders.entry((account, Role::Inbox)).or_default();
        f.exists += 1;
        f.heads.insert(0, Head { uid: 100 - i as u32, from: Person { name: name.into(), email: email.into() }, to: "Ada".into(), subject: subject.into(), preview: Some(preview.into()), date: t - ago * 60, seen, flagged, attached, size: 1 });
    }
    let raw = "From: Mira Solberg <mira@example.com>\nTo: Ada <ada@gmail.com>\nSubject: Photos from the ridge\nContent-Type: multipart/mixed; boundary=x\n\n--x\nContent-Type: text/plain; charset=utf-8\n\nHi Ada,\n\nThe light lasted about four minutes. I kept twelve of them, and the third is the one I’d print.\n\nThe whole set is at https://photos.example/ridge if you want the ones I left out.\n\n> Did the weather hold?\n\nOnly just.\n\nMira\n--x\nContent-Type: image/jpeg; name=\"ridge-03.jpg\"\n\nPHOTO\n--x\nContent-Type: application/pdf; name=\"route.pdf\"\n\nROUTE\n--x--\n";
    let raw = raw.replace("PHOTO", &"x".repeat(2_416_000)).replace("ROUTE", &"x".repeat(88_000));
    b.mail.open = Some(((1, Role::Inbox, 100), Arc::new(Message { date: t - 540, ..mime::parse(raw.as_bytes(), &charset) })));
    tell(b, News::Mail(None));
    ui::update_bar(b);
}

/// What the Mail page says and asks, in words.
pub fn handle(b: &mut Browser, cmd: &str, value: &str) {
    let which = || -> Option<Which> {
        let mut p = value.split('\t').next()?.split('.');
        Some((p.next()?.parse().ok()?, Role::from(p.next()?)?, p.next()?.parse().ok()?))
    };
    let rest = value.split_once('\t').map_or("", |x| x.1);
    match cmd {
        "mailLook" => {
            if let Some(r) = Role::from(value) {
                look(b, r);
                tell(b, News::Mail(Some(r)));
            }
        }
        "mailCheck" => check(b),
        "mailMore" => {
            if let Some(r) = Role::from(value) {
                more(b, r);
            }
        }
        "mailSearch" => search(b, value),
        "mailOpen" => {
            if let Some(w) = which() {
                open(b, w);
            }
        }
        "mailSeen" | "mailFlagged" => {
            if let Some(w) = which() {
                mark(b, w, if cmd == "mailSeen" { "seen" } else { "flagged" }, rest == "1");
            }
        }
        "mailPut" => {
            if let (Some(w), Some(to)) = (which(), Role::from(rest)) {
                put(b, w, to);
            }
        }
        "mailSave" => {
            if let Ok(n) = rest.parse() {
                save(b, n, value.starts_with("vault"));
            }
        }
        "mailAdd" => {
            let mut p = value.split('\n');
            let mut next = || p.next().unwrap_or("");
            let (s, email, pass, server) = (next(), next(), next(), next());
            add(b, s, email, pass, server);
        }
        "mailRemove" => {
            if let Ok(id) = value.parse() {
                remove(b, id);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whose_an_address_is() {
        assert_eq!(service_of("a@Gmail.com").id, "gmail");
        assert_eq!(service_of("a@pm.me ").id, "proton");
        assert_eq!(service_of("a@example.com").id, "other");
        assert_eq!(service_of("nobody").id, "other");
    }

    #[test]
    fn folders_come_back() {
        let f = Folder { name: "INBOX".into(), validity: 9, exists: 300, heads: vec![Head { uid: 4_000_000_000, from: Person { name: "Å".into(), email: "a@b".into() }, to: "me".into(), subject: "\"x\"".into(), preview: Some(String::new()), date: 5, seen: true, flagged: false, attached: true, size: 7 }, Head::default()] };
        assert_eq!(load_folder(&folder_json(&f)).unwrap(), f);
    }

    #[test]
    fn the_systems_charsets() {
        assert_eq!(charset("shift_jis", b"\x93\xfa\x96{").as_deref(), Some("日本"));
        assert_eq!(charset("koi8-r", b"\xf0\xd2\xc9").as_deref(), Some("При"));
        assert_eq!(charset("no-such-charset", b"x"), None);
    }

    #[test]
    fn a_page_in_html_gets_it_all() {
        let mut m = State::default();
        m.accounts.push(Account { id: 3, service: "gmail", email: "a@b.c".into(), host: String::new(), port: 1 });
        m.health.insert(3, Health::Bad("no \"luck\"".into()));
        let head = |uid, date, seen| Head { uid, date, seen, subject: "Hi".into(), ..Head::default() };
        m.folders.insert((3, Role::Inbox), Folder { exists: 9, heads: vec![head(1, 10, true), head(2, 20, false)], ..Folder::default() });
        let v = volant_core::json::parse(&json(&m, Some(Role::Inbox))).unwrap();
        let inbox = v.get("folders").unwrap().get("inbox").unwrap();
        assert_eq!(inbox.get("list").unwrap().as_array().iter().map(|h| h.as_array()[0].as_str().unwrap()).collect::<Vec<_>>(), ["3.inbox.2", "3.inbox.1"]);
        assert_eq!(v.get("accounts").unwrap().as_array()[0].as_array()[3].as_str(), Some("no \"luck\""));
    }

    #[test]
    fn nothing_reaches_out() {
        let t = tamed("<p>a < b</p><LINK rel=preconnect href=x><Meta http-equiv=refresh><a href=y>z</a></base>");
        assert_eq!(t, "<p>a < b</p><x-LINK rel=preconnect href=x><x-Meta http-equiv=refresh><a href=y>z</a></base>");
    }

    #[test]
    fn a_message_is_only_shown() {
        let m = mime::parse(b"Content-Type: text/html\n\n<p onclick=x()>Hi<img src=\"https://t.example/p.gif\"></p>", &charset);
        assert!(calls_out(&m));
        let (shut, open) = (page(&m, false, false), page(&m, true, false));
        assert!(shut.contains("default-src 'none'; img-src data:;") && open.contains("img-src data: https: http:;"));
        // The rules come before anything of the message's.
        assert!(shut.find("Content-Security-Policy").unwrap() < shut.find("<p onclick").unwrap());
        let t = linked("see https://a.example/x?a=1&b=\"2\". <b>\n> quoted");
        assert_eq!(t, "see <a href=\"https://a.example/x?a=1&amp;b=\">https://a.example/x?a=1&amp;b=</a>\"2\". &lt;b&gt;\n<span class=q>&gt; quoted</span>\n");
    }
}
