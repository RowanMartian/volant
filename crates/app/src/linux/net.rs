//! Volant's own downloads (filter lists, icons, weather), through libsoup, the
//! system's HTTP client: its TLS, certificates and proxy settings.

use super::ffi::*;
use std::time::Duration;
use volant_core::http::{Connection, Options, Response};

/// Options with Volant's User-Agent.
pub fn options() -> Options {
    Options { user_agent: format!("Volant/{}", crate::VERSION), ..Default::default() }
}

unsafe extern "C" fn header(name: Str, value: Str, out: P) {
    (*(out as *mut Vec<(String, String)>)).push((text(name).to_ascii_lowercase(), text(value)));
}

/// GETs `url` (blocking: not for the main thread).
pub fn get(url: &str, opts: &Options) -> Result<Response, String> {
    let until = std::time::Instant::now() + opts.deadline;
    unsafe {
        let session = Obj::own(soup_session_new());
        soup_session_set_timeout(session.ptr(), 20);
        soup_session_set_user_agent(session.ptr(), c(&opts.user_agent).as_ptr());
        let msg = Obj::take(soup_message_new(c"GET".as_ptr(), c(url).as_ptr())).ok_or("not an address")?;
        for (k, v) in &opts.headers {
            soup_message_headers_append(soup_message_get_request_headers(msg.ptr()), c(k).as_ptr(), c(v).as_ptr());
        }
        let mut err = std::ptr::null_mut();
        let Some(stream) = Obj::take(soup_session_send(session.ptr(), msg.ptr(), NULL, &mut err)) else {
            return Err(take_error(err).2);
        };
        let mut body = Vec::new();
        let mut buf = vec![0u8; 64 << 10];
        loop {
            match g_input_stream_read(stream.ptr(), buf.as_mut_ptr(), buf.len(), NULL, &mut err) {
                0 => break,
                n if n < 0 => return Err(take_error(err).2),
                n => body.extend_from_slice(&buf[..n as usize]),
            }
            if body.len() > opts.limit {
                return Err("the response is bigger than allowed".into());
            }
            if std::time::Instant::now() > until {
                return Err("timed out".into());
            }
        }
        let mut headers: Vec<(String, String)> = Vec::new();
        soup_message_headers_foreach(soup_message_get_response_headers(msg.ptr()), header, &mut headers as *mut _ as P);
        Ok(Response { status: soup_message_get_status(msg.ptr()) as u16, headers, body, url: url.to_string() })
    }
}

/// GETs `url` and returns the body of a 2xx answer.
pub fn fetch(url: &str, limit: usize) -> Result<Vec<u8>, String> {
    let r = get(url, &Options { limit, ..options() })?;
    if r.ok() {
        Ok(r.body)
    } else {
        Err(format!("{} answered {}", volant_core::omnibox::host(url), r.status))
    }
}

/// [`fetch`] as UTF-8 text.
pub fn fetch_text(url: &str, limit: usize) -> Result<String, String> {
    fetch(url, limit).map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// A connection to a mail server, encrypted from the start, through GIO.
pub struct MailConn {
    conn: Obj,
    host: String,
}
// SAFETY: one thread has it at a time.
unsafe impl Send for MailConn {}

/// Connects to a mail server. Its certificate has to be good, unless it's on
/// this computer: Proton's Bridge makes its own, and nothing leaves.
pub fn mail_connect(host: &str, port: u16) -> Result<MailConn, String> {
    unsafe {
        let client = Obj::own(g_socket_client_new());
        g_socket_client_set_tls(client.ptr(), 1);
        g_socket_client_set_timeout(client.ptr(), 20);
        if volant_core::imap::is_here(host) {
            g_socket_client_set_tls_validation_flags(client.ptr(), 0);
        }
        let mut err = std::ptr::null_mut();
        let conn = Obj::take(g_socket_client_connect_to_host(client.ptr(), c(host).as_ptr(), port, NULL, &mut err)).ok_or_else(|| take_error(err).2)?;
        Ok(MailConn { conn, host: host.to_string() })
    }
}

impl Connection for MailConn {
    fn send(&mut self, data: &[u8]) -> Result<(), String> {
        unsafe {
            g_socket_set_timeout(g_socket_connection_get_socket(self.conn.ptr()), 30);
            let mut err = std::ptr::null_mut();
            let to = g_io_stream_get_output_stream(self.conn.ptr());
            if g_output_stream_write_all(to, data.as_ptr(), data.len(), std::ptr::null_mut(), NULL, &mut err) == 0 {
                return Err(format!("{}: {}", self.host, take_error(err).2));
            }
        }
        Ok(())
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        let mut buf = vec![0; 64 << 10];
        unsafe {
            g_socket_set_timeout(g_socket_connection_get_socket(self.conn.ptr()), timeout.as_secs().max(1) as u32);
            let mut err = std::ptr::null_mut();
            match g_input_stream_read(g_io_stream_get_input_stream(self.conn.ptr()), buf.as_mut_ptr(), buf.len(), NULL, &mut err) {
                0 => Ok(None),
                n if n < 0 => Err(format!("{}: {}", self.host, take_error(err).2)),
                n => {
                    buf.truncate(n as usize);
                    Ok(Some(buf))
                }
            }
        }
    }
}
