//! WebSocket (RFC 6455): the opening handshake and the framing, over any
//! [`Transport`]. No extensions are offered, so frames are never compressed.
//!
//! [`run`] owns one socket for its whole life. The calling thread reads; a
//! second one writes, so neither waits for the other.

use crate::http::{self, Connection, CookieStore, Options, Transport, Url};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

/// The most bytes one message may have.
const MAX_MESSAGE: usize = 64 << 20;
/// The handshake's fixed key suffix (RFC 6455, 1.3).
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// What a socket tells its page.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Connected, with the subprotocol the server picked ("" for none).
    Open(String),
    Text(String),
    Binary(Vec<u8>),
    /// Over: the close code, the reason, and whether both sides said goodbye.
    Closed(u16, String, bool),
}

/// What a page asks of its socket.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Text(String),
    Binary(Vec<u8>),
    Close(Option<u16>, String),
    /// (Internal) answers a ping.
    Pong(Vec<u8>),
    /// (Internal) the conversation is over: stop writing.
    Stop,
}

/// `Sec-WebSocket-Accept` for a key.
fn accept_for(key: &str) -> String {
    crate::base64::encode(&crate::hash::sha1(format!("{key}{GUID}").as_bytes()))
}

/// One frame, masked as a client's must be.
pub fn frame(op: u8, data: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 14);
    out.push(0x80 | op);
    match data.len() {
        n if n < 126 => out.push(0x80 | n as u8),
        n if n < 65536 => {
            out.push(0x80 | 126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(0x80 | 127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(&mask);
    out.extend(data.iter().enumerate().map(|(i, b)| b ^ mask[i & 3]));
    out
}

/// What the decoder found in the bytes so far.
#[derive(Debug, PartialEq)]
pub enum Got {
    Text(String),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Pong,
    Close(u16, String),
}

/// Takes a server's frames apart and puts fragmented messages together.
#[derive(Default)]
pub struct Decoder {
    buf: Vec<u8>,
    at: usize,
    /// A message still arriving: its opcode and data.
    partial: Option<(u8, Vec<u8>)>,
}

impl Decoder {
    pub fn feed(&mut self, bytes: &[u8]) {
        if self.at > 0 {
            self.buf.drain(..self.at);
            self.at = 0;
        }
        self.buf.extend_from_slice(bytes);
    }

    /// The next message, None if more bytes are needed; Err is (close code, why).
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Option<Got>, (u16, &'static str)> {
        loop {
            let b = &self.buf[self.at..];
            if b.len() < 2 {
                return Ok(None);
            }
            let (fin, op, masked) = (b[0] & 0x80 != 0, b[0] & 0x0f, b[1] & 0x80 != 0);
            if b[0] & 0x70 != 0 {
                return Err((1002, "a frame used an extension nobody agreed to"));
            }
            if masked {
                return Err((1002, "the server masked a frame"));
            }
            let (len, head) = match b[1] & 0x7f {
                126 if b.len() < 4 => return Ok(None),
                126 => (u16::from_be_bytes([b[2], b[3]]) as u64, 4),
                127 if b.len() < 10 => return Ok(None),
                127 => (u64::from_be_bytes(b[2..10].try_into().expect("8 bytes")), 10),
                n => (n as u64, 2),
            };
            let control = op >= 8;
            if control && (!fin || len > 125) {
                return Err((1002, "a control frame was too long or in pieces"));
            }
            let so_far = self.partial.as_ref().map_or(0, |p| p.1.len());
            if len > MAX_MESSAGE as u64 || so_far + len as usize > MAX_MESSAGE {
                return Err((1009, "a message was too big"));
            }
            let end = head + len as usize;
            if b.len() < end {
                return Ok(None);
            }
            let data = b[head..end].to_vec();
            self.at += end;
            match op {
                0 => match &mut self.partial {
                    None => return Err((1002, "a continuation of nothing")),
                    Some(p) => p.1.extend_from_slice(&data),
                },
                1 | 2 if self.partial.is_some() => return Err((1002, "a new message inside another")),
                1 | 2 => self.partial = Some((op, data)),
                8 => {
                    let code = match data.len() {
                        0 => 1005,
                        1 => return Err((1002, "a close code was cut short")),
                        _ => u16::from_be_bytes([data[0], data[1]]),
                    };
                    let reason = String::from_utf8(data.get(2..).unwrap_or(&[]).to_vec()).map_err(|_| (1007, "a close reason wasn't text"))?;
                    return Ok(Some(Got::Close(code, reason)));
                }
                9 => return Ok(Some(Got::Ping(data))),
                10 => return Ok(Some(Got::Pong)),
                _ => return Err((1002, "an unknown kind of frame")),
            }
            if fin && !control {
                let (op, data) = self.partial.take().expect("just added to");
                return Ok(Some(if op == 1 {
                    Got::Text(String::from_utf8(data).map_err(|_| (1007, "a text message wasn't UTF-8"))?)
                } else {
                    Got::Binary(data)
                }));
            }
        }
    }
}

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut b = [0u8; N];
    if crate::hash::os_random(&mut b) { Ok(b) } else { Err("the system has no randomness to give".into()) }
}

/// The opening handshake: the subprotocol the server chose, and any bytes that came after it.
fn handshake<C: Connection>(conn: &mut C, url: &Url, origin: &str, protocols: &[String], opts: &Options, jar: Option<&dyn CookieStore>) -> Result<(String, Vec<u8>), String> {
    let key = crate::base64::encode(&random::<16>()?);
    let host = if url.default_port() { url.host.clone() } else { format!("{}:{}", url.host, url.port) };
    let mut r = format!(
        "GET {} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nOrigin: {origin}\r\nUser-Agent: {}\r\n",
        url.target, opts.user_agent
    );
    if !protocols.is_empty() {
        r.push_str(&format!("Sec-WebSocket-Protocol: {}\r\n", protocols.join(", ")));
    }
    if let Some(c) = jar.map(|j| j.cookie_header(url, &opts.cookie_context)).filter(|c| !c.is_empty()) {
        r.push_str(&format!("Cookie: {c}\r\n"));
    }
    if r.split("\r\n").any(|l| l.contains(['\r', '\n'])) {
        return Err("a bad header".into());
    }
    r.push_str("\r\n");
    conn.send(r.as_bytes())?;
    let mut buf = Vec::new();
    let end = loop {
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break end;
        }
        if buf.len() > 64 * 1024 {
            return Err("the response headers are too long".into());
        }
        match conn.recv(Duration::from_secs(20))? {
            Some(more) => buf.extend_from_slice(&more),
            None => return Err("the server closed the connection without answering".into()),
        }
    };
    let (status, headers) = http::parse_head(&String::from_utf8_lossy(&buf[..end]))?;
    if let Some(jar) = jar {
        for (_, v) in headers.iter().filter(|(k, _)| k == "set-cookie") {
            jar.store(url, v, &opts.cookie_context);
        }
    }
    let get = |n: &str| headers.iter().find(|(k, _)| k == n).map_or("", |(_, v)| v.as_str());
    if status != 101 {
        return Err(format!("the server answered {status} instead of switching to WebSocket"));
    }
    if !get("upgrade").eq_ignore_ascii_case("websocket") || !get("connection").to_ascii_lowercase().contains("upgrade") || get("sec-websocket-accept") != accept_for(&key) {
        return Err("the server's WebSocket answer was wrong".into());
    }
    let chosen = get("sec-websocket-protocol").to_string();
    if !chosen.is_empty() && !protocols.contains(&chosen) {
        return Err("the server chose a protocol the page didn't offer".into());
    }
    Ok((chosen, buf[end + 4..].to_vec()))
}

/// Connects to `url` (an `http(s)` address standing for `ws(s)`) and carries
/// messages until the socket closes. `tell` returning false ends it (the page is gone).
/// `commands` is the page's side; `again` is a sender to the same channel.
#[allow(clippy::too_many_arguments)]
pub fn run<T: Transport>(
    t: &T,
    url: &Url,
    origin: &str,
    protocols: &[String],
    opts: &Options,
    jar: Option<&dyn CookieStore>,
    commands: Receiver<Command>,
    again: Sender<Command>,
    tell: &mut dyn FnMut(Event) -> bool,
) {
    let opened = t.connect(url.connect_host(), url.port, url.https, Duration::from_secs(20)).and_then(|mut c| {
        let (protocol, rest) = handshake(&mut c, url, origin, protocols, opts, jar)?;
        let writer = c.writer().ok_or("this connection can't read and write at once")?;
        Ok((c, protocol, rest, writer))
    });
    let (mut conn, protocol, rest, mut writer) = match opened {
        Ok(o) => o,
        Err(e) => {
            tell(Event::Closed(1006, e, false));
            return;
        }
    };
    if !tell(Event::Open(protocol)) {
        return;
    }
    // The page's side, on a thread of its own; it says when the page asked to close.
    let closing = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let said_close = closing.clone();
    let _ = std::thread::Builder::new().name("volant-socket".into()).spawn(move || {
        for c in commands {
            let (op, data, last) = match c {
                Command::Text(t) => (1, t.into_bytes(), false),
                Command::Binary(b) => (2, b, false),
                Command::Pong(b) => (10, b, false),
                Command::Close(code, reason) => {
                    let mut d = code.map(|c| c.to_be_bytes().to_vec()).unwrap_or_default();
                    d.extend_from_slice(reason.as_bytes());
                    said_close.store(true, std::sync::atomic::Ordering::SeqCst);
                    (8, d, true)
                }
                Command::Stop => break,
            };
            let Ok(mask) = random::<4>() else { break };
            if writer(&frame(op, &data, mask)).is_err() || last {
                break;
            }
        }
    });
    let mut d = Decoder::default();
    d.feed(&rest);
    let mut idle_after_close = 0;
    let (code, reason, clean) = 'open: loop {
        loop {
            let said = match d.next() {
                Ok(None) => break,
                Ok(Some(Got::Text(t))) => tell(Event::Text(t)),
                Ok(Some(Got::Binary(b))) => tell(Event::Binary(b)),
                Ok(Some(Got::Ping(b))) => again.send(Command::Pong(b)).is_ok(),
                Ok(Some(Got::Pong)) => true,
                Ok(Some(Got::Close(code, reason))) => {
                    // Say goodbye back (unless the page's goodbye is what this answers).
                    if !closing.load(std::sync::atomic::Ordering::SeqCst) {
                        let _ = again.send(Command::Close((code != 1005).then_some(code), String::new()));
                    }
                    break 'open (code, reason, true);
                }
                Err((code, why)) => {
                    let _ = again.send(Command::Close(Some(code), why.into()));
                    break 'open (1006, why.into(), false);
                }
            };
            if !said {
                let _ = again.send(Command::Close(Some(1001), String::new()));
                return;
            }
        }
        match conn.recv(Duration::from_secs(5)) {
            Ok(Some(more)) => d.feed(&more),
            Ok(None) => break (1006, String::new(), false),
            // Quiet for a while is fine, except after the page's own goodbye.
            Err(e) if e == http::QUIET => {
                if closing.load(std::sync::atomic::Ordering::SeqCst) {
                    idle_after_close += 1;
                    if idle_after_close > 1 {
                        break (1006, String::new(), false);
                    }
                }
            }
            Err(e) => break (1006, e, false),
        }
    };
    let _ = again.send(Command::Stop);
    tell(Event::Closed(code, reason, clean));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames() {
        assert_eq!(accept_for("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
        assert_eq!(frame(1, b"Hello", [0x37, 0xfa, 0x21, 0x3d]), [0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58]);
        // A text message in two pieces with a ping between them, a byte at a time.
        let mut d = Decoder::default();
        let mut got = Vec::new();
        for b in [0x01, 0x03, 0x48, 0x65, 0x6c, 0x89, 0x01, 0x7e, 0x80, 0x02, 0x6c, 0x6f, 0x88, 0x05, 0x03, 0xe8, b'b', b'y', b'e'] {
            d.feed(&[b]);
            while let Some(g) = d.next().unwrap() {
                got.push(g);
            }
        }
        assert_eq!(got, [Got::Ping(vec![0x7e]), Got::Text("Hello".into()), Got::Close(1000, "bye".into())]);
        let mut long = vec![0x82, 126, 1, 0];
        long.extend([7u8; 256]);
        let mut d = Decoder::default();
        d.feed(&long);
        assert_eq!(d.next(), Ok(Some(Got::Binary(vec![7; 256]))));
        for (bytes, code) in [(&[0x81u8, 0x81, 0, 0, 0, 0, 0][..], 1002), (&[0xc1, 0][..], 1002), (&[0x81, 1, 0xff][..], 1007), (&[0x80, 0][..], 1002), (&[0x82, 127, 0, 0, 1, 0, 0, 0, 0, 0][..], 1009)] {
            let mut d = Decoder::default();
            d.feed(bytes);
            assert_eq!(d.next().unwrap_err().0, code, "{bytes:?}");
        }
    }
}
