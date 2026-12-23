//! An HTTP/1.1 client, written from scratch: URLs, requests, response framing
//! (Content-Length, chunked, read-until-close), gzip, redirects, size limits,
//! an overall deadline and keep-alive (a transport may keep idle connections
//! in a [`Pool`] and the next request to the server reuses one); GET and POST (or any method), with cookies from a
//! [`cookies::Jar`](crate::cookies::Jar). The bytes travel over a [`Transport`]: the app's
//! is TLS from macOS's Network framework (encryption stays the system's); the
//! tests here use plain TCP.

use crate::cookies::{self, Jar};
use crate::deflate;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq)]
pub struct Url {
    pub https: bool,
    /// As it goes in the Host header (`[::1]` keeps its brackets).
    pub host: String,
    pub port: u16,
    /// Path and query, always starting with `/`.
    pub target: String,
}

impl Url {
    pub fn parse(s: &str) -> Option<Url> {
        let s = s.trim();
        let (scheme, rest) = s.split_once("://")?;
        let https = match scheme.to_ascii_lowercase().as_str() {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..end];
        let authority = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
        let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
            let close = v6.find(']')?;
            let port = v6[close + 1..].strip_prefix(':');
            (format!("[{}]", &v6[..close]), port)
        } else {
            match authority.rsplit_once(':') {
                Some((h, p)) => (h.to_string(), Some(p)),
                None => (authority.to_string(), None),
            }
        };
        let host = host.to_ascii_lowercase();
        if host.is_empty() || !host.bytes().all(|c| c.is_ascii_alphanumeric() || b".-_[]:".contains(&c)) {
            return None; // includes non-ASCII names, which would need punycode
        }
        let port = match port {
            Some(p) if !p.is_empty() => p.parse().ok()?,
            _ if https => 443,
            _ => 80,
        };
        let mut target = rest[end..].split('#').next().unwrap_or("").to_string();
        if !target.starts_with('/') {
            target.insert(0, '/');
        }
        if target.bytes().any(|c| c <= b' ' || c == 0x7f) {
            target = target.replace(' ', "%20");
            if target.bytes().any(|c| c < b' ' || c == 0x7f) {
                return None;
            }
        }
        Some(Url { https, host, port, target })
    }

    /// The host without IPv6 brackets, for connecting.
    pub fn connect_host(&self) -> &str {
        self.host.trim_start_matches('[').trim_end_matches(']')
    }

    pub fn default_port(&self) -> bool {
        self.port == if self.https { 443 } else { 80 }
    }

    pub fn origin(&self) -> String {
        let scheme = if self.https { "https" } else { "http" };
        if self.default_port() {
            format!("{scheme}://{}", self.host)
        } else {
            format!("{scheme}://{}:{}", self.host, self.port)
        }
    }

    pub fn as_string(&self) -> String {
        format!("{}{}", self.origin(), self.target)
    }

    /// Resolves a `Location` (absolute, scheme-relative, absolute-path or relative).
    pub fn join(&self, loc: &str) -> Option<Url> {
        let loc = loc.trim();
        if loc.contains("://") {
            return Url::parse(loc);
        }
        if let Some(rest) = loc.strip_prefix("//") {
            return Url::parse(&format!("{}://{rest}", if self.https { "https" } else { "http" }));
        }
        if loc.starts_with('/') {
            return Url::parse(&format!("{}{loc}", self.origin()));
        }
        let path = self.target.split('?').next().unwrap_or("/");
        let dir = &path[..=path.rfind('/').unwrap_or(0)];
        Url::parse(&format!("{}{dir}{loc}", self.origin()))
    }
}

/// Opens connections. The app's opens TLS through the Network framework.
pub trait Transport {
    type Conn: Connection;
    fn connect(&self, host: &str, port: u16, tls: bool, timeout: Duration) -> Result<Self::Conn, String>;
    /// An idle connection to this server, kept from an earlier request (keep-alive).
    fn reuse(&self, _host: &str, _port: u16, _tls: bool) -> Option<Self::Conn> {
        None
    }
    /// Keeps a connection whose answer was read to its end, for the next request.
    /// Transports that don't keep connections ask servers to close them.
    fn keep(&self, _host: &str, _port: u16, _tls: bool, _conn: Self::Conn) -> bool {
        false
    }
    /// Does this transport keep connections (so requests don't say `Connection: close`)?
    fn pools(&self) -> bool {
        false
    }
}

/// Idle keep-alive connections, by server, for a [`Transport`] to reuse.
pub struct Pool<C> {
    idle: std::sync::Mutex<Vec<(String, u16, bool, Instant, C)>>,
}

impl<C> Default for Pool<C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C> Pool<C> {
    /// How long an idle connection is worth keeping (many servers close theirs after 5–60 s).
    pub const IDLE: Duration = Duration::from_secs(30);
    const PER_SERVER: usize = 6;
    const TOTAL: usize = 32;

    pub const fn new() -> Self {
        Pool { idle: std::sync::Mutex::new(Vec::new()) }
    }

    /// The most recently used idle connection to the server, if one is still fresh.
    pub fn take(&self, host: &str, port: u16, tls: bool) -> Option<C> {
        let mut idle = self.idle.lock().ok()?;
        idle.retain(|e| e.3.elapsed() < Self::IDLE);
        let at = idle.iter().rposition(|e| e.0 == host && e.1 == port && e.2 == tls)?;
        Some(idle.remove(at).4)
    }

    pub fn put(&self, host: &str, port: u16, tls: bool, conn: C) {
        let Ok(mut idle) = self.idle.lock() else { return };
        idle.retain(|e| e.3.elapsed() < Self::IDLE);
        if idle.iter().filter(|e| e.0 == host && e.1 == port && e.2 == tls).count() >= Self::PER_SERVER {
            if let Some(at) = idle.iter().position(|e| e.0 == host && e.1 == port && e.2 == tls) {
                idle.remove(at);
            }
        }
        if idle.len() >= Self::TOTAL {
            idle.remove(0);
        }
        idle.push((host.to_string(), port, tls, Instant::now(), conn));
    }

    pub fn len(&self) -> usize {
        self.idle.lock().map(|i| i.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub trait Connection {
    fn send(&mut self, data: &[u8]) -> Result<(), String>;
    /// The next bytes, or `None` once the server has closed the connection.
    /// Nothing arriving in time is `Err`; it's [`QUIET`] if the connection is still
    /// good and `recv` may be called again (nothing that arrives later is lost).
    fn recv(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, String>;
    /// The sending side on its own, for another thread to use while this one
    /// receives (WebSockets need both at once); None if it can't.
    fn writer(&self) -> Option<Writer> {
        None
    }
}

/// See [`Connection::writer`].
pub type Writer = Box<dyn FnMut(&[u8]) -> Result<(), String> + Send>;

/// What [`Connection::recv`] says when nothing has come yet but still may.
pub const QUIET: &str = "nothing yet";

/// A piece of an answer, as it arrives (see [`send_streaming`]).
pub enum Part {
    /// The status, headers and final address (its body is empty).
    Head(Response),
    Data(Vec<u8>),
}

/// Takes the parts of an answer; false stops the request.
pub type Sink<'a> = &'a mut dyn FnMut(Part) -> bool;

/// How long a streamed answer may go without a byte.
const STREAM_IDLE: Duration = Duration::from_secs(300);

#[derive(Debug, Clone)]
pub struct Options {
    /// Extra request headers (`If-None-Match`, `Accept`, ...).
    pub headers: Vec<(String, String)>,
    /// The most body bytes to accept, after decompression.
    pub limit: usize,
    /// For the whole exchange, redirects included.
    pub deadline: Duration,
    pub max_redirects: u8,
    pub user_agent: String,
    /// `GET` unless set.
    pub method: String,
    /// The request body (a POST form, a fetch() body); its type goes in `headers`.
    pub body: Option<Vec<u8>>,
    /// Who the request is for, which decides the `SameSite` cookies sent and kept.
    pub cookie_context: cookies::Context,
}

/// Where requests get and leave their cookies (the app shares one jar between threads).
pub trait CookieStore {
    fn cookie_header(&self, url: &Url, ctx: &cookies::Context) -> String;
    fn store(&self, url: &Url, set_cookie: &str, ctx: &cookies::Context);
}

impl CookieStore for std::sync::Mutex<Jar> {
    fn cookie_header(&self, url: &Url, ctx: &cookies::Context) -> String {
        self.lock().map(|mut j| j.header_in(url, cookies::now(), false, ctx)).unwrap_or_default()
    }
    fn store(&self, url: &Url, set_cookie: &str, ctx: &cookies::Context) {
        if let Ok(mut j) = self.lock() {
            j.set_in(url, set_cookie, cookies::now(), false, ctx);
        }
    }
}

impl CookieStore for std::cell::RefCell<Jar> {
    fn cookie_header(&self, url: &Url, ctx: &cookies::Context) -> String {
        self.borrow_mut().header_in(url, cookies::now(), false, ctx)
    }
    fn store(&self, url: &Url, set_cookie: &str, ctx: &cookies::Context) {
        self.borrow_mut().set_in(url, set_cookie, cookies::now(), false, ctx);
    }
}

impl Default for Options {
    fn default() -> Self {
        Self { headers: Vec::new(), limit: 32 << 20, deadline: Duration::from_secs(60), max_redirects: 5, user_agent: "Volant".into(), method: "GET".into(), body: None, cookie_context: cookies::Context::first_party() }
    }
}

#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    /// Lower-case names, in order.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Where the answer finally came from, after redirects.
    pub url: String,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers.iter().find(|(k, _)| *k == name).map(|(_, v)| v.as_str())
    }
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// The request bytes for `url` (head and body).
pub fn request(url: &Url, opts: &Options, keep_alive: bool) -> Result<Vec<u8>, String> {
    let host = if url.default_port() { url.host.clone() } else { format!("{}:{}", url.host, url.port) };
    let method = if opts.method.is_empty() { "GET" } else { opts.method.as_str() };
    if !method.bytes().all(|c| c.is_ascii_alphabetic()) {
        return Err(format!("bad request method {method:?}"));
    }
    let mut r = format!("{method} {} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {}\r\n", url.target, opts.user_agent);
    let has = |name: &str| opts.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name));
    if !has("accept") {
        r.push_str("Accept: */*\r\n");
    }
    // (An event stream is wanted as it comes, not in whole gzip blocks.)
    let events = opts.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("accept") && v.contains("text/event-stream"));
    r.push_str(if events { "Accept-Encoding: identity\r\n" } else { "Accept-Encoding: gzip\r\n" });
    if !keep_alive {
        r.push_str("Connection: close\r\n");
    }
    for (k, v) in &opts.headers {
        if k.is_empty() || k.contains([':', '\r', '\n', ' ']) || v.contains(['\r', '\n']) {
            return Err(format!("bad request header {k:?}"));
        }
        // Set by Volant itself.
        if ["host", "content-length", "connection", "accept-encoding", "transfer-encoding"].iter().any(|n| k.eq_ignore_ascii_case(n)) {
            continue;
        }
        r.push_str(&format!("{k}: {v}\r\n"));
    }
    let body = opts.body.as_deref();
    if body.is_some() || matches!(method, "POST" | "PUT" | "PATCH") {
        r.push_str(&format!("Content-Length: {}\r\n", body.map(|b| b.len()).unwrap_or(0)));
    }
    r.push_str("\r\n");
    let mut bytes = r.into_bytes();
    if let Some(b) = body {
        bytes.extend_from_slice(b);
    }
    Ok(bytes)
}

enum Framing {
    Length(usize),
    Chunked(Chunks),
    UntilClose,
    Empty,
}

/// An incremental chunked-transfer decoder.
#[derive(Default)]
struct Chunks {
    out: Vec<u8>,
    /// Bytes still to copy from the current chunk (plus its CRLF).
    left: usize,
    in_data: bool,
    done: bool,
    line: Vec<u8>,
    trailers: bool,
    /// Bytes came after the end (the connection can't be reused).
    extra: bool,
}

impl Chunks {
    fn feed(&mut self, mut data: &[u8], limit: usize) -> Result<(), String> {
        while !data.is_empty() && !self.done {
            if self.in_data {
                let take = self.left.min(data.len());
                // The chunk's data, then the CRLF after it (not copied).
                let payload = take.min(self.left.saturating_sub(2));
                self.out.extend_from_slice(&data[..payload]);
                if self.out.len() > limit {
                    return Err("the response is bigger than allowed".into());
                }
                self.left -= take;
                data = &data[take..];
                if self.left == 0 {
                    self.in_data = false;
                }
                continue;
            }
            let nl = data.iter().position(|&c| c == b'\n');
            let (part, rest) = match nl {
                Some(i) => (&data[..=i], &data[i + 1..]),
                None => (data, &data[data.len()..]),
            };
            self.line.extend_from_slice(part);
            data = rest;
            if self.line.len() > 8192 {
                return Err("a chunk header is too long".into());
            }
            if nl.is_none() {
                break;
            }
            let line = String::from_utf8_lossy(&self.line).trim().to_string();
            self.line.clear();
            if self.trailers {
                if line.is_empty() {
                    self.done = true;
                    self.extra = !data.is_empty();
                }
                continue;
            }
            let hex = line.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(hex, 16).map_err(|_| format!("bad chunk size {hex:?}"))?;
            if size == 0 {
                self.trailers = true;
            } else {
                self.left = size + 2;
                self.in_data = true;
            }
        }
        Ok(())
    }
}

/// Splits a response head: status and lower-cased headers.
pub(crate) fn parse_head(head: &str) -> Result<(u16, Vec<(String, String)>), String> {
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let mut parts = status_line.splitn(3, ' ');
    let version = parts.next().unwrap_or("");
    if !version.starts_with("HTTP/1.") {
        return Err(format!("not an HTTP/1 response: {:?}", &status_line[..status_line.len().min(40)]));
    }
    let status: u16 = parts.next().and_then(|s| s.parse().ok()).ok_or("bad status line")?;
    let headers = lines
        .filter(|l| !l.is_empty())
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    Ok((status, headers))
}

/// One request/response exchange on a fresh connection.
/// How an exchange over a connection went wrong.
enum Failure {
    /// A kept connection the server had already closed: nothing came back, so try a new one.
    Stale,
    Error(String),
}

impl From<String> for Failure {
    fn from(e: String) -> Self {
        Failure::Error(e)
    }
}

impl From<&str> for Failure {
    fn from(e: &str) -> Self {
        Failure::Error(e.to_string())
    }
}

fn exchange<T: Transport>(t: &T, url: &Url, opts: &Options, until: Instant, mut sink: Option<Sink>) -> Result<Response, String> {
    let left = |until: Instant| until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or("timed out".to_string());
    let req = request(url, opts, t.pools())?;
    let (host, port, tls) = (url.connect_host(), url.port, url.https);
    if let Some(mut conn) = t.reuse(host, port, tls) {
        match over(&mut conn, url, &req, opts, until, true, sink.as_mut().map(|s| &mut **s as Sink)) {
            Ok((r, reusable)) => {
                if reusable {
                    t.keep(host, port, tls, conn);
                }
                return Ok(r);
            }
            Err(Failure::Error(e)) => return Err(e),
            Err(Failure::Stale) => {} // a fresh connection below
        }
    }
    let mut conn = t.connect(host, port, tls, left(until)?.min(Duration::from_secs(20)))?;
    match over(&mut conn, url, &req, opts, until, false, sink) {
        Ok((r, reusable)) => {
            if reusable && t.pools() {
                t.keep(host, port, tls, conn);
            }
            Ok(r)
        }
        Err(Failure::Error(e)) => Err(e),
        Err(Failure::Stale) => Err("the server closed the connection without answering".into()),
    }
}

/// One request and its answer over `conn`; also whether the connection can carry another.
/// With a `sink`, the answer goes there in parts (but not a redirect, which comes back whole).
fn over<C: Connection>(conn: &mut C, url: &Url, req: &[u8], opts: &Options, until: Instant, kept: bool, mut sink: Option<Sink>) -> Result<(Response, bool), Failure> {
    let left = |until: Instant| until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or("timed out".to_string());
    if let Err(e) = conn.send(req) {
        return Err(if kept { Failure::Stale } else { Failure::Error(e) });
    }
    let mut buf: Vec<u8> = Vec::new();
    // Read the head (skipping any 1xx interim answers).
    let (status, headers, body_start) = loop {
        let end = buf.windows(4).position(|w| w == b"\r\n\r\n");
        if let Some(end) = end {
            let head = String::from_utf8_lossy(&buf[..end]).into_owned();
            let (status, headers) = parse_head(&head)?;
            if (100..200).contains(&status) {
                buf.drain(..end + 4);
                continue;
            }
            break (status, headers, end + 4);
        }
        if buf.len() > 64 * 1024 {
            return Err("the response headers are too long".into());
        }
        match conn.recv(left(until)?) {
            Ok(Some(more)) => buf.extend_from_slice(&more),
            Ok(None) if kept && buf.is_empty() => return Err(Failure::Stale),
            Ok(None) => return Err("the server closed the connection without answering".into()),
            Err(_) if kept && buf.is_empty() => return Err(Failure::Stale),
            Err(e) if e == QUIET => return Err("timed out".into()),
            Err(e) => return Err(e.into()),
        }
    };
    let get = |name: &str| headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
    let mut framing = if status == 204 || status == 304 || opts.method == "HEAD" {
        Framing::Empty
    } else if get("transfer-encoding").map(|v| v.to_ascii_lowercase().contains("chunked")).unwrap_or(false) {
        Framing::Chunked(Chunks::default())
    } else if let Some(n) = get("content-length") {
        let n: usize = n.parse().map_err(|_| "bad Content-Length")?;
        if n > opts.limit {
            return Err("the response is bigger than allowed".into());
        }
        Framing::Length(n)
    } else {
        Framing::UntilClose
    };
    // Parts go out as they come, unless they have to be unpacked first.
    let plain = get("content-encoding").is_none_or(|e| matches!(e.trim().to_ascii_lowercase().as_str(), "" | "identity"));
    if matches!(status, 301 | 302 | 303 | 307 | 308) && get("location").is_some() {
        sink = None;
    }
    let live = plain && sink.is_some();
    const STOPPED: &str = "the page stopped the request";
    if live {
        let head = Response { status, headers: headers.clone(), body: Vec::new(), url: url.as_string() };
        if !sink.as_mut().is_some_and(|s| s(Part::Head(head))) {
            return Err(STOPPED.into());
        }
    }
    // A compressed body may legitimately be smaller than `limit` and still unpack past it.
    let raw_limit = opts.limit;
    let mut passed = 0usize;
    let mut body: Vec<u8> = Vec::new();
    let mut pending: Vec<u8> = buf.split_off(body_start);
    // Bytes past the end of the answer mean the connection is out of step: don't reuse it.
    let mut overrun = false;
    loop {
        match &mut framing {
            Framing::Empty => {
                overrun = !pending.is_empty();
                break;
            }
            Framing::Length(n) => {
                body.extend_from_slice(&pending);
                if passed + body.len() >= *n {
                    overrun = passed + body.len() > *n;
                    body.truncate(*n - passed);
                    break;
                }
            }
            Framing::Chunked(c) => {
                c.feed(&pending, raw_limit)?;
                if c.done {
                    break;
                }
                if live {
                    body = std::mem::take(&mut c.out);
                }
            }
            Framing::UntilClose => {
                body.extend_from_slice(&pending);
                if body.len() > raw_limit {
                    return Err("the response is bigger than allowed".into());
                }
            }
        }
        pending.clear();
        if live && !body.is_empty() {
            passed += body.len();
            if !sink.as_mut().is_some_and(|s| s(Part::Data(std::mem::take(&mut body)))) {
                return Err(STOPPED.into());
            }
        }
        let more = if live {
            // As long as it takes, but not silent for too long, and not once nobody listens.
            let quiet_until = Instant::now() + STREAM_IDLE;
            loop {
                match conn.recv(Duration::from_secs(5)) {
                    Err(e) if e == QUIET && Instant::now() < quiet_until => {
                        if !sink.as_mut().is_some_and(|s| s(Part::Data(Vec::new()))) {
                            return Err(STOPPED.into());
                        }
                    }
                    r => break r?,
                }
            }
        } else {
            conn.recv(left(until)?).map_err(|e| if e == QUIET { "timed out".to_string() } else { e })?
        };
        match more {
            Some(more) => pending = more,
            None => match framing {
                Framing::UntilClose => break,
                _ => return Err("the connection closed before the response was complete".into()),
            },
        }
    }
    let close = get("connection").map(|v| v.to_ascii_lowercase().contains("close")).unwrap_or(false);
    let reusable = !close && !overrun && !matches!(framing, Framing::UntilClose) && !matches!(&framing, Framing::Chunked(c) if c.extra);
    if let Framing::Chunked(c) = framing {
        body = c.out;
    }
    match get("content-encoding").map(|v| v.trim().to_ascii_lowercase()) {
        None => {}
        Some(e) if e.is_empty() || e == "identity" => {}
        Some(e) if e == "gzip" || e == "x-gzip" => body = deflate::gunzip(&body, opts.limit).map_err(|e| format!("gzip: {e}"))?,
        Some(e) => return Err(format!("the server used an encoding Volant didn't ask for ({e})").into()),
    }
    if let Some(s) = sink {
        let mut more = live || s(Part::Head(Response { status, headers: headers.clone(), body: Vec::new(), url: url.as_string() }));
        if more && !body.is_empty() {
            more = s(Part::Data(std::mem::take(&mut body)));
        }
        if !more {
            return Err(STOPPED.into());
        }
    }
    Ok((Response { status, headers, body, url: url.as_string() }, reusable))
}

/// GETs `url` (or uses `opts.method`), following redirects.
pub fn get<T: Transport>(t: &T, url: &str, opts: &Options) -> Result<Response, String> {
    send(t, url, opts, None)
}

/// Makes the request in `opts`, following redirects, sending and storing
/// cookies in `jar` at every step.
pub fn send<T: Transport>(t: &T, url: &str, opts: &Options, jar: Option<&dyn CookieStore>) -> Result<Response, String> {
    follow(t, url, opts, jar, None)
}

/// [`send`], giving the final answer to `sink` in parts as they arrive. The
/// deadline is for the answer to start; after that it may take as long as it keeps coming.
pub fn send_streaming<T: Transport>(t: &T, url: &str, opts: &Options, jar: Option<&dyn CookieStore>, sink: Sink) -> Result<(), String> {
    follow(t, url, opts, jar, Some(sink)).map(|_| ())
}

fn follow<T: Transport>(t: &T, url: &str, opts: &Options, jar: Option<&dyn CookieStore>, mut sink: Option<Sink>) -> Result<Response, String> {
    let until = Instant::now() + opts.deadline;
    let mut url = Url::parse(url).ok_or_else(|| format!("not a web address Volant can fetch: {url}"))?;
    let mut opts = std::borrow::Cow::Borrowed(opts);
    for _ in 0..=opts.max_redirects {
        let r = match jar {
            Some(jar) => {
                let cookie = jar.cookie_header(&url, &opts.cookie_context);
                let mut o = opts.clone().into_owned();
                o.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("cookie"));
                if !cookie.is_empty() {
                    o.headers.push(("Cookie".into(), cookie));
                }
                // (Cookies count from when the head arrives: a streamed answer may take minutes to end.)
                let r = match sink.as_mut() {
                    Some(s) => {
                        let mut keep = |p: Part| {
                            if let Part::Head(r) = &p {
                                for (_, v) in r.headers.iter().filter(|(k, _)| k == "set-cookie") {
                                    jar.store(&url, v, &opts.cookie_context);
                                }
                            }
                            s(p)
                        };
                        exchange(t, &url, &o, until, Some(&mut keep))?
                    }
                    None => exchange(t, &url, &o, until, None)?,
                };
                for (k, v) in &r.headers {
                    if k == "set-cookie" {
                        jar.store(&url, v, &opts.cookie_context);
                    }
                }
                r
            }
            None => exchange(t, &url, &opts, until, sink.as_mut().map(|s| &mut **s as Sink))?,
        };
        if matches!(r.status, 301 | 302 | 303 | 307 | 308) {
            if let Some(next) = r.header("location").and_then(|l| url.join(l)) {
                // Never step down from HTTPS to plain HTTP.
                if url.https && !next.https {
                    return Err("the server redirected to an insecure address".into());
                }
                // After a POST, 301/302/303 fetch the next page with GET (as browsers do).
                if r.status == 303 && opts.method != "HEAD" || matches!(r.status, 301 | 302) && opts.method == "POST" {
                    let o = opts.to_mut();
                    o.method = "GET".into();
                    o.body = None;
                    o.cookie_context.safe = true;
                    o.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type"));
                }
                url = next;
                continue;
            }
        }
        return Ok(r);
    }
    Err("too many redirects".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    struct Tcp;
    struct TcpConn(TcpStream);

    impl Transport for Tcp {
        type Conn = TcpConn;
        fn connect(&self, host: &str, port: u16, tls: bool, timeout: Duration) -> Result<TcpConn, String> {
            assert!(!tls, "tests use plain TCP");
            let addr = format!("{host}:{port}").parse().map_err(|e| format!("{e}"))?;
            TcpStream::connect_timeout(&addr, timeout).map(TcpConn).map_err(|e| e.to_string())
        }
    }

    impl Connection for TcpConn {
        fn send(&mut self, d: &[u8]) -> Result<(), String> {
            self.0.write_all(d).map_err(|e| e.to_string())
        }
        fn recv(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
            self.0.set_read_timeout(Some(timeout)).map_err(|e| e.to_string())?;
            let mut b = vec![0u8; 7]; // tiny reads exercise every boundary
            match self.0.read(&mut b) {
                Ok(0) => Ok(None),
                Ok(n) => Ok(Some(b[..n].to_vec())),
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => Err(QUIET.into()),
                Err(e) => Err(e.to_string()),
            }
        }
        fn writer(&self) -> Option<Writer> {
            let mut s = self.0.try_clone().ok()?;
            Some(Box::new(move |b| s.write_all(b).map_err(|e| e.to_string())))
        }
    }

    /// Parts reach the page while the server is still sending, and a page that stops listening ends it.
    #[test]
    fn streams() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut s, _) = l.accept().unwrap();
                let mut b = [0u8; 2048];
                let n = s.read(&mut b).unwrap();
                let req = String::from_utf8_lossy(&b[..n]).into_owned();
                assert!(req.contains("Accept-Encoding: identity\r\n"), "{req}");
                s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nSet-Cookie: a=1\r\n\r\n9\r\ndata: 1\n\n\r\n").unwrap();
                if wait.recv().is_err() {
                    return;
                }
                let _ = s.write_all(b"9\r\ndata: 2\n\n\r\n0\r\n\r\n");
            }
        });
        let opts = Options { headers: vec![("Accept".into(), "text/event-stream".into())], ..Default::default() };
        let url = format!("http://127.0.0.1:{port}/");
        let jar = std::cell::RefCell::new(Jar::new());
        let (mut text, mut head) = (String::new(), None);
        send_streaming(&Tcp, &url, &opts, Some(&jar), &mut |p| {
            match p {
                Part::Head(r) => {
                    assert_eq!(jar.borrow_mut().header(&Url::parse(&url).unwrap(), cookies::now(), false), "a=1", "kept at once");
                    head = Some(r);
                }
                Part::Data(d) => {
                    text.push_str(&String::from_utf8(d).unwrap());
                    if text == "data: 1\n\n" {
                        let _ = go.send(()); // the second event is only sent now
                    }
                }
            }
            true
        })
        .unwrap();
        assert_eq!(head.unwrap().header("content-type"), Some("text/event-stream"));
        assert_eq!(text, "data: 1\n\ndata: 2\n\n");
        let mut n = 0;
        let stopped = send_streaming(&Tcp, &url, &opts, None, &mut |_| {
            n += 1;
            n < 2
        });
        assert!(stopped.is_err());
    }

    /// A whole WebSocket conversation with a small echo server.
    #[test]
    fn websocket() {
        use crate::ws::{self, Command, Event};
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut b = [0u8; 4096];
            let n = s.read(&mut b).unwrap();
            let req = String::from_utf8_lossy(&b[..n]).into_owned();
            let key = req.lines().find_map(|l| l.strip_prefix("Sec-WebSocket-Key: ")).unwrap().to_string();
            assert!(req.contains("Origin: https://page.example\r\n"));
            let accept = crate::base64::encode(&crate::hash::sha1(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()));
            s.write_all(format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\nSec-WebSocket-Protocol: chat\r\n\r\n").as_bytes()).unwrap();
            loop {
                let mut h = [0u8; 6];
                s.read_exact(&mut h).unwrap();
                let mut d = vec![0u8; (h[1] & 0x7f) as usize];
                s.read_exact(&mut d).unwrap();
                d.iter_mut().enumerate().for_each(|(i, b)| *b ^= h[2 + (i & 3)]);
                s.write_all(&[&[h[0], d.len() as u8], &d[..]].concat()).unwrap();
                if h[0] == 0x88 {
                    return;
                }
            }
        });
        let (tx, rx) = std::sync::mpsc::channel();
        let url = Url::parse(&format!("http://127.0.0.1:{port}/s")).unwrap();
        let mut seen = Vec::new();
        let page = tx.clone();
        ws::run(&Tcp, &url, "https://page.example", &["chat".into()], &Options::default(), None, rx, tx, &mut |e| {
            match &e {
                Event::Open(_) => page.send(Command::Text("héllo".into())).unwrap(),
                Event::Text(_) => page.send(Command::Binary(vec![1, 2, 3])).unwrap(),
                Event::Binary(_) => page.send(Command::Close(Some(1000), "bye".into())).unwrap(),
                Event::Closed(..) => {}
            }
            seen.push(e);
            true
        });
        assert_eq!(seen, [Event::Open("chat".into()), Event::Text("héllo".into()), Event::Binary(vec![1, 2, 3]), Event::Closed(1000, "bye".into(), true)]);
    }

    /// A server that answers each connection with the next canned response,
    /// and reports the requests it saw.
    fn serve(responses: Vec<Vec<u8>>) -> (u16, std::sync::mpsc::Receiver<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for r in responses {
                let (mut s, _) = l.accept().unwrap();
                let mut req = Vec::new();
                let mut b = [0u8; 1024];
                let body_len = |req: &[u8]| {
                    let head = req.windows(4).position(|w| w == b"\r\n\r\n")?;
                    let h = String::from_utf8_lossy(&req[..head]).to_ascii_lowercase();
                    let n = h.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
                    Some(head + 4 + n)
                };
                while body_len(&req).map(|n| req.len() < n).unwrap_or(true) {
                    let n = s.read(&mut b).unwrap();
                    req.extend_from_slice(&b[..n]);
                }
                tx.send(String::from_utf8_lossy(&req).into_owned()).unwrap();
                s.write_all(&r).unwrap();
            }
        });
        (port, rx)
    }

    /// Tcp that keeps connections.
    struct Kept(Pool<TcpConn>);

    impl Transport for Kept {
        type Conn = TcpConn;
        fn connect(&self, host: &str, port: u16, tls: bool, timeout: Duration) -> Result<TcpConn, String> {
            Tcp.connect(host, port, tls, timeout)
        }
        fn reuse(&self, host: &str, port: u16, tls: bool) -> Option<TcpConn> {
            self.0.take(host, port, tls)
        }
        fn keep(&self, host: &str, port: u16, tls: bool, conn: TcpConn) -> bool {
            self.0.put(host, port, tls, conn);
            true
        }
        fn pools(&self) -> bool {
            true
        }
    }

    #[test]
    fn keep_alive() {
        // Each connection answers `per` requests, then the server closes it.
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let (tx, conns) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for (c, per) in [(0, 3), (1, 1), (2, 1)] {
                let (mut s, _) = l.accept().unwrap();
                tx.send(c).unwrap();
                for k in 0..per {
                    let mut req = Vec::new();
                    let mut b = [0u8; 512];
                    while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                        let n = s.read(&mut b).unwrap();
                        if n == 0 {
                            break;
                        }
                        req.extend_from_slice(&b[..n]);
                    }
                    let keep = !String::from_utf8_lossy(&req).contains("Connection: close");
                    let body = format!("c{c}r{k}{}", if keep { "" } else { "!" });
                    let chunked = k == 1;
                    let head = if chunked { "Transfer-Encoding: chunked\r\n".to_string() } else { format!("Content-Length: {}\r\n", body.len()) };
                    let payload = if chunked { format!("{:x}\r\n{body}\r\n0\r\n\r\n", body.len()) } else { body };
                    s.write_all(format!("HTTP/1.1 200 OK\r\n{head}\r\n{payload}").as_bytes()).unwrap();
                }
            }
        });
        let t = Kept(Pool::new());
        let url = format!("http://127.0.0.1:{port}/x");
        let o = Options::default();
        // Three requests share the first connection (one answer chunked)...
        assert_eq!(get(&t, &url, &o).unwrap().body, b"c0r0");
        assert_eq!(t.0.len(), 1);
        assert_eq!(get(&t, &url, &o).unwrap().body, b"c0r1");
        assert_eq!(get(&t, &url, &o).unwrap().body, b"c0r2");
        // ...then the server closed it: the next request notices and opens a new one.
        assert_eq!(get(&t, &url, &o).unwrap().body, b"c1r0");
        assert_eq!(conns.recv().unwrap(), 0);
        assert_eq!(conns.recv().unwrap(), 1);
        // A transport that doesn't keep connections asks the server to close them.
        assert_eq!(get(&Tcp, &url, &o).unwrap().body, b"c2r0!");
    }

    fn gz(data: &[u8]) -> Vec<u8> {
        // A stored-block gzip: header, raw deflate, CRC and size.
        let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3];
        out.extend(deflate::deflate(data));
        out.extend(crate::hash::crc32(data).to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out
    }

    #[test]
    fn urls() {
        let u = Url::parse("HTTPS://Example.COM/a/b?q=1#frag").unwrap();
        assert_eq!((u.https, u.host.as_str(), u.port, u.target.as_str()), (true, "example.com", 443, "/a/b?q=1"));
        assert_eq!(Url::parse("http://h:8080").unwrap().target, "/");
        assert_eq!(Url::parse("http://[::1]:9/x").unwrap().connect_host(), "::1");
        assert!(Url::parse("ftp://x/").is_none() && Url::parse("https://bücher.de/").is_none());
        assert_eq!(u.join("/root").unwrap().as_string(), "https://example.com/root");
        assert_eq!(u.join("c").unwrap().as_string(), "https://example.com/a/c");
        assert_eq!(u.join("//cdn.example/x").unwrap().as_string(), "https://cdn.example/x");
        assert_eq!(u.join("https://other/").unwrap().host, "other");
    }

    #[test]
    fn chunked_gzip_redirect_and_limits() {
        let text = b"! Title: EasyList\n||ads.example^\n".repeat(200);
        let z = gz(&text);
        let mut chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Encoding: gzip\r\nETag: \"v1\"\r\n\r\n".to_vec();
        for part in z.chunks(100) {
            chunked.extend(format!("{:x};ext=1\r\n", part.len()).as_bytes());
            chunked.extend(part);
            chunked.extend(b"\r\n");
        }
        chunked.extend(b"0\r\nX-Trailer: t\r\n\r\n");
        let (port, seen) = serve(vec![
            b"HTTP/1.1 302 Found\r\nLocation: /lists/easylist.txt\r\nContent-Length: 0\r\n\r\n".to_vec(),
            b"HTTP/1.1 100 Continue\r\n\r\n".iter().chain(chunked.iter()).copied().collect(),
            b"HTTP/1.1 304 Not Modified\r\nETag: \"v1\"\r\n\r\n".to_vec(),
            b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello and more".to_vec(),
            b"HTTP/1.0 200 OK\r\n\r\nuntil close".to_vec(),
            b"HTTP/1.1 200 OK\r\nContent-Length: 999999\r\n\r\n".to_vec(),
        ]);
        let base = format!("http://127.0.0.1:{port}");
        let opts = Options { user_agent: "Volant/test".into(), ..Default::default() };
        let r = get(&Tcp, &format!("{base}/start"), &opts).unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.body, text);
        assert_eq!(r.header("ETag"), Some("\"v1\""));
        assert!(r.url.ends_with("/lists/easylist.txt"));
        let first = seen.recv().unwrap();
        assert!(first.starts_with("GET /start HTTP/1.1\r\n") && first.contains("User-Agent: Volant/test") && first.contains("Accept-Encoding: gzip"));
        assert!(seen.recv().unwrap().starts_with("GET /lists/easylist.txt "));
        let cond = Options { headers: vec![("If-None-Match".into(), "\"v1\"".into())], ..opts.clone() };
        let r = get(&Tcp, &format!("{base}/again"), &cond).unwrap();
        assert_eq!((r.status, r.body.len()), (304, 0));
        assert!(seen.recv().unwrap().contains("If-None-Match: \"v1\""));
        assert_eq!(get(&Tcp, &format!("{base}/len"), &opts).unwrap().body, b"hello");
        assert_eq!(get(&Tcp, &format!("{base}/close"), &opts).unwrap().body, b"until close");
        let small = Options { limit: 1000, ..opts };
        assert!(get(&Tcp, &format!("{base}/huge"), &small).unwrap_err().contains("bigger"));
    }

    #[test]
    fn post_and_cookies() {
        let (port, seen) = serve(vec![
            b"HTTP/1.1 303 See Other\r\nLocation: /home\r\nSet-Cookie: sid=42; Path=/; HttpOnly\r\nSet-Cookie: lang=en\r\nContent-Length: 0\r\n\r\n".to_vec(),
            b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\nwelcome".to_vec(),
            b"HTTP/1.1 307 Temporary Redirect\r\nLocation: /api2\r\nContent-Length: 0\r\n\r\n".to_vec(),
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec(),
        ]);
        let base = format!("http://127.0.0.1:{port}");
        let jar = std::cell::RefCell::new(Jar::new());
        let form = Options {
            method: "POST".into(),
            body: Some(b"user=amy&pass=x%26y".to_vec()),
            headers: vec![("Content-Type".into(), "application/x-www-form-urlencoded".into())],
            ..Default::default()
        };
        let r = send(&Tcp, &format!("{base}/login"), &form, Some(&jar)).unwrap();
        assert_eq!((r.status, r.body.as_slice()), (200, &b"welcome"[..]));
        let login = seen.recv().unwrap();
        assert!(login.starts_with("POST /login HTTP/1.1\r\n") && login.contains("Content-Length: 19\r\n") && login.ends_with("\r\n\r\nuser=amy&pass=x%26y"), "{login}");
        // 303: the next page is a GET, with the new cookies.
        let home = seen.recv().unwrap();
        assert!(home.starts_with("GET /home ") && home.contains("Cookie: sid=42; lang=en\r\n") && !home.contains("Content-Type"), "{home}");
        // 307 keeps the method and body.
        let api = Options { method: "PUT".into(), body: Some(b"{}".to_vec()), ..Default::default() };
        send(&Tcp, &format!("{base}/api"), &api, Some(&jar)).unwrap();
        assert!(seen.recv().unwrap().starts_with("PUT /api "));
        let second = seen.recv().unwrap();
        assert!(second.starts_with("PUT /api2 ") && second.ends_with("{}"));
    }

    #[test]
    fn refuses_bad_headers() {
        let u = Url::parse("https://example.com/").unwrap();
        let o = Options { headers: vec![("X".into(), "a\r\nEvil: 1".into())], ..Default::default() };
        assert!(request(&u, &o, false).is_err());
        assert!(parse_head("SSH-2.0-OpenSSH\r\n").is_err());
    }
}
