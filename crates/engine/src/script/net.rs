//! A page's network while its scripts keep running: `fetch` and XHR answers
//! (streamed ones in pieces), `EventSource` and `WebSocket`.
//!
//! Each request has a thread of its own, which puts what happens into the
//! page's inbox; [`super::Runtime::pump`] hands it to the page's scripts
//! (prelude.js's `__netEvent`) as tasks, on the page's thread.

use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use volant_core::ws;

/// A piece of an answer.
pub enum Part {
    /// Its status, type, headers and address (the body is empty).
    Head(Reply),
    Data(Vec<u8>),
}

/// The host's network, from any thread (see [`Host::net`]).
pub trait Net: Send + Sync {
    /// As [`Host::request`].
    fn request(&self, req: &Request) -> Option<Reply>;
    /// A request whose answer is wanted as it arrives; false if it failed.
    /// `sink` returning false stops it.
    fn stream(&self, req: &Request, sink: &mut dyn FnMut(Part) -> bool) -> bool {
        let Some(mut r) = self.request(req) else { return false };
        let body = std::mem::take(&mut r.body);
        if sink(Part::Head(r)) && !body.is_empty() {
            sink(Part::Data(body));
        }
        true
    }
    /// Carries a WebSocket to `url` for `page` until it closes (see [`ws::run`]).
    fn socket(&self, _url: &str, _page: &str, _protocols: &[String], _commands: Receiver<ws::Command>, _again: Sender<ws::Command>, tell: &mut dyn FnMut(ws::Event) -> bool) {
        tell(ws::Event::Closed(1006, String::new(), false));
    }
}

/// How many requests go to one server at once; the rest wait their turn.
const PER_SERVER: usize = 8;

enum Event {
    Head(Reply),
    Data(Vec<u8>),
    End,
    /// It failed: what the console says.
    Fail(String),
    Socket(ws::Event),
}

type Waker = Arc<Mutex<Option<Box<dyn Fn() + Send>>>>;
type Servers = Arc<(Mutex<HashMap<String, usize>>, Condvar)>;

/// What a page has under way.
pub(super) struct Inbox {
    tx: Sender<(u32, Event)>,
    rx: Receiver<(u32, Event)>,
    last: u32,
    /// Requests by id: set to stop them. (Dropped with the page, which stops them all.)
    live: HashMap<u32, Arc<AtomicBool>>,
    sockets: HashMap<u32, Sender<ws::Command>>,
    /// Requests whose answers haven't started.
    waiting: std::collections::HashSet<u32>,
    waker: Waker,
    servers: Servers,
}

impl Default for Inbox {
    fn default() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        Inbox { tx, rx, last: 0, live: HashMap::new(), sockets: HashMap::new(), waiting: Default::default(), waker: Default::default(), servers: Default::default() }
    }
}

impl Drop for Inbox {
    fn drop(&mut self) {
        for stop in self.live.values() {
            stop.store(true, Ordering::Relaxed);
        }
        for s in self.sockets.values() {
            let _ = s.send(ws::Command::Close(Some(1001), String::new()));
        }
    }
}

/// A place in a server's queue, given back when dropped.
struct Turn(Servers, String);

impl Turn {
    fn wait(servers: Servers, server: String) -> Turn {
        {
            let mut n = servers.0.lock().unwrap_or_else(|e| e.into_inner());
            while n.get(&server).copied().unwrap_or(0) >= PER_SERVER {
                n = servers.1.wait(n).unwrap_or_else(|e| e.into_inner());
            }
            *n.entry(server.clone()).or_insert(0) += 1;
        }
        Turn(servers, server)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut n = self.0 .0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = n.get_mut(&self.1) {
            *c -= 1;
        }
        self.0 .1.notify_all();
    }
}

/// The network with the page's preloaded files in front of it.
pub(super) struct PreloadedNet {
    pub inner: Arc<dyn Net>,
    pub preload: Arc<Preload>,
}

impl PreloadedNet {
    fn ready(&self, req: &Request) -> Option<Option<Reply>> {
        if req.method == "GET" && req.body.is_none() { self.preload.take(req.url) } else { None }
    }
}

impl Net for PreloadedNet {
    fn request(&self, req: &Request) -> Option<Reply> {
        self.ready(req).unwrap_or_else(|| self.inner.request(req))
    }
    fn stream(&self, req: &Request, sink: &mut dyn FnMut(Part) -> bool) -> bool {
        match self.ready(req) {
            Some(None) => false,
            Some(Some(mut r)) => {
                let body = std::mem::take(&mut r.body);
                if sink(Part::Head(r)) && !body.is_empty() {
                    sink(Part::Data(body));
                }
                true
            }
            None => self.inner.stream(req, sink),
        }
    }
    fn socket(&self, url: &str, page: &str, protocols: &[String], commands: Receiver<ws::Command>, again: Sender<ws::Command>, tell: &mut dyn FnMut(ws::Event) -> bool) {
        self.inner.socket(url, page, protocols, commands, again, tell)
    }
}

/// What a page asked `fetch` for.
pub(super) struct Wanted {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub credentials: String,
    pub mode: String,
}

impl Inbox {
    fn sender(&self, id: u32) -> impl Fn(Event) -> bool + Send + 'static {
        let (tx, waker) = (self.tx.clone(), self.waker.clone());
        move |e| {
            let ok = tx.send((id, e)).is_ok();
            if let Some(w) = &*waker.lock().unwrap_or_else(|e| e.into_inner()) {
                w();
            }
            ok
        }
    }

    pub fn set_waker(&self, w: Box<dyn Fn() + Send>) {
        *self.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(w);
    }

    /// Requests still waiting for an answer to start.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// Starts a request; its events come as `id`. None if it can't have a thread.
    fn fetch(&mut self, net: Arc<dyn Net>, page: String, w: Wanted) -> Option<u32> {
        self.last += 1;
        let id = self.last;
        let stop = Arc::new(AtomicBool::new(false));
        let tell = self.sender(id);
        let (stopped, servers) = (stop.clone(), self.servers.clone());
        std::thread::Builder::new()
            .name("volant-fetch".into())
            .spawn(move || {
                let _turn = Turn::wait(servers, origin_of(&w.url));
                if stopped.load(Ordering::Relaxed) {
                    return;
                }
                let fail = || format!("TypeError: Failed to fetch {}", w.url);
                let mut headers = w.headers.clone();
                let allowed = cors_prepare(&mut |r| net.request(r), &page, &w.method, &w.url, &mut headers, &w.credentials, &w.mode);
                let cors = match allowed {
                    Ok(c) => c,
                    Err(why) => {
                        tell(Event::Fail(why));
                        return;
                    }
                };
                let req = Request { method: &w.method, url: &w.url, headers: &headers, body: w.body.as_deref(), credentials: cors.cookies, initiator: Some(&page), navigation: false, dest: Dest::Fetch };
                let mut refused = None;
                let ok = net.stream(&req, &mut |p| {
                    if stopped.load(Ordering::Relaxed) || refused.is_some() {
                        return false;
                    }
                    match p {
                        Part::Head(r) => match cors_answer(&cors, &w.url, r) {
                            Ok(r) => tell(Event::Head(r)) && !cors.opaque,
                            Err(why) => {
                                refused = Some(why);
                                false
                            }
                        },
                        Part::Data(d) => d.is_empty() || tell(Event::Data(d)),
                    }
                });
                tell(match refused {
                    Some(why) => Event::Fail(why),
                    None if ok || cors.opaque => Event::End,
                    None => Event::Fail(fail()),
                });
            })
            .ok()?;
        self.live.insert(id, stop);
        self.waiting.insert(id);
        Some(id)
    }

    fn socket(&mut self, net: Arc<dyn Net>, page: String, url: String, protocols: Vec<String>) -> Option<u32> {
        self.last += 1;
        let id = self.last;
        let tell = self.sender(id);
        let (tx, rx) = std::sync::mpsc::channel();
        let again = tx.clone();
        std::thread::Builder::new()
            .name("volant-socket".into())
            .spawn(move || net.socket(&url, &page, &protocols, rx, again, &mut |e| tell(Event::Socket(e))))
            .ok()?;
        self.sockets.insert(id, tx);
        Some(id)
    }

    fn stop(&mut self, id: u32) {
        self.waiting.remove(&id);
        if let Some(s) = self.live.remove(&id) {
            s.store(true, Ordering::Relaxed);
        }
    }
}

/// The next thing that arrived, as `__netEvent`'s arguments.
pub(super) fn next_event(i: &mut Interp, st: &S) -> Option<Vec<Value>> {
    loop {
        let (id, e) = st.borrow().inbox.rx.try_recv().ok()?;
        let n = Value::Num(id as f64);
        {
            let mut s = st.borrow_mut();
            let known = s.inbox.live.contains_key(&id) || s.inbox.sockets.contains_key(&id);
            if !known {
                continue; // stopped meanwhile
            }
            s.inbox.waiting.remove(&id);
            match &e {
                Event::End | Event::Fail(_) => {
                    s.inbox.live.remove(&id);
                }
                Event::Socket(ws::Event::Closed(..)) => {
                    s.inbox.sockets.remove(&id);
                }
                _ => {}
            }
        }
        return Some(match e {
            Event::Head(r) => vec![n, str_val("head"), Value::Num(r.status as f64), str_val(&r.content_type), str_val(&r.url), str_val(&raw_headers(&r))],
            Event::Data(d) => vec![n, str_val("data"), volant_js::typed::new_buffer(i, d)],
            Event::End => vec![n, str_val("end")],
            Event::Fail(why) => {
                i.output.push(why.clone());
                vec![n, str_val("fail"), str_val(&why)]
            }
            Event::Socket(ws::Event::Open(p)) => vec![n, str_val("open"), str_val(&p)],
            Event::Socket(ws::Event::Text(t)) => vec![n, str_val("text"), str_val(&t)],
            Event::Socket(ws::Event::Binary(b)) => vec![n, str_val("binary"), volant_js::typed::new_buffer(i, b)],
            Event::Socket(ws::Event::Closed(code, reason, clean)) => {
                if !clean && !reason.is_empty() {
                    i.output.push(format!("WebSocket: {reason}"));
                }
                vec![n, str_val("closed"), Value::Num(code as f64), str_val(if clean { &reason } else { "" }), Value::Bool(clean)]
            }
        });
    }
}

/// An answer's headers as text, without what scripts may not see.
pub(super) fn raw_headers(r: &Reply) -> String {
    r.headers.iter().filter(|(k, _)| k != "set-cookie" && k != "set-cookie2").map(|(k, v)| format!("{k}: {v}\r\n")).collect()
}

/// Reads `__fetch`'s and `__fetchStart`'s arguments: (method, url, body, headers, credentials, mode).
pub(super) fn wanted(i: &mut Interp, st: &S, a: &[Value]) -> Res<Wanted> {
    let method = i.to_str(&arg(a, 0))?.to_uppercase();
    let url = i.to_str(&arg(a, 1))?;
    let body = match arg(a, 2) {
        Value::Undefined | Value::Null => None,
        b => Some(match volant_js::typed::bytes_of(&b) {
            Some(bytes) => bytes,
            None => i.to_str(&b)?.as_bytes().to_vec(),
        }),
    };
    let mut headers = Vec::new();
    if let Value::Obj(list) = arg(a, 3) {
        let list = Value::Obj(list);
        let len = i.get(&list, "length")?;
        for k in 0..(i.to_number(&len).unwrap_or(0.0) as usize).min(200) {
            let pair = i.get(&list, &k.to_string())?;
            let (name, value) = (i.get(&pair, "0")?, i.get(&pair, "1")?);
            headers.push((i.to_str(&name)?.to_string(), i.to_str(&value)?.to_string()));
        }
    }
    let word = |i: &mut Interp, k: usize, or: &str| -> Res<String> {
        Ok(match arg(a, k) {
            Value::Undefined | Value::Null => or.to_string(),
            v => i.to_str(&v)?.to_string(),
        })
    };
    let credentials = word(i, 4, "same-origin")?;
    let mode = word(i, 5, "cors")?;
    let s = st.borrow();
    Ok(Wanted { method, url: resolve_url(&s.base(), &url), headers, body, credentials, mode })
}

pub(super) fn install(i: &mut Interp, st: &S) {
    let hook = |i: &mut Interp, name: &str, f: Value| i.realms[0].0.borrow_mut().set_slot(name, Slot::Data(f));
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __fetchStart(method, url, body, headers, credentials, mode): the request's id, or null
        // if the host's network can't be used while scripts run (or it's not a web address)
        let w = wanted(i, &st2, &a)?;
        if !(w.url.starts_with("http://") || w.url.starts_with("https://")) {
            return Ok(Value::Null);
        }
        let (host, page) = {
            let s = st2.borrow();
            (s.host.clone(), s.url.clone())
        };
        let Some(net) = host.net() else { return Ok(Value::Null) };
        let id = st2.borrow_mut().inbox.fetch(net, page, w);
        Ok(id.map_or(Value::Null, |n| Value::Num(n as f64)))
    });
    hook(i, "__fetchStart", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __fetchStop(id)
        let id = i.to_number(&arg(&a, 0))? as u32;
        st2.borrow_mut().inbox.stop(id);
        Ok(Value::Undefined)
    });
    hook(i, "__fetchStop", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __wsOpen(url, ...protocols): the socket's id, or null if the host has none
        let url = i.to_str(&arg(&a, 0))?.to_string();
        let mut protocols = Vec::new();
        for p in a.iter().skip(1) {
            protocols.push(i.to_str(p)?.to_string());
        }
        let (host, page) = {
            let s = st2.borrow();
            (s.host.clone(), s.url.clone())
        };
        let Some(net) = host.net() else { return Ok(Value::Null) };
        let id = st2.borrow_mut().inbox.socket(net, page, url, protocols);
        Ok(id.map_or(Value::Null, |n| Value::Num(n as f64)))
    });
    hook(i, "__wsOpen", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __wsSend(id, text or bytes)
        let id = i.to_number(&arg(&a, 0))? as u32;
        let c = match volant_js::typed::bytes_of(&arg(&a, 1)) {
            Some(b) => ws::Command::Binary(b),
            None => ws::Command::Text(i.to_str(&arg(&a, 1))?.to_string()),
        };
        Ok(Value::Bool(st2.borrow().inbox.sockets.get(&id).is_some_and(|s| s.send(c).is_ok())))
    });
    hook(i, "__wsSend", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| {
        // __wsClose(id, code or undefined, reason)
        let id = i.to_number(&arg(&a, 0))? as u32;
        let code = match arg(&a, 1) {
            Value::Undefined => None,
            c => Some(i.to_number(&c)? as u16),
        };
        let reason = i.to_str(&arg(&a, 2))?.to_string();
        if let Some(s) = st2.borrow().inbox.sockets.get(&id) {
            let _ = s.send(ws::Command::Close(code, reason));
        }
        Ok(Value::Undefined)
    });
    hook(i, "__wsClose", f);
}
