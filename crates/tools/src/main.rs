//! Volant's build tools, so packaging needs nothing but Rust and Apple's
//! signing and disk-image tools:
//!
//! ```text
//! volant-tools site [ROOT]                     site/*.html → docs/ (the website)
//! volant-tools lipo -output OUT THIN THIN...   one universal binary from thin ones
//! volant-tools lipo -info FILE                 the architectures in a binary
//! volant-tools zip SRC_DIR OUT.zip             zip a folder, keeping it as the top level
//! volant-tools unzip IN.zip DIR                unpack (as Volant's updater does)
//! volant-tools sha256 FILE...                  SHA-256 of each file
//! volant-tools render IN.html OUT.svg [--width N] [--reader URL] [--css FILE]... [--dark] [--sans]
//!                                              draw a page with Volant's own engine
//!                                              (--reader: as Reader view of URL; images
//!                                              without a known size are drawn 3:2)
//!     [--scripts URL] [--eval JS] [--type TEXT] [--then JS]
//!                                              …after running the page's JavaScript as at URL
//!                                              (then JS, typing into the focused field, more JS)
//!                                              (other files fetched with curl; console printed)
//! volant-tools js FILE.js                      run a script with Volant's own JavaScript engine
//! volant-tools test262 DIR OUT.tsv [--jobs N] [--only TEXT] [--baseline FILE [--write-baseline]]
//!                                              the ECMAScript conformance suite (see test262.rs)
//! volant-tools survey SITES.txt OUT_DIR [--jobs N] [--only TEXT] [--apps]
//!                                              run each site through Canard's steps and
//!                                              report what shows, what falls back, errors and timings
//! volant-tools wpt WPT_DIR LIST OUT_DIR [--jobs N] [--baseline FILE [--write-baseline]]
//!                                              web-platform-tests' testharness.js tests (see wpt.rs)
//! volant-tools reftest WPT_DIR LIST OUT_DIR [--jobs N] [--shots] [--baseline FILE [--write-baseline]]
//!                                              web-platform-tests' reftests, compared in pixels (see reftest.rs)
//! volant-tools shot DIR PATH OUT.png             draw DIR/PATH as reftests do (800×600), into a PNG
//! ```

#[global_allocator]
static HEAP: volant_core::heap::Heap = volant_core::heap::Heap;

mod site;
mod survey;
mod test262;
mod reftest;
mod wpt;
mod html5lib;

use std::path::{Path, PathBuf};
use volant_core::{hash, macho, zip};

/// The network for page scripts in previews: curl (where it's installed).
pub(crate) struct CurlHost;

/// The User-Agent sent with curl's requests (VOLANT_UA overrides it).
pub(crate) fn user_agent() -> String {
    std::env::var("VOLANT_UA").unwrap_or_else(|_| volant_engine::script::USER_AGENT.to_string())
}

impl volant_engine::script::Net for CurlHost {
    fn request(&self, req: &volant_engine::script::Request) -> Option<volant_engine::script::Reply> {
        volant_engine::script::Host::request(self, req)
    }
    fn stream(&self, req: &volant_engine::script::Request, sink: &mut dyn FnMut(volant_engine::script::Part) -> bool) -> bool {
        use volant_engine::script::{Part, Reply};
        let events = req.headers.iter().any(|(_, v)| v.contains("text/event-stream"));
        if !req.url.starts_with("http://") || (req.method == "GET" && !events) {
            let Some(mut r) = volant_engine::script::Host::request(self, req) else { return false };
            let body = std::mem::take(&mut r.body);
            return sink(Part::Head(r)) && sink(Part::Data(body));
        }
        let opts = volant_core::http::Options { headers: req.headers.to_vec(), method: req.method.into(), body: req.body.map(<[u8]>::to_vec), ..Default::default() };
        volant_core::http::send_streaming(&PlainTcp, req.url, &opts, None, &mut |p| match p {
            volant_core::http::Part::Head(r) => {
                let ty = r.header("content-type").unwrap_or("").to_string();
                sink(Part::Head(Reply { status: r.status, content_type: ty, body: Vec::new(), url: r.url, headers: r.headers }))
            }
            volant_core::http::Part::Data(d) => sink(Part::Data(d)),
        })
        .is_ok()
    }
    fn socket(
        &self,
        url: &str,
        page: &str,
        protocols: &[String],
        commands: std::sync::mpsc::Receiver<volant_core::ws::Command>,
        again: std::sync::mpsc::Sender<volant_core::ws::Command>,
        tell: &mut dyn FnMut(volant_core::ws::Event) -> bool,
    ) {
        match volant_core::http::Url::parse(url) {
            Some(u) => volant_core::ws::run(&PlainTcp, &u, &volant_engine::script::origin_of(page), protocols, &Default::default(), None, commands, again, tell),
            None => {
                tell(volant_core::ws::Event::Closed(1006, String::new(), false));
            }
        }
    }
}

/// Connections without TLS, for pages' sockets and streams to servers on this machine (curl does the rest).
struct PlainTcp;

struct PlainConn(std::net::TcpStream);

impl volant_core::http::Transport for PlainTcp {
    type Conn = PlainConn;
    fn connect(&self, host: &str, port: u16, tls: bool, timeout: std::time::Duration) -> Result<PlainConn, String> {
        use std::net::ToSocketAddrs;
        if tls {
            return Err("these tools have no TLS of their own".into());
        }
        let at = (host, port).to_socket_addrs().map_err(|e| e.to_string())?.next().ok_or("no address")?;
        std::net::TcpStream::connect_timeout(&at, timeout).map(PlainConn).map_err(|e| e.to_string())
    }
}

impl volant_core::http::Connection for PlainConn {
    fn send(&mut self, data: &[u8]) -> Result<(), String> {
        std::io::Write::write_all(&mut self.0, data).map_err(|e| e.to_string())
    }
    fn recv(&mut self, timeout: std::time::Duration) -> Result<Option<Vec<u8>>, String> {
        self.0.set_read_timeout(Some(timeout)).map_err(|e| e.to_string())?;
        let mut b = vec![0u8; 16384];
        match std::io::Read::read(&mut self.0, &mut b) {
            Ok(0) => Ok(None),
            Ok(n) => Ok(Some(b[..n].to_vec())),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => Err(volant_core::http::QUIET.into()),
            Err(e) => Err(e.to_string()),
        }
    }
    fn writer(&self) -> Option<volant_core::http::Writer> {
        let mut s = self.0.try_clone().ok()?;
        Some(Box::new(move |d| std::io::Write::write_all(&mut s, d).map_err(|e| e.to_string())))
    }
}

impl volant_engine::script::Host for CurlHost {
    fn net(&self) -> Option<std::sync::Arc<dyn volant_engine::script::Net>> {
        Some(std::sync::Arc::new(CurlHost))
    }
    fn background(&self) -> Option<volant_engine::script::Fetch> {
        Some(std::sync::Arc::new(|url: &str, page: &str, dest| volant_engine::script::Host::get_as(&CurlHost, url, page, dest)))
    }
    fn request(&self, req: &volant_engine::script::Request) -> Option<volant_engine::script::Reply> {
        use volant_engine::script::Reply;
        let (method, url) = (req.method, req.url);
        if let Some(path) = url.strip_prefix("file://") {
            // Local files, for testing pages offline.
            let path = path.split(['?', '#']).next().unwrap_or(path);
            return std::fs::read(path).ok().map(|b| Reply::ok(200, "", b));
        }
        if !url.starts_with("http") {
            return None;
        }
        // VOLANT_CACHE=dir replays GETs from (and records them into) dir, so a
        // page's scripts can be timed without the network.
        let cache = std::env::var("VOLANT_CACHE").ok().filter(|_| method == "GET").map(|dir| {
            let digest = hash::sha256(url.as_bytes());
            let name: String = digest.iter().take(10).map(|b| format!("{b:02x}")).collect();
            format!("{dir}/{name}")
        });
        if let Some(c) = &cache {
            if let Ok(b) = std::fs::read(c) {
                let nl = b.iter().position(|&x| x == b'\n')?;
                let head = String::from_utf8_lossy(&b[..nl]).to_string();
                let (code, ty) = head.split_once(' ').unwrap_or((&head, ""));
                let mut reply = Reply::ok(code.parse().ok()?, ty, b[nl + 1..].to_vec());
                // Its address after redirects and its headers, kept beside it (when recorded).
                if let Ok(side) = std::fs::read_to_string(format!("{c}.h")) {
                    let mut lines = side.lines();
                    if let Some(u) = lines.next().filter(|u| !u.is_empty() && *u != url) {
                        reply.url = u.to_string();
                    }
                    reply.headers = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.to_string(), v.trim().to_string())).collect();
                }
                return Some(reply);
            }
        }
        let mut cmd = std::process::Command::new("curl");
        cmd.args(["-sL", "--compressed", "--max-time", "20", "-A", &user_agent(), "-D", "/dev/stderr", "-X", method, "-w", "\n%{http_code} %{url_effective} %{content_type}", url]);
        for (k, v) in req.headers {
            cmd.args(["-H", &format!("{k}: {v}")]);
        }
        let out = match req.body {
            Some(b) => {
                use std::io::Write;
                cmd.args(["--data-binary", "@-"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
                let mut child = cmd.spawn().ok()?;
                child.stdin.take()?.write_all(b).ok()?;
                child.wait_with_output().ok()?
            }
            None => cmd.output().ok()?,
        };
        let mut body = out.stdout;
        let nl = body.iter().rposition(|&b| b == b'\n')?;
        let tail = String::from_utf8_lossy(&body[nl + 1..]).to_string();
        body.truncate(nl);
        let (code, rest) = tail.split_once(' ').unwrap_or((&tail, ""));
        let (final_url, ty) = rest.split_once(' ').unwrap_or((rest, ""));
        // VOLANT_DUMP=dir keeps a copy of everything fetched (for debugging pages).
        if let Ok(dir) = std::env::var("VOLANT_DUMP") {
            let n = std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0);
            let _ = std::fs::write(format!("{dir}/{n:03}.txt"), &body);
            eprintln!("fetched {n:03}: {url}");
        }
        let mut reply = Reply::ok(code.parse().ok()?, ty, body);
        // The headers (curl writes one block per redirect; the last is the answer's).
        let head = String::from_utf8_lossy(&out.stderr);
        let last = head.trim_end().rsplit("\r\n\r\n").next().unwrap_or("");
        reply.headers = last.lines().skip(1).filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
        if final_url != url {
            reply.url = final_url.to_string();
        }
        if let Some(c) = &cache {
            let mut rec = format!("{code} {ty}\n").into_bytes();
            rec.extend_from_slice(&reply.body);
            let _ = std::fs::write(c, rec);
            let side: String = std::iter::once(final_url.to_string()).chain(reply.headers.iter().map(|(k, v)| format!("{k}: {v}"))).collect::<Vec<_>>().join("\n");
            let _ = std::fs::write(format!("{c}.h"), side);
        }
        Some(reply)
    }
}

/// For previews: every image is a 1200 x 800 photo (nothing is downloaded).
pub(crate) struct PreviewImages;

impl volant_engine::Images for PreviewImages {
    fn size(&self, src: &str) -> Option<(f32, f32)> {
        (!src.is_empty()).then_some((1200.0, 800.0))
    }
}

fn read(p: &str) -> Result<Vec<u8>, String> {
    std::fs::read(p).map_err(|e| format!("{p}: {e}"))
}

fn write(p: &str, data: &[u8]) -> Result<(), String> {
    std::fs::write(p, data).map_err(|e| format!("{p}: {e}"))
}

fn run(args: &[String]) -> Result<(), String> {
    let arg = |i: usize| args.get(i).map(String::as_str).ok_or_else(|| format!("missing argument {i}; see the top of crates/tools/src/main.rs"));
    match arg(0)? {
        "js" => {
            let src = String::from_utf8(read(arg(1)?)?).map_err(|_| "the script isn't UTF-8".to_string())?;
            let t = std::time::Instant::now();
            let (printed, result) = volant_js::run(&src);
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            for l in printed {
                println!("{l}");
            }
            result.map_err(|e| format!("uncaught {e}"))?;
            eprintln!("(ran in {ms:.1} ms)");
        }
        "test262" => test262::run(&args[1..])?,
        "test262-batch" => test262::batch(arg(1)?),
        "js-compile" => {
            // Parse and compile each file (no running): where script start-up time goes.
            let (mut tp, mut tc, mut bytes) = (0.0, 0.0, 0);
            let t = std::time::Instant::now();
            for f in &args[1..] {
                let src = String::from_utf8_lossy(&read(f)?).into_owned();
                bytes += src.len();
                match volant_js::compile_only(&src) {
                    Ok((p, c)) => {
                        tp += p;
                        tc += c;
                    }
                    Err(e) => eprintln!("{f}: {e}"),
                }
            }
            println!("{} files, {:.1} MB: parse {tp:.0} ms, compile {tc:.0} ms, total {:.0} ms", args.len() - 1, bytes as f64 / 1e6, t.elapsed().as_secs_f64() * 1000.0);
        }
        "js-dis" => {
            let src = String::from_utf8(read(arg(1)?)?).map_err(|_| "the script isn't UTF-8".to_string())?;
            print!("{}", volant_js::disassemble(&src)?);
        }
        "site" => {
            let root = args.get(1).map(PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
            let built = site::build(&root)?;
            println!("built {}", built.join(", "));
        }
        "lipo" if arg(1)? == "-info" => {
            let data = read(arg(2)?)?;
            let names: Vec<&str> = match macho::slices(&data) {
                Ok(s) => s.iter().map(|x| macho::arch_name(x.0)).collect(),
                Err(_) => vec![macho::arch_name(macho::cpu(&data)?.0)],
            };
            println!("{}: {}", arg(2)?, names.join(" "));
        }
        "lipo" if arg(1)? == "-output" => {
            let out = arg(2)?;
            let thins: Vec<Vec<u8>> = args[3..].iter().map(|p| read(p)).collect::<Result<_, _>>()?;
            let refs: Vec<&[u8]> = thins.iter().map(Vec::as_slice).collect();
            write(out, &macho::fat(&refs)?)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(out, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
            }
        }
        "zip" => {
            let data = zip::pack_dir(Path::new(arg(1)?))?;
            write(arg(2)?, &data)?;
            println!("{}: {} bytes", arg(2)?, data.len());
        }
        "unzip" => {
            let data = read(arg(1)?)?;
            let files = zip::extract_to(&data, Path::new(arg(2)?), 1 << 30)?;
            println!("{} files", files.len());
        }
        "sha256" => {
            for p in &args[1..] {
                println!("{}  {p}", hash::hex(&hash::sha256(&read(p)?)));
            }
        }
        "render" => {
            let html = String::from_utf8_lossy(&read(arg(1)?)?).into_owned();
            let out = arg(2)?;
            let flag = |name: &str| args.iter().position(|a| a == name);
            let value = |name: &str| flag(name).and_then(|i| args.get(i + 1)).cloned();
            let width: f32 = value("--width").map(|w| w.parse().map_err(|_| "bad --width")).transpose()?.unwrap_or(900.0);
            let (doc, css) = match value("--reader") {
                Some(url) => {
                    let a = volant_core::reader::extract(&html, &url).ok_or("no article found on that page")?;
                    let host = volant_core::omnibox::host(&url).to_string();
                    let o = volant_engine::reader::Options { dark: flag("--dark").is_some(), size: 20.0, serif: flag("--sans").is_none() };
                    volant_engine::reader::document(&a, &host, &o)
                }
                None => (html, String::new()),
            };
            let mut sheets = vec![css];
            for (i, a) in args.iter().enumerate() {
                if a == "--css" {
                    let f = args.get(i + 1).ok_or("--css needs a file")?;
                    sheets.push(String::from_utf8_lossy(&read(f)?).into_owned());
                }
            }
            let env = volant_engine::Env { width, height: 768.0, dark: flag("--dark").is_some() };
            let started = std::time::Instant::now();
            let page = match value("--scripts") {
                Some(url) => {
                    use volant_engine::script;
                    let host: std::rc::Rc<dyn script::Host> = std::rc::Rc::new(CurlHost);
                    let mut rt = script::Runtime::new(&doc, &url, env, host.clone());
                    let setup = started.elapsed();
                    rt.run_scripts();
                    let ran = started.elapsed();
                    if let Some(code) = value("--eval") {
                        rt.interp.reset_steps(5_000_000);
                        match rt.interp.run(&code) {
                            Ok(v) => {
                                let shown = rt.interp.to_str(&v).map(|s| s.to_string()).unwrap_or_default();
                                println!("eval: {shown}");
                            }
                            Err(e) => println!("eval error: {e}"),
                        }
                    }
                    if let Some(text) = value("--type") {
                        rt.type_text(&text);
                        rt.tick();
                    }
                    if let Some(code) = value("--then") {
                        rt.interp.reset_steps(5_000_000);
                        match rt.interp.run(&code) {
                            Ok(v) => println!("then: {}", rt.interp.to_str(&v).map(|s| s.to_string()).unwrap_or_default()),
                            Err(e) => println!("then error: {e}"),
                        }
                    }
                    for line in rt.take_console() {
                        let n = line.chars().count();
                        println!("console: {}", if n > 400 { format!("{}…{}", line.chars().take(120).collect::<String>(), line.chars().skip(n - 260).collect::<String>()) } else { line });
                    }
                    let snap = rt.snapshot();
                    // Linked style sheets, fetched too (unless given with --css).
                    // (Each in its link's place; the sheets given go after them.)
                    let mut linked = Vec::new();
                    if !args.iter().any(|a| a == "--css") {
                        for (href, media) in script::stylesheet_links(&snap.dom, &snap.url) {
                            // (One text per link, empty for one that failed, so each goes in its place.)
                            let text = rt.host().get_for(&href, &snap.url).filter(|r| r.success()).map(|r| String::from_utf8_lossy(&r.body).into_owned()).unwrap_or_default();
                            linked.push(if text.is_empty() || media.is_empty() || media == "all" { text } else { format!("@media {media} {{\n{text}\n}}") });
                        }
                    }
                    linked.extend(sheets);
                    println!("scripts: set up in {:.0} ms, ran in {:.0} ms", setup.as_secs_f64() * 1000.0, (ran - setup).as_secs_f64() * 1000.0);
                    script::render_snapshot(&snap, &linked, env, &volant_engine::ApproxFonts, &PreviewImages)
                }
                None => volant_engine::render_in(&doc, &sheets, env, &volant_engine::ApproxFonts, &PreviewImages),
            };
            let took = started.elapsed();
            write(out, volant_engine::svg::to_svg(&page).as_bytes())?;
            println!("{out}: {} x {} px, {} items, {} links, laid out in {:.1} ms", page.width, page.height.ceil(), page.items.len(), page.links.len(), took.as_secs_f64() * 1000.0);
        }
        "survey" => survey::run(&args[1..])?,
        "survey-one" => survey::one(arg(1)?),
        "wpt" => wpt::run(&args[1..])?,
        "wpt-one" => wpt::one(arg(1)?, arg(2)?),
        "html5lib" => html5lib::run(&args[1..])?,
        "reftest" => reftest::run(&args[1..])?,
        "reftest-one" => reftest::one(arg(1)?, arg(2)?, args.get(3).map(String::as_str)),
        "shot" => reftest::shot(arg(1)?, arg(2)?, arg(3)?)?,
        other => return Err(format!("unknown command {other:?}; see the top of crates/tools/src/main.rs")),
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Page scripts nest deeply: give them the stack a browser's content thread has.
    let worker = std::thread::Builder::new().stack_size(volant_engine::script::STACK).spawn(move || run(&args));
    let result = match worker {
        Ok(h) => h.join().unwrap_or_else(|_| Err("crashed".into())),
        Err(e) => Err(e.to_string()),
    };
    if let Err(e) = result {
        eprintln!("volant-tools: {e}");
        std::process::exit(1);
    }
}
