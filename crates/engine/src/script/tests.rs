use super::*;
use crate::{ApproxFonts, NoImages};

struct FakeHost;

impl Host for FakeHost {
    fn request(&self, req: &Request) -> Option<Reply> {
        let body = req.body.map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
        match req.url {
            "https://example.com/data.json" => Some(Reply::ok(200, "application/json", br#"{"items":["alpha","beta"]}"#.to_vec())),
            "https://example.com/dir/app.js" => Some(Reply::ok(200, "text/javascript", b"document.getElementById('ext').textContent = 'external ran'".to_vec())),
            "https://example.com/dir/mod/util.js" => Some(Reply::ok(200, "text/javascript", b"export const twice = n => n * 2; export default 'util';".to_vec())),
            "https://cdn.example.com/lib/fmt.js" => Some(Reply::ok(200, "text/javascript", b"import u from 'https://example.com/dir/mod/util.js'; export const fmt = s => `[${s}|${u}]`;".to_vec())),
            "https://example.com/dir/worker.js" => Some(Reply::ok(200, "text/javascript", b"importScripts('lib.js'); onmessage = e => postMessage([typeof self, typeof document, twice(e.data)].join('|'))".to_vec())),
            "https://example.com/dir/lib.js" => Some(Reply::ok(200, "text/javascript", b"function twice(n) { return n * 2 }".to_vec())),
            "https://example.com/echo" => Some(Reply::ok(200, "text/plain", format!("{} {body}", req.method).into_bytes())),
            "https://example.com/headers" => {
                let h: Vec<String> = req.headers.iter().filter(|(k, _)| k != "Referer" && k != "Origin").map(|(k, v)| format!("{}={v}", k.to_ascii_lowercase())).collect();
                let mut r = Reply::ok(200, "text/plain", h.join("&").into_bytes());
                r.headers = vec![("x-answer".into(), "42".into()), ("set-cookie".into(), "hidden=1".into())];
                Some(r)
            }
            // Another origin: open to all, closed, open with credentials, and one that needs a preflight.
            u if u.starts_with("https://api.other.com/") => {
                let path = &u["https://api.other.com".len()..];
                let origin = req.headers.iter().find(|(k, _)| k == "Origin").map(|(_, v)| v.clone()).unwrap_or_default();
                let token = req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("x-token"));
                let mut r = Reply::ok(200, "text/plain", format!("{} {path} creds={} origin={origin} token={token}", req.method, req.credentials).into_bytes());
                let mut h = vec![("x-secret".to_string(), "s".to_string()), ("x-shown".to_string(), "v".to_string())];
                match path {
                    "/open" => h.extend([("access-control-allow-origin".into(), "*".into()), ("access-control-expose-headers".into(), "x-shown".into())]),
                    "/creds" => h.extend([("access-control-allow-origin".into(), "https://example.com".into()), ("access-control-allow-credentials".into(), "true".into())]),
                    "/put" if req.method == "OPTIONS" => {
                        h.extend([("access-control-allow-origin".into(), "https://example.com".into()), ("access-control-allow-methods".into(), "PUT".into()), ("access-control-allow-headers".into(), "x-token".into())]);
                        r.body.clear();
                    }
                    "/put" => h.push(("access-control-allow-origin".into(), "https://example.com".into())),
                    _ => {}
                }
                r.headers = h;
                Some(r)
            }
            _ => None,
        }
    }
}

fn page(html: &str) -> Runtime {
    let mut rt = Runtime::new(html, "https://example.com/dir/page.html?q=1", Env { width: 800.0, height: 600.0, dark: false }, Rc::new(FakeHost));
    rt.run_scripts();
    rt
}

fn text_of(rt: &Runtime, id: &str) -> String {
    let s = rt.state.borrow();
    let n = (0..s.dom.nodes.len() as NodeId).find(|&n| s.dom.attr(n, "id") == Some(id) && connected(&s.dom, n)).expect(id);
    s.dom.text(n)
}

fn console(rt: &mut Runtime) -> String {
    rt.take_console().join("\n")
}

#[test]
fn urls_resolve() {
    let b = "https://a.com/x/y/z.html?q=1#f";
    assert_eq!(resolve_url(b, "w.html"), "https://a.com/x/y/w.html");
    assert_eq!(resolve_url(b, "../w"), "https://a.com/x/w");
    assert_eq!(resolve_url(b, "/root?a"), "https://a.com/root?a");
    assert_eq!(resolve_url(b, "//cdn.com/s.js"), "https://cdn.com/s.js");
    assert_eq!(resolve_url(b, "?p=2"), "https://a.com/x/y/z.html?p=2");
    assert_eq!(resolve_url(b, "#top"), "https://a.com/x/y/z.html?q=1#top");
    assert_eq!(resolve_url(b, "mailto:me@x.com"), "mailto:me@x.com");
    assert_eq!(resolve_url("https://a.com", "b/./c/../d"), "https://a.com/b/d");
}

#[test]
fn scripts_build_and_change_the_dom() {
    let mut rt = page(
        r#"<html><head><title>Old</title></head><body>
        <ul id="list"></ul><p id="greet">hi</p><div id="ext"></div><p id="count"></p>
        <script>
          const list = document.getElementById('list')
          for (const name of ['one', 'two', 'three']) {
            const li = document.createElement('li')
            li.textContent = name
            li.className = 'item'
            list.appendChild(li)
          }
          list.children[1].remove()
          document.querySelector('#greet').innerHTML = '<b>Hello</b>, <i>world</i>'
          document.title = 'New ' + document.querySelectorAll('li.item').length
          document.getElementById('count').textContent = [...document.querySelectorAll('li')].map(l => l.textContent).join('+')
          const p = document.createElement('p'); p.id = 'made'; p.dataset.kind = 'note'; p.style.color = 'red'
          p.append('made ', document.createElement('span'))
          document.body.insertBefore(p, document.body.firstElementChild)
          console.log(document.body.firstElementChild === p, p.parentNode === document.body, p.closest('body').tagName, document.documentElement.nodeName)
          console.log(location.hostname, location.pathname, new URL('../x?y=2', location.href).href, document.querySelector('ul').matches('#list'))
        </script>
        <script src="app.js"></script>
        </body></html>"#,
    );
    assert_eq!(console(&mut rt), "true true BODY HTML\nexample.com /dir/page.html https://example.com/x?y=2 true");
    assert_eq!(text_of(&rt, "list"), "onethree");
    assert_eq!(text_of(&rt, "greet"), "Hello, world");
    assert_eq!(text_of(&rt, "count"), "one+three");
    assert_eq!(text_of(&rt, "ext"), "external ran");
    let snap = rt.snapshot();
    assert_eq!(snap.title, "New 2");
    let made = (0..snap.dom.nodes.len() as NodeId).find(|&n| snap.dom.attr(n, "id") == Some("made")).unwrap();
    assert_eq!(snap.dom.attr(made, "data-kind"), Some("note"));
    assert_eq!(snap.dom.attr(made, "style"), Some("color: red"));
    // The snapshot is in document order and lays out.
    let page = render_snapshot(&snap, &[], Env { width: 800.0, height: 600.0, dark: false }, &ApproxFonts, &NoImages);
    let svg = crate::svg::to_svg(&page);
    assert!(svg.contains(">Hello</text>") && svg.contains(">one</text>") && !svg.contains(">two</text>"), "{svg}");
}

#[test]
fn events_bubble_and_cancel() {
    let mut rt = page(
        r#"<body><div id="outer"><button id="btn">Press</button></div><p id="out"></p><a id="link" href="/next">go</a><a id="stay" href="/stay">no</a>
        <script>
          const log = []
          const out = document.getElementById('out')
          document.getElementById('outer').addEventListener('click', e => log.push('outer:' + e.target.id))
          document.addEventListener('click', () => log.push('document'), { capture: true })
          window.addEventListener('click', () => log.push('window'))
          const btn = document.getElementById('btn')
          btn.addEventListener('click', e => { log.push('button'); out.textContent = 'clicked ' + (++btn.dataset.n || 1) }, { once: false })
          document.getElementById('stay').onclick = e => { e.preventDefault(); log.push('stayed') }
          document.addEventListener('DOMContentLoaded', () => log.push('ready'))
          window.onload = () => log.push('loaded')
          setTimeout(() => log.push('timer'), 100)
          btn.addEventListener('custom', e => log.push('custom ' + e.detail))
          btn.dispatchEvent(new CustomEvent('custom', { detail: 42 }))
          window.report = () => console.log(log.join(', '))
        </script></body>"#,
    );
    let btn = {
        let s = rt.state.borrow();
        (0..s.dom.nodes.len() as NodeId).find(|&n| s.dom.attr(n, "id") == Some("btn")).unwrap()
    };
    rt.click(btn);
    assert_eq!(text_of(&rt, "out"), "clicked 1");
    rt.interp.run("report()").unwrap();
    assert_eq!(console(&mut rt), "custom 42, ready, loaded, timer, document, button, outer:btn, window");
    let link = |rt: &Runtime, id: &str| {
        let s = rt.state.borrow();
        (0..s.dom.nodes.len() as NodeId).find(|&n| s.dom.attr(n, "id") == Some(id)).unwrap()
    };
    let stay = link(&rt, "stay");
    rt.click(stay);
    assert_eq!(rt.take_navigation(), None, "cancelled by preventDefault");
    let go = link(&rt, "link");
    rt.click(go);
    assert_eq!(rt.take_navigation().map(|n| n.url).as_deref(), Some("https://example.com/next"));
}

#[test]
fn forms_typing_and_submit() {
    let mut rt = page(
        r#"<body><form id="f" action="/search"><input id="q" name="q" placeholder="Search"><input type="checkbox" name="safe" id="safe">
        <select name="lang" id="lang"><option value="en">English</option><option value="fr">French</option></select>
        <input type="submit" value="Go"></form><p id="live"></p>
        <script>
          const q = document.getElementById('q')
          q.addEventListener('input', () => { document.getElementById('live').textContent = 'typing ' + q.value })
        </script></body>"#,
    );
    let id = |rt: &Runtime, id: &str| {
        let s = rt.state.borrow();
        (0..s.dom.nodes.len() as NodeId).find(|&n| s.dom.attr(n, "id") == Some(id)).unwrap()
    };
    let q = id(&rt, "q");
    rt.click(q);
    assert_eq!(rt.focused(), Some(q));
    rt.type_text("volant rs");
    rt.key("Backspace");
    assert_eq!(text_of(&rt, "live"), "typing volant r");
    // The caret moves, and typing goes where it is.
    rt.key("Home");
    rt.type_text(">");
    rt.key("End");
    rt.key("ArrowLeft");
    rt.key("Delete");
    rt.key("ArrowLeft");
    rt.key("Backspace");
    assert_eq!(text_of(&rt, "live"), "typing >volan ");
    rt.key("Home");
    rt.key("Delete");
    rt.key("End");
    rt.key("Backspace");
    rt.type_text("t r");
    assert_eq!(text_of(&rt, "live"), "typing volant r");
    let safe = id(&rt, "safe");
    rt.click(safe);
    let lang = id(&rt, "lang");
    rt.click(lang);
    let (menu_for, items) = rt.take_menu().expect("a select opens its menu");
    assert_eq!(menu_for, lang);
    assert_eq!(items.iter().map(|m| (m.label.as_str(), m.selected)).collect::<Vec<_>>(), [("English", true), ("French", false)]);
    rt.choose(lang, 1);
    rt.click(q);
    rt.key("Enter");
    assert_eq!(rt.take_navigation().map(|n| n.url).as_deref(), Some("https://example.com/search?q=volant+r&safe=on&lang=fr"));
    // The snapshot shows the typed value inside the field.
    let snap = rt.snapshot();
    let page = render_snapshot(&snap, &[], Env { width: 800.0, height: 600.0, dark: false }, &ApproxFonts, &NoImages);
    let svg = crate::svg::to_svg(&page);
    assert!(svg.contains(">volant r</text>") && svg.contains("French") && svg.contains(">✓</text>"), "{svg}");
    // Hit testing finds the field, mapped back to the runtime's node.
    let hit = page.items.iter().find_map(|it| match it {
        crate::Item::Text { x, y, text, .. } if text == "volant r" => Some((*x + 2.0, *y - 4.0)),
        _ => None,
    });
    let (hx, hy) = hit.unwrap();
    let node = page.hit(hx, hy).unwrap();
    let runtime_node = snap.map[node as usize];
    let s = rt.state.borrow();
    let el = if matches!(s.dom.nodes[runtime_node as usize].data, Data::Text(_)) { s.dom.parent(runtime_node) } else { runtime_node };
    assert_eq!(el, q);
}

#[test]
fn platform_apis() {
    let mut rt = page(
        r#"<body><div id="box" class="a b"></div><script>
          const out = []
          fetch('/data.json').then(r => r.json()).then(d => out.push('fetch ' + d.items.join('/')))
          const x = new XMLHttpRequest(); x.open('POST', '/echo'); x.onload = () => out.push('xhr ' + x.responseText); x.send('body')
          const u = new URL('https://user@volant.app:8443/p/a?x=1&y=two#h')
          u.searchParams.append('z', 'a b')
          out.push(u.host + ' ' + u.pathname + ' ' + u.search + ' ' + u.hash)
          localStorage.setItem('k', 1); out.push('storage ' + localStorage.getItem('k') + typeof localStorage.getItem('k'))
          const box = document.getElementById('box')
          box.classList.add('c'); box.classList.remove('a'); box.classList.toggle('b')
          out.push('class ' + box.className + ' ' + box.classList.contains('c'))
          out.push('b64 ' + btoa('Volant') + ' ' + atob(btoa('Volant')))
          out.push('media ' + matchMedia('(min-width: 600px)').matches + ' ' + matchMedia('(prefers-color-scheme: dark)').matches)
          out.push('computed ' + getComputedStyle(box).display + ' ' + innerWidth)
          new IntersectionObserver(entries => out.push('seen ' + entries[0].isIntersecting)).observe(box)
          const fd = new FormData(); fd.append('a', 1); out.push('form ' + [...fd.keys()].join())
          async function go() { const r = await fetch('/echo', { method: 'PUT', body: JSON.stringify({ n: 1 }) }); out.push('async ' + await r.text()) }
          go()
          setTimeout(() => console.log(out.join(' | ')), 40)
        </script></body>"#,
    );
    assert_eq!(
        console(&mut rt),
        "volant.app:8443 /p/a ?x=1&y=two&z=a+b #h | storage 1string | class c true | b64 Vm9sYW50 Volant | media true false | computed block 800 | form a | async PUT {\"n\":1} | fetch alpha/beta | xhr POST body | seen true"
    );
}

#[test]
fn broken_scripts_dont_stop_the_page() {
    let mut rt = page(
        r#"<body><p id="a"></p><p id="b"></p>
        <script>document.getElementById('a').textContent = 'first'; undefinedFunction()</script>
        <script>this is not javascript</script>
        <script>document.getElementById('b').textContent = 'third'</script>
        <script src="missing.js"></script>
        <script>while (true) {}</script>
        </body>"#,
    );
    assert_eq!(text_of(&rt, "a"), "first");
    assert_eq!(text_of(&rt, "b"), "third");
    let c = console(&mut rt);
    assert!(c.contains("ReferenceError") && c.contains("SyntaxError") && c.contains("couldn't load https://example.com/dir/missing.js") && c.contains("too long"), "{c}");
}

#[test]
fn inserted_scripts_run_and_fire_load() {
    let mut rt = page(
        r#"<body><p id="ext"></p><p id="note"></p><script>
          const s = document.createElement('script')
          s.src = 'app.js'
          s.onload = () => { document.getElementById('note').textContent = 'loaded ' + document.getElementById('ext').textContent }
          document.head.appendChild(s)
          const inline = document.createElement('script')
          inline.textContent = 'window.fromInline = 7'
          document.body.append(inline)
          setTimeout(() => console.log('inline', window.fromInline), 5)
        </script></body>"#,
    );
    assert_eq!(text_of(&rt, "note"), "loaded external ran");
    assert_eq!(console(&mut rt), "inline 7");
}

#[test]
fn module_scripts_and_import_maps() {
    let mut rt = page(
        r#"<body><p id="out"></p>
        <script type="importmap">{"imports": {"fmt": "https://cdn.example.com/lib/fmt.js", "m/": "./mod/"}}</script>
        <script type="module">
          import { twice } from 'm/util.js'
          import { fmt } from 'fmt'
          document.getElementById('out').textContent = fmt(twice(21))
          const lazy = await import('./mod/util.js')
          console.log('lazy', lazy.default, import.meta.url.startsWith('https://example.com/dir/page.html'))
        </script>
        <script>console.log('classic first')</script>
        <script nomodule>console.log('never')</script></body>"#,
    );
    assert_eq!(text_of(&rt, "out"), "[42|util]");
    assert_eq!(console(&mut rt), "classic first\nlazy util true");
}

#[test]
fn post_forms_cookies_and_request_headers() {
    let mut rt = page(
        "<form id=f method=post action=/login><input name=user value='amy lee'><input name=pass value='a&b'>\
         <button id=go name=via value=button>Sign in</button></form>\
         <form id=m method=post enctype=multipart/form-data action=/up><input name=note value=hi><button id=up>Up</button></form>\
         <script>
           document.cookie = 'theme=dark; path=/';
           document.cookie = 'gone=1';
           document.cookie = 'gone=; max-age=0';
           console.log(document.cookie);
           fetch('/headers', { method: 'POST', headers: { 'X-Token': 't1' }, body: new URLSearchParams({ a: '1' }) })
             .then(r => r.text().then(t => console.log(r.status, r.headers.get('x-answer'), r.headers.get('set-cookie'), t)));
           const x = new XMLHttpRequest(); x.open('GET', '/headers'); x.setRequestHeader('Accept', 'application/json');
           x.onload = () => console.log('xhr', x.responseText, x.getResponseHeader('X-Answer')); x.send();
         </script>",
    );
    rt.tick();
    let out = console(&mut rt);
    assert_eq!(out, "theme=dark\n200 42 null x-token=t1&content-type=application/x-www-form-urlencoded;charset=UTF-8\nxhr accept=application/json 42");
    let id = |rt: &Runtime, id: &str| {
        let s = rt.state.borrow();
        (0..s.dom.nodes.len() as NodeId).find(|&n| s.dom.attr(n, "id") == Some(id)).unwrap()
    };
    let go = id(&rt, "go");
    rt.click(go);
    let nav = rt.take_navigation().expect("the form submits");
    assert_eq!((nav.url.as_str(), nav.method.as_str()), ("https://example.com/login", "POST"));
    assert_eq!(nav.body.as_deref(), Some(&b"user=amy+lee&pass=a%26b&via=button"[..]));
    assert_eq!(nav.content_type.as_deref(), Some("application/x-www-form-urlencoded"));
    let up = id(&rt, "up");
    rt.click(up);
    let nav = rt.take_navigation().expect("the multipart form submits");
    let ty = nav.content_type.unwrap();
    let boundary = ty.strip_prefix("multipart/form-data; boundary=").unwrap();
    let body = String::from_utf8(nav.body.unwrap()).unwrap();
    assert_eq!(body, format!("--{boundary}\r\nContent-Disposition: form-data; name=\"note\"\r\n\r\nhi\r\n--{boundary}--\r\n"));
}

#[test]
fn hover_focus_target_and_caret_in_snapshots() {
    let mut rt = page(
        "<style>a:hover { color: red } .card:hover .hint { display: block } .hint { display: none } :target { outline: 0 }</style>\
         <p id=plain>plain <b id=bold>text</b></p><a id=link href='#sec'>go</a><div class=card id=card><span class=hint id=hint>hi</span></div>\
         <input id=f value=abc><h2 id=sec>Section</h2>\
         <script>let log = []; const c = document.getElementById('card');\
           c.addEventListener('mouseenter', () => log.push('enter')); c.addEventListener('mouseleave', () => log.push('leave'));\
           c.addEventListener('mouseover', e => log.push('over:' + e.target.id));</script>",
    );
    let id = |rt: &Runtime, id: &str| {
        let s = rt.state.borrow();
        (0..s.dom.nodes.len() as NodeId).find(|&n| s.dom.attr(n, "id") == Some(id)).unwrap()
    };
    let (plain, bold, link, card, hint) = (id(&rt, "plain"), id(&rt, "bold"), id(&rt, "link"), id(&rt, "card"), id(&rt, "hint"));
    // No :hover rule covers plain text: no new layout.
    assert!(!rt.hover(Some(plain)));
    assert!(!rt.hover(Some(bold)));
    assert!(rt.hover(Some(link)), "a:hover changes the link");
    assert!(rt.hover(Some(hint)), ".card:hover .hint changes");
    assert!(!rt.hover(Some(card)), "still inside the card");
    assert!(rt.hover(None));
    rt.interp.run("console.log(log.join())").unwrap();
    assert_eq!(console(&mut rt), "over:hint,enter,over:card,leave");
    rt.hover(Some(hint));
    let snap = rt.snapshot();
    let marked = |snap: &Snapshot, id: &str, mark: &str| (0..snap.dom.nodes.len() as NodeId).any(|n| snap.dom.attr(n, "id") == Some(id) && snap.dom.attr(n, mark).is_some());
    assert!(marked(&snap, "card", css::STATE_HOVER) && marked(&snap, "hint", css::STATE_HOVER) && !marked(&snap, "link", css::STATE_HOVER));
    // Focus puts the caret at the end of the field; arrows move it.
    let f = id(&rt, "f");
    rt.click(f);
    rt.key("ArrowLeft");
    let snap = rt.snapshot();
    let page = render_snapshot(&snap, &[], Env { width: 800.0, height: 600.0, dark: false }, &ApproxFonts, &NoImages);
    let svg = crate::svg::to_svg(&page);
    assert!(svg.contains(">ab</text>") && svg.contains(">c</text>"), "the caret splits the value: {svg}");
    // A same-page link scrolls to its target, which is :target.
    rt.click(link);
    assert!(rt.take_navigation().is_none(), "#links stay on the page");
    let snap = rt.snapshot();
    assert!(snap.url.ends_with("#sec"));
    let page = render_snapshot(&snap, &[], Env { width: 800.0, height: 600.0, dark: false }, &ApproxFonts, &NoImages);
    let y = anchor_y(&snap, &page, "sec").expect("the section is on the page");
    assert!(y > 40.0, "{y}");
}

#[test]
fn canvas_draws_pixels() {
    let mut rt = page(
        "<canvas id=c width=200 height=100></canvas><canvas id=empty></canvas>\
         <script>const c = document.getElementById('c'), g = c.getContext('2d');\
           g.fillStyle = 'red'; g.fillRect(0, 0, 10, 10);\
           g.clearRect(0, 0, 200, 100);\
           g.fillStyle = '#00f'; g.translate(50, 20); g.fillRect(0, 0, 10, 5);\
           g.beginPath(); g.arc(0, 0, 10, 0, Math.PI * 2); g.strokeStyle = 'rgba(0,0,0,0.5)'; g.lineWidth = 2; g.stroke();\
           g.setTransform(1, 0, 0, 1, 0, 0); g.font = 'bold 16px serif'; g.textAlign = 'center'; g.fillText('Hi', 100, 90);\
           console.log(g.measureText('Hi').width > 10, c.width, document.getElementById('empty').width, c.getContext('webgl'));</script>",
    );
    assert_eq!(console(&mut rt), "true 200 300 null");
    let snap = rt.snapshot();
    assert_eq!(snap.canvases.len(), 1, "only the canvas with a context");
    let canvas = snap.canvases.values().next().unwrap();
    assert_eq!((canvas.width, canvas.height), (200, 100));
    let px = |x: usize, y: usize| canvas.pixels[(y * 200 + x) * 4..(y * 200 + x) * 4 + 4].to_vec();
    // The red square was cleared; the blue one is where the transform put it.
    assert_eq!(px(5, 5), vec![0, 0, 0, 0]);
    assert_eq!(px(55, 22), vec![0, 0, 255, 255]);
    // The circle's stroke, half transparent black.
    assert!((px(60, 20)[3] as i32 - 128).abs() < 70, "{:?}", px(60, 20));
    // Laid out like a picture of that size.
    let page = render_snapshot(&snap, &[], Env { width: 800.0, height: 600.0, dark: false }, &ApproxFonts, &NoImages);
    let boxes: Vec<(f32, f32, String)> = page.items.iter().filter_map(|i| match i {
        crate::Item::Image { w, h, src, .. } => Some((*w, *h, src.clone())),
        _ => None,
    }).collect();
    assert_eq!(boxes.len(), 2);
    assert_eq!((boxes[0].0, boxes[0].1), (200.0, 100.0));
    assert!(snap.canvases.contains_key(&boxes[0].2));
    assert_eq!((boxes[1].0, boxes[1].1), (300.0, 150.0));
}

#[test]
fn assess_finds_pages_canard_cannot_show() {
    let check = |html: &str, errors: usize| {
        let mut rt = Runtime::new(html, "https://example.com/", Env { width: 800.0, height: 600.0, dark: false }, Rc::new(FakeHost));
        assess(&rt.snapshot(), errors)
    };
    let article = format!("<p>{}</p>", "Jet engines push air backwards. ".repeat(30));
    assert_eq!(check(&article, 0), None);
    assert!(check("<div id=root></div><script src=app.js></script>", 0).is_some());
    assert!(check("<frameset><frame src=a.html></frameset>", 0).is_some());
    assert!(check("<video src=a.mp4></video>", 0).is_some());
    assert!(check("<p>Loading</p><script></script>", 4).is_some());
    assert_eq!(check(&article, 4), None);
}

#[test]
fn same_origin_policy_and_cors() {
    let mut rt = page(
        "<script>
           const log = (k, p) => p.then(r => r.text().then(t => console.log(k, r.status, r.type, t, r.headers.get('x-secret'), r.headers.get('x-shown'))), e => console.log(k, 'refused'));
           log('open', fetch('https://api.other.com/open'));
           log('closed', fetch('https://api.other.com/closed'));
           log('creds', fetch('https://api.other.com/creds', { credentials: 'include' }));
           log('nocreds', fetch('https://api.other.com/creds'));
           log('put', fetch('https://api.other.com/put', { method: 'PUT', headers: { 'X-Token': '1' } }));
           log('del', fetch('https://api.other.com/open', { method: 'DELETE' }));
           log('opaque', fetch('https://api.other.com/closed', { mode: 'no-cors' }));
           log('same', fetch('https://api.other.com/open', { mode: 'same-origin' }));
           const x = new XMLHttpRequest(); x.open('GET', 'https://api.other.com/closed');
           x.onerror = () => console.log('xhr refused'); x.onload = () => console.log('xhr read', x.responseText); x.send();
         </script>",
    );
    rt.tick();
    let out = console(&mut rt);
    let line = |k: &str| out.lines().find(|l| l.starts_with(&format!("{k} "))).unwrap_or("").to_string();
    // Readable when allowed, with only the headers the server exposes; no cookies unless asked.
    assert_eq!(line("open"), "open 200 cors GET /open creds=false origin=https://example.com token=false null v");
    assert_eq!(line("closed"), "closed refused");
    assert_eq!(line("creds"), "creds 200 cors GET /creds creds=true origin=https://example.com token=false null null");
    assert_eq!(line("nocreds"), "nocreds 200 cors GET /creds creds=false origin=https://example.com token=false null null");
    // A PUT with a custom header asks first, and goes when the preflight allows it.
    assert_eq!(line("put"), "put 200 cors PUT /put creds=false origin=https://example.com token=true null null");
    assert_eq!(line("del"), "del refused");
    // no-cors: sent, but the page learns nothing.
    assert_eq!(line("opaque"), "opaque 0 opaque  null null");
    assert_eq!(line("same"), "same refused");
    assert_eq!(line("xhr"), "xhr refused");
    assert!(out.contains("Blocked by CORS"), "{out}");
}

#[test]
fn node_types_documents_and_dom_exceptions() {
    let mut rt = page(
        r#"<!DOCTYPE html><html><body><!--marker--><p id="p">a<!-- x -->b</p><script>
          const out = []
          const p = document.getElementById('p')
          out.push(document.doctype.name + ' ' + document.doctype.nodeType + ' ' + document.body.firstChild.nodeType + ' ' + document.body.firstChild.data)
          out.push(p.childNodes.length + ' ' + p.textContent + ' ' + p.innerHTML)
          const t = new Text('hello'); out.push(t.splitText(2).data + ' ' + t.data + ' ' + (t instanceof CharacterData))
          try { t.appendChild(document.createElement('b')) } catch (e) { out.push(e.name + ' ' + e.code + ' ' + (e instanceof DOMException)) }
          try { document.appendChild(document.createElement('b')) } catch (e) { out.push(e.name) }
          try { p.classList.add('') } catch (e) { out.push(e.name + ' ' + e.code) }
          const d = document.implementation.createHTMLDocument('T')
          const q = d.createElement('i'); d.body.appendChild(q)
          out.push(d.title + ' ' + (q.ownerDocument === d) + ' ' + (d.body !== document.body) + ' ' + d.documentElement.nodeName)
          document.body.appendChild(q); out.push(String(q.ownerDocument === document))
          const x = new DOMParser().parseFromString('<p class=z>hi</p>', 'text/html')
          out.push(x.querySelector('.z').textContent + ' ' + (x.body.parentNode === x.documentElement))
          out.push(String(Object.getPrototypeOf(TypeError) === Error))
          console.log(out.join(' | '))
        </script></body></html>"#,
    );
    assert_eq!(
        console(&mut rt),
        "html 10 8 marker | 3 ab a<!-- x -->b | llo he true | HierarchyRequestError 3 true | HierarchyRequestError | SyntaxError 12 | T true true HTML | true | hi true | true"
    );
}

#[test]
fn style_sheets_scope_and_unbound_listeners() {
    let html = r#"<html><head><style id=s>p { color: red } @media (min-width: 1px) { .a { margin: 0 } }</style></head><body><p id=p>x</p><ul id=u><li>1</li><li class=k>2</li></ul><a id=a href="/x">l</a><script>
        const sh = document.getElementById('s').sheet;
        const kinds = [...sh.cssRules].map(r => r.constructor.name).join();
        sh.insertRule('#p { color: rgb(0, 128, 0) }', sh.cssRules.length);
        const u = document.getElementById('u');
        const on = document.addEventListener; let hit = 0; on('ping', () => hit++); window.dispatchEvent(new Event('ping'));
        let seen; document.body.addEventListener('click', () => { seen = window.event && window.event.type }); document.body.click();
        console.log(document.styleSheets.length, sh === document.styleSheets[0], kinds, getComputedStyle(document.getElementById('p')).color,
            u.querySelectorAll(':scope > li').length, u.querySelectorAll(':scope > :not(.k)').length, document.querySelectorAll(':scope > body').length,
            hit, seen, String(document.getElementById('a')), document.body.hasAttributes());
    </script></body></html>"#;
    let mut rt = page(html);
    assert_eq!(console(&mut rt), "1 true CSSStyleRule,CSSMediaRule rgb(0, 128, 0) 2 1 1 1 click https://example.com/x false");
}

#[test]
fn live_ranges_and_mutation_observers() {
    let mut rt = page(r#"<div id=a>hello <b>bold</b> world</div><p id=p>x</p><script>
        const a = document.getElementById('a'), t = a.firstChild
        const r = document.createRange(); r.setStart(t, 2); r.setEnd(a.lastChild, 3)
        console.log(r.toString(), r.commonAncestorContainer.id)
        t.insertData(0, 'XX'); console.log(r.startOffset)
        const all = document.createRange(); all.selectNodeContents(a)
        a.insertBefore(document.createElement('i'), a.firstChild); console.log(all.endOffset)
        console.log(r.extractContents().textContent, a.innerHTML, r.collapsed)
        const mo = new MutationObserver(rs => console.log(rs.map(x => x.type + ':' + x.addedNodes.length + '/' + x.removedNodes.length + ':' + x.oldValue).join(' ')))
        const p = document.getElementById('p')
        mo.observe(document.body, { subtree: true, childList: true, attributes: true, attributeOldValue: true, characterData: true, characterDataOldValue: true })
        p.setAttribute('class', 'k'); p.firstChild.data = 'y'; p.innerHTML = '<i>1</i><i>2</i>'
        const s = document.createTextNode('abcdef'); p.appendChild(s)
        const r3 = document.createRange(); r3.setStart(s, 4); r3.setEnd(s, 5); s.splitText(2)
        console.log(r3.startContainer.data, r3.startOffset, r3.toString())
    </script>"#);
    assert_eq!(
        console(&mut rt),
        "llo bold wo a\n4\n4\nllo bold wo <i></i>XXherld true\ncdef 2 e\nattributes:0/0:null characterData:0/0:x childList:2/1:null childList:1/0:null childList:1/0:null characterData:0/0:abcdef"
    );
}

#[test]
fn frames_run_scripts_in_their_own_realm() {
    let mut rt = page(r#"<body><script>
        var where = 'page'
        const f = document.createElement('iframe')
        f.srcdoc = '<title>t</title><body onload="loaded = document.title"><p id=q>frame</p><script>var where = "frame"; function hi() { return where + " " + document.getElementById("q").textContent + " " + (document.defaultView === window) }<\/script>'
        f.onload = () => {
            const w = f.contentWindow
            console.log(where, w.where, w.hi(), w.loaded, w.eval('where'), f.contentDocument.head.childNodes.length)
            const cb = w.eval('(() => { window.parent.count++ })')
            window.count = 0
            document.body.addEventListener('x', cb)
            document.body.dispatchEvent(new Event('x'))
            f.remove()
            document.body.dispatchEvent(new Event('x'))
            console.log(count)
        }
        document.body.appendChild(f)
    </script>"#);
    rt.tick();
    assert_eq!(console(&mut rt), "page frame frame frame true t frame 1\n1");
}

#[test]
fn svg_geometry_for_scripts() {
    let rt = page(
        r#"<body><svg width="100" height="100"><g id="g"><rect x="10" y="20" width="30" height="40"/><circle cx="80" cy="80" r="10"/></g><path id="p" d="M0 0H30V40"/></svg><p id="out"></p>
        <script>
          const b = document.getElementById('g').getBBox()
          const len = document.getElementById('p').getTotalLength()
          document.getElementById('out').textContent = [b.x, b.y, b.width, b.height, len].join(' ')
        </script>"#,
    );
    assert_eq!(text_of(&rt, "out"), "10 20 80 70 70");
}

#[test]
fn workers_run_in_a_scope_of_their_own() {
    let rt = page(
        r#"<p id="out"></p><p id="blob"></p><script>
          const w = new Worker('worker.js')
          w.onmessage = e => { document.getElementById('out').textContent = e.data }
          w.postMessage(21)
          const b = new Worker(URL.createObjectURL(new Blob(['onmessage = e => { throw new Error("no") }'])))
          b.onerror = e => { document.getElementById('blob').textContent = e.message; e.preventDefault() }
          b.postMessage(1)
        </script>"#,
    );
    assert_eq!(text_of(&rt, "out"), "object|undefined|42");
    assert_eq!(text_of(&rt, "blob"), "Uncaught Error: no");
}

#[test]
fn tables_ready_state_and_timing() {
    let rt = page(
        r#"<table id="t"><tbody><tr><td>a</td></tr></tbody></table><p id="out"></p><script>
          const t = document.getElementById('t'), r = []
          const rows = t.rows
          t.insertRow().insertCell().textContent = 'b'
          r.push(rows.length, rows === t.rows, t.rows[1].cells[0].cellIndex, t.createTHead().nextSibling === t.tBodies[0], document.readyState)
          document.addEventListener('DOMContentLoaded', () => r.push(document.readyState))
          performance.mark('m')
          r.push(performance.getEntriesByName('m')[0].entryType, performance.getEntriesByType('navigation').length)
          addEventListener('load', () => { r.push(document.readyState); document.getElementById('out').textContent = r.join(' ') })
        </script>"#,
    );
    assert_eq!(text_of(&rt, "out"), "2 true 0 true loading mark 1 interactive complete");
}

#[test]
fn style_sheet_rules_and_list_parts() {
    let rt = page(
        r#"<style id="s">/* c */ a { color: red } b[x="}{;"] { content: '}' } @media (min-width: 1px) { c { x: 1 } d { y: 2 } } e { f: g</style><p id="out"></p><script>
          const st = document.getElementById('s'), sh = st.sheet, r = []
          r.push([...sh.cssRules].map(x => x.type).join(''), sh.cssRules[1].selectorText, sh.cssRules[2].cssRules.length)
          st.textContent = 'a{color:red}'
          const first = sh.cssRules[0]
          st.appendChild(document.createTextNode('b{c:d}'))
          r.push(sh.cssRules.length, sh.cssRules[0] === first)
          const lf = new Intl.ListFormat('en', { style: 'long', type: 'conjunction' })
          r.push(lf.formatToParts(['x', 'y', 'z']).map(p => p.type[0] + p.value).join('|'), lf.format(['x', 'y']))
          document.getElementById('out').textContent = r.join(' ')
        </script>"#,
    );
    assert_eq!(text_of(&rt, "out"), "1141 b[x=\"}{;\"] 2 2 true ex|l, |ey|l, and |ez x and y");
}

#[test]
fn data_url_scripts_run() {
    let rt = page(
        r#"<p id="out"></p><script src="data:text/javascript,window.a%20%3D%201"></script><script src="data:text/javascript;base64,d2luZG93LmIgPSAy"></script><script>
          fetch('data:text/plain,hi').then(r => r.text()).then(t => { document.getElementById('out').textContent = [window.a, window.b, t].join(' ') })
        </script>"#,
    );
    assert_eq!(text_of(&rt, "out"), "1 2 hi");
}

#[test]
fn markup_made_scripts_stay_inert() {
    // innerHTML's and DOMParser's scripts never run, even once inserted (React
    // makes its <script> elements that way); createContextualFragment's do.
    let mut rt = page(r#"<body><div id=d></div><script>
        const d = document.getElementById('d')
        d.innerHTML = '<script>window.a = 1<\/script>'
        document.body.appendChild(d.firstChild)
        const t = document.createElement('div'); t.innerHTML = '<script><\/script>'
        const s2 = t.removeChild(t.firstChild); s2.textContent = 'window.b = 2'; document.body.appendChild(s2)
        const s3 = document.createElement('script'); s3.textContent = 'window.c = 3'; document.body.appendChild(s3)
        d.insertAdjacentHTML('beforeend', '<script>window.e = 5<\/script>')
        document.body.appendChild(document.createRange().createContextualFragment('<script>window.f = 6<\/script>'))
        const doc = new DOMParser().parseFromString('<script>window.g = 7<\/script>', 'text/html')
        document.body.appendChild(document.adoptNode(doc.querySelector('script')))
        setTimeout(() => console.log([window.a, window.b, window.c, window.e, window.f, window.g].join()))
    </script>"#);
    rt.tick();
    assert_eq!(console(&mut rt), ",,3,,6,");
}

#[test]
fn web_crypto_digests_and_randomness() {
    let mut rt = page(r#"<body><script>
        const hex = b => [...new Uint8Array(b)].map(x => x.toString(16).padStart(2, '0')).join('').slice(0, 8)
        const out = [crypto instanceof Crypto, String(crypto.subtle), crypto.getRandomValues(new Uint32Array(64)).some(x => x > 0xffff),
            /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(crypto.randomUUID())]
        try { crypto.getRandomValues(new Float32Array(1)) } catch (e) { out.push(e.name) }
        Promise.all(['SHA-1', 'SHA-256', 'sha-384', { name: 'SHA-512' }].map(a => crypto.subtle.digest(a, new TextEncoder().encode('abc')).then(hex)))
            .then(h => crypto.subtle.digest('MD5', new Uint8Array(0)).catch(e => console.log(out.concat(h, e.name).join())))
    </script>"#);
    rt.tick();
    assert_eq!(console(&mut rt), "true,[object SubtleCrypto],true,true,TypeMismatchError,a9993e36,ba7816bf,cb00753f,ddaf35a1,NotSupportedError");
}

#[test]
fn event_flags_passive_listeners_and_signals() {
    let mut rt = page(r#"<body><div id=d></div><script>
        const d = document.getElementById('d'), out = []
        const e = new Event('x', { cancelable: true })
        out.push(e.returnValue, e.cancelBubble, Event.AT_TARGET, e.BUBBLING_PHASE)
        d.addEventListener('x', ev => { ev.returnValue = false; out.push(ev.eventPhase) })
        out.push(d.dispatchEvent(e), e.returnValue, e.eventPhase, e.currentTarget)
        e.stopPropagation(); out.push(e.cancelBubble); e.initEvent('x', true, true); out.push(e.cancelBubble, e.defaultPrevented)
        document.body.addEventListener('wheel', ev => ev.preventDefault())
        d.addEventListener('wheel', ev => ev.preventDefault(), { passive: true })
        out.push(d.dispatchEvent(new Event('wheel', { cancelable: true, bubbles: true })))
        const ac = new AbortController(); let n = 0
        d.addEventListener('y', () => n++, { signal: ac.signal })
        d.dispatchEvent(new Event('y')); ac.abort(); d.dispatchEvent(new Event('y'))
        const t = new EventTarget(), ac2 = new AbortController()
        t.addEventListener('y', () => n++, { signal: ac2.signal }); t.addEventListener('y', () => n += 10, { once: true })
        t.dispatchEvent(new Event('y')); ac2.abort(); t.dispatchEvent(new Event('y'))
        out.push(n)
        try { d.dispatchEvent(null) } catch (x) { out.push(x.name) }
        try { d.dispatchEvent(document.createEvent('Event')) } catch (x) { out.push(x.name) }
        out.push(window instanceof Window, window instanceof EventTarget, window.constructor.name)
        console.log(out.join())
    </script>"#);
    rt.tick();
    assert_eq!(console(&mut rt), "true,false,2,3,2,false,false,0,,true,false,false,true,12,TypeError,InvalidStateError,true,true,Window");
}

#[test]
fn checkboxes_change_before_click_listeners() {
    let mut rt = page(r#"<body><input type=checkbox id=c><input type=radio name=r id=r1 checked><input type=radio name=r id=r2><script>
        const c = document.getElementById('c'), r1 = document.getElementById('r1'), r2 = document.getElementById('r2'), out = []
        c.onclick = () => out.push('in:' + c.checked)
        c.onchange = () => out.push('change')
        c.click(); out.push(c.checked)
        c.addEventListener('click', ev => ev.preventDefault(), { once: true })
        c.click(); out.push(c.checked)
        c.dispatchEvent(new MouseEvent('click', { bubbles: true })); out.push(c.checked)
        c.dispatchEvent(new Event('click', { bubbles: true })); out.push(c.checked)
        r2.addEventListener('click', ev => { out.push(r1.checked + '/' + r2.checked); ev.preventDefault() })
        r2.click(); out.push(r1.checked + '/' + r2.checked)
        c.disabled = true; c.click(); out.push(c.checked)
        console.log(out.join())
    </script>"#);
    rt.tick();
    assert_eq!(console(&mut rt), "in:true,change,true,in:false,true,in:false,change,false,in:false,false,false/true,true/false,false");
}

#[test]
fn reflected_numbers_follow_html_rules() {
    let mut rt = page(r#"<body><script>
        const out = [], img = document.createElement('img'), cv = document.createElement('canvas'), fr = document.createElement('iframe')
        img.width = 2147483648; out.push(img.getAttribute('width'))
        cv.setAttribute('width', '\v7'); out.push(cv.width); cv.setAttribute('width', ' 12px'); out.push(cv.width)
        fr.setAttribute('width', '50%'); out.push(fr.width, typeof fr.height)
        const td = document.createElement('td'); td.setAttribute('colspan', '2147483648'); out.push(td.colSpan)
        const p = document.createElement('progress'); out.push(p.max); p.max = -1; out.push(p.max); p.max = 3; out.push(p.max)
        const m = document.createElement('meter'); m.setAttribute('min', '5'); m.setAttribute('value', '9'); out.push(m.max, m.value, m.low, m.high, m.optimum)
        const l = document.createElement('link'); l.setAttribute('as', 'SCRIPT'); out.push(l.as); l.crossOrigin = 'x'; l.crossOrigin = undefined; out.push(l.getAttribute('crossorigin'))
        const o = document.createElement('option'); o.text = 'hi'; out.push(o.label); o.label = ''; out.push(JSON.stringify(o.getAttribute('label')))
        const s = document.createElement('script'); s.setAttribute('nonce', 'a'); s.nonce = 'b'; out.push(s.nonce, s.getAttribute('nonce'))
        console.log(out.join())
    </script>"#);
    rt.tick();
    assert_eq!(console(&mut rt), "0,300,12,50%,string,1000,1,1,3,5,5,5,5,5,script,,hi,\"\",b,a");
}

#[test]
fn selector_lists_inside_is_where_not_and_lang() {
    let mut rt = page(r#"<html lang=en-GB><head><style>
        :where(#a, #b) { color: red } p { color: blue }
        :is(#a, .x) { width: 5px } .x { width: 7px }
        section :is(h1, h2) + p { height: 3px }
    </style></head><body><section><h2>t</h2><p id=a class=x>a</p><p id=b lang=fr>b</p></section><script>
        const q = s => document.querySelectorAll(s).length, cs = id => getComputedStyle(document.getElementById(id))
        console.log([q(':is(h1, h2, #b)'), q('p:not(#a, [lang])'), q('p:not(section > p)'), q(':is(section h2) + p'), q(':lang(en)'), q('p:lang(fr)'),
            q(':where(.nope, #a)'), cs('a').color, cs('a').width, cs('a').height, cs('b').height !== '3px'].join())
    </script></body></html>"#);
    rt.tick();
    assert_eq!(console(&mut rt), "2,0,0,1,8,1,1,rgb(0, 0, 255),5px,3px,true");
}

#[test]
fn form_controls_keep_their_state_apart_from_their_markup() {
    let mut rt = page(r#"<body><form id=f><input id=t value=start><input type=checkbox id=c checked><textarea id=ta>orig</textarea>
        <select id=s><option>a<option value=bee>b<option>c</select><input type=radio name=r id=r1 checked><input type=radio name=r id=r2></form><script>
        const $ = id => document.getElementById(id), out = []
        new MutationObserver(r => out.push('mut:' + r.length)).observe(document.body, { attributes: true, subtree: true, childList: true, characterData: true })
        const t = $('t'), c = $('c'), ta = $('ta'), s = $('s')
        t.value = 'typed'; out.push(t.value, t.getAttribute('value'), t.defaultValue, document.querySelectorAll('[value=typed]').length)
        c.checked = false; out.push(c.checked, c.hasAttribute('checked'), c.defaultChecked, document.querySelectorAll(':checked').length)
        ta.value = 'new'; out.push(ta.value, ta.textContent, ta.defaultValue)
        s.value = 'bee'; out.push(s.selectedIndex, s.options[1].selected, s.options[1].hasAttribute('selected'), s.options[0].selected)
        $('r2').checked = true; out.push($('r1').checked)
        t.defaultValue = 'dflt'; out.push(t.value, t.cloneNode().value)
        $('f').addEventListener('reset', () => out.push('reset'))
        setTimeout(() => {
            $('f').reset(); out.push(t.value, c.checked, ta.value, s.value, $('r1').checked)
            const x = document.createElement('input'); x.type = 'checkbox'; out.push(x.value)
            console.log(out.join('|'))
        })
    </script>"#);
    rt.tick();
    assert_eq!(console(&mut rt), "typed|start|start|0|false|true|true|2|new|orig|orig|1|true|false|false|false|typed|typed|mut:1|reset|dflt|true|orig|a|true|on");
}

#[test]
fn nesting_layers_supports_container_queries_and_viewport_units() {
    let mut rt = page(r#"<style>
@layer base, theme;
@layer theme { .l { color: rgb(0, 0, 255) } }
@layer base { .l { color: rgb(255, 0, 0); padding-left: 3px } }
.l2 { color: rgb(0, 128, 0) }
@layer base { .l2 { color: rgb(255, 0, 0) !important } }
@layer theme { .l2 { color: rgb(0, 0, 255) !important } }
.card { margin-top: 1px;
  .title { margin-top: 2px; }
  &.big { margin-left: 7px }
  > p { margin-top: 3px }
  @media (min-width: 100px) { padding-top: 4px }
  margin-bottom: 9px;
  .x & { margin-right: 5px }
}
.a, .b { & + & { margin-top: 6px } }
@supports (display: grid) { .s1 { margin-top: 1px } }
@supports not (display: grid) { .s1 { margin-top: 2px } }
@supports (backdrop-filter: blur(2px)) or (-webkit-touch-callout: none) { .s2 { margin-top: 2px } }
@supports selector(:is(a)) and (gap: 1px) { .s3 { margin-top: 3px } }
@container (width > 100px) { .c { margin-top: 4px } }
@container card (min-width: 99999px) { .c { margin-left: 4px } }
@media (400px <= width <= 5000px) { .m { margin-top: 2px } }
.v { width: 50vw; height: 10vh; margin-top: clamp(1px, 1vw, 100px) }
</style>
<div class=l id=l1>x</div><div class=l2 id=l2>x</div>
<div class="card big" id=card><div class=title id=title>t</div><p id=p>p</p></div>
<div class=x><div class=card id=card2></div></div>
<div class=a id=a1></div><div class=b id=b1></div>
<div class=s1 id=s1></div><div class=s2 id=s2></div><div class=s3 id=s3></div><div class=c id=c></div><div class=m id=m></div><div class=v id=v></div>
<script>
const cs = id => getComputedStyle(document.getElementById(id))
console.log([cs('l1').color, cs('l1').paddingLeft, cs('l2').color, cs('card').marginTop, cs('title').marginTop, cs('card').marginLeft, cs('p').marginTop, cs('card').paddingTop, cs('card').marginBottom, cs('card2').marginRight, cs('card').marginRight, cs('b1').marginTop, cs('a1').marginTop,
 cs('s1').marginTop, cs('s2').marginTop, cs('s3').marginTop, cs('c').marginTop, cs('c').marginLeft, cs('m').marginTop, cs('v').width, cs('v').height, cs('v').marginTop,
 CSS.supports('display', 'grid'), CSS.supports('display: flex'), CSS.supports('(display: grid) and (not (display: inline-grid))'), CSS.supports('backdrop-filter', 'blur(1px)'), CSS.supports('--x', '1'), CSS.supports('selector(:has(a))'), CSS.supports('selector(a:hover)')].join('|'))
</script>"#);
    rt.tick();
    assert_eq!(
        console(&mut rt),
        "rgb(0, 0, 255)|3px|rgb(255, 0, 0)|1px|2px|7px|3px|4px|9px|5px|0px|6px|0px|1px|0px|3px|4px|0px|2px|400px|60px|8px|true|true|false|false|true|false|true"
    );
}

#[test]
fn sheets_apply_in_document_order_and_only_while_in_it() {
    let mut rt = page(r#"<div id=t>x</div><script>
        const out = [], add = (text, before) => { const e = document.createElement('style'); e.textContent = text; document.head.insertBefore(e, before || null); return e }
        const a = add('#t { color: rgb(0, 128, 0) }')
        const b = add('#t { color: rgb(255, 0, 0) }', a)
        out.push(getComputedStyle(t).color)
        a.remove(); out.push(getComputedStyle(t).color)
        b.remove(); out.push(getComputedStyle(t).color)
        console.log(out.join('|'))
    </script>"#);
    rt.tick();
    assert_eq!(console(&mut rt), "rgb(0, 128, 0)|rgb(255, 0, 0)|rgb(0, 0, 0)");
}

#[test]
fn grid_tracks_placement_and_alignment() {
    let mut rt = page(r#"<style>
body { margin: 0; font: 16px/20px sans-serif }
.g { display: grid; width: 600px }
.g > div { background: #eee }
#a { grid-template-columns: auto 1fr; } #a .side { width: 120px }
#b { grid-template-columns: repeat(3, 100px); grid-template-rows: 50px 30px; gap: 10px }
#b .x { grid-row: 1 / 3; grid-column: 2 }
#c { grid-template-areas: "h h" "s m"; grid-template-columns: 200px 1fr; grid-template-rows: 40px auto }
#c .h { grid-area: h } #c .s { grid-area: s } #c .m { grid-area: m }
#d { grid-template-columns: repeat(auto-fill, 150px); }
#e { grid-template-columns: 1fr 1fr; place-items: center; grid-auto-rows: 100px }
#e div { width: 50px; height: 20px }
#f { grid-auto-flow: column; grid-template-rows: repeat(2, 30px) }
#h { grid: auto-flow 25px / 1fr 2fr }
#i { grid-template-columns: repeat(auto-fit, minmax(100px, 1fr)) }
#j { grid-template-columns: 1fr 1fr 1fr; grid-auto-rows: 1fr } #j .tall { height: 60px }
</style>
<div class=g id=a><div class=side>s</div><div>main</div></div>
<div class=g id=b><div>1</div><div class=x>x</div><div>3</div><div>4</div><div>5</div></div>
<div class=g id=c><div class=m>m</div><div class=h>h</div><div class=s>s</div></div>
<div class=g id=d><div>1</div><div>2</div><div>3</div><div>4</div><div>5</div></div>
<div class=g id=e><div>c</div><div>c</div></div>
<div class=g id=f><div>1</div><div>2</div><div>3</div></div>
<div class=g id=h><div>1</div><div>2</div><div>3</div></div>
<div class=g id=i><div>1</div><div>2</div></div>
<div class=g id=j><div class=tall>1</div><div>2</div><div>3</div><div>4</div></div>
<script>
const out = []
for (const g of document.querySelectorAll('.g')) {
  const o = g.getBoundingClientRect()
  out.push(g.id + ': ' + [...g.children].map(c => { const r = c.getBoundingClientRect(); return [r.left - o.left, r.top - o.top, r.width, r.height].map(Math.round).join(',') }).join(' | '))
}
console.log(out.join('\n'))
</script>"#);
    rt.tick();
    assert_eq!(
        console(&mut rt),
        "a: 0,0,120,20 | 120,0,480,20
b: 0,0,100,50 | 110,0,100,90 | 220,0,100,50 | 0,60,100,30 | 220,60,100,30
c: 200,40,400,20 | 0,0,600,40 | 0,40,200,20
d: 0,0,150,20 | 150,0,150,20 | 300,0,150,20 | 450,0,150,20 | 0,20,150,20
e: 125,40,50,20 | 425,40,50,20
f: 0,0,300,30 | 0,30,300,30 | 300,0,300,30
h: 0,0,200,25 | 200,0,400,25 | 0,25,200,25
i: 0,0,300,20 | 300,0,300,20
j: 0,0,200,60 | 200,0,200,60 | 400,0,200,60 | 0,60,200,60"
    );
}

#[test]
fn generated_boxes_and_vertical_insets() {
    // Empty generated content still makes its box: a block, an inline-block, an
    // absolutely positioned overlay and a clearfix. Vertical inset percentages are of
    // the containing block's height (waiting for it when it isn't fixed), `bottom`
    // works against the viewport, and `height: stretch` fills the containing block.
    let mut rt = page(r#"<style>body{margin:0}
.b::before{content:"";display:block;height:30px}
.i::before{content:"";display:inline-block;width:20px;height:20px;vertical-align:top}
.o{position:relative;height:40px}.o::before{content:"";position:absolute;inset:5px}
.f::after{content:"";display:table;clear:both}
.r{position:relative;width:200px}.a{position:absolute;width:10px;height:10px}
.s{height:stretch;margin:5px}
</style>
<div class=b id=b></div><div class=i id=i></div><div class=o></div>
<div class=f id=f><div style="float:left;height:10px;width:10px"></div></div>
<div class=r style="height:100px"><div class=a id=a1 style="top:50%"></div><div class=a id=a2 style="bottom:10%"></div></div>
<div class=r id=r2><div style="height:80px"></div><div class=a id=a3 style="top:calc(50% - 5px)"></div><div class=a id=a4 style="bottom:25%"></div></div>
<div class=a id=a6 style="bottom:0"></div>
<div style="height:60px"><div class=s id=s></div></div>
<script>
const h = id => document.getElementById(id).getBoundingClientRect().height
const t = id => document.getElementById(id).getBoundingClientRect().top - (id == 'a3' || id == 'a4' ? document.getElementById('r2').getBoundingClientRect().top : 0)
console.log([h('b'), h('i'), h('f'), t('a1'), t('a2'), t('a3'), t('a4'), t('a6'), h('s')].join(','))
</script>"#);
    rt.tick();
    assert_eq!(console(&mut rt), "30,20,10,150,180,35,50,590,50");
}

#[test]
fn transition_events() {
    // A change to a property an element transitions: run, start (after the delay) and end
    // (after the duration), with the property and elapsed time; one cut short is cancelled.
    let mut rt = page(r#"<style>#a{transition:opacity 2ms linear 1ms}#a.on{opacity:.5}
#b{transition:margin 5s}#b.on{margin-left:9px}#b.off{margin-left:3px}</style>
<div id=a></div><div id=b></div>
<script>
const log = []
for (const ty of ['transitionrun', 'transitionstart', 'transitionend', 'transitioncancel'])
  for (const id of ['a', 'b'])
    document.getElementById(id).addEventListener(ty, e => log.push(id + ' ' + e.type + ' ' + e.propertyName + ' ' + e.elapsedTime + ' ' + (e instanceof TransitionEvent)))
setTimeout(() => { a.className = 'on'; b.className = 'on' }, 1)
setTimeout(() => { b.className = 'off' }, 1500)
setTimeout(() => console.log(log.join(', ')), 1600)
</script>"#);
    for _ in 0..4 {
        rt.tick();
        std::thread::sleep(std::time::Duration::from_millis(700));
    }
    rt.tick();
    assert_eq!(
        console(&mut rt),
        "a transitionrun opacity 0 true, b transitionrun margin-left 0 true, b transitionstart margin-left 0 true, a transitionstart opacity 0 true, a transitionend opacity 0.002 true, \
b transitioncancel margin-left 0 true, b transitionrun margin-left 0 true, b transitionstart margin-left 0 true"
    );
}

#[test]
fn css_animations_settle_and_fire_events() {
    // @keyframes: a finished animation that fills forwards holds its last frame, a paused
    // one its first, a running infinite one leaves the element as it is; !important wins.
    // Events: start, iteration and end with elapsed times; removing one cancels it.
    let mut rt = page(r#"<style>@keyframes in{from{opacity:0}to{opacity:1}}@keyframes Wide{0%,50%{margin-left:10px}100%{margin-left:40px}}
@-webkit-keyframes spin{to{transform:rotate(360deg)}}
#a{opacity:0;animation:in 2ms forwards}#b{animation:Wide 1ms 2 alternate both}#c{animation:spin 1s infinite}
#d{opacity:.3;animation:in 1s paused}#e{opacity:0;animation:nope 1ms forwards}#f{opacity:0!important;animation:in 1ms forwards}
#g{animation:in 5s}#g.off{animation:none}</style>
<div id=a></div><div id=b></div><div id=c></div><div id=d></div><div id=e></div><div id=f></div><div id=g></div>
<script>
const log = []
for (const ty of ['animationstart', 'animationiteration', 'animationend', 'animationcancel'])
  document.addEventListener(ty, e => log.push(e.target.id + ' ' + e.type + ' ' + e.animationName + ' ' + e.elapsedTime + ' ' + (e instanceof AnimationEvent)))
setTimeout(() => { g.className = 'off' }, 200)
setTimeout(() => {
  const cs = (id, p) => getComputedStyle(document.getElementById(id))[p]
  console.log([cs('a', 'opacity'), cs('b', 'marginLeft'), cs('c', 'transform'), cs('d', 'opacity'), cs('e', 'opacity'), cs('f', 'opacity'),
    cs('b', 'animationName'), cs('b', 'animationIterationCount'), cs('c', 'animationIterationCount'), cs('a', 'animationFillMode')].join(' '))
  console.log(log.filter(l => !l.startsWith('c ')).sort().join(', '))
}, 400)
</script>"#);
    for _ in 0..2 {
        rt.tick();
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    rt.tick();
    assert_eq!(
        console(&mut rt),
        "1 10px none 0 0 0 Wide 2 infinite forwards\n\
a animationend in 0.002 true, a animationstart in 0 true, b animationend Wide 0.002 true, b animationiteration Wide 0.001 true, b animationstart Wide 0 true, \
f animationend in 0.001 true, f animationstart in 0 true, g animationcancel in 0 true, g animationstart in 0 true"
    );
}

#[test]
fn web_animations() {
    // element.animate(): play states, timing, keyframes, events and promises,
    // getAnimations, errors, commitStyles.
    let mut rt = page(r#"<div id=a></div><div id=b></div><script>
const log = []
const an = a.animate([{opacity: 0}, {opacity: 1}], {duration: 5, fill: 'forwards', id: 'x'})
log.push(an instanceof Animation, an.playState, an.id, an.effect.getTiming().duration, an.effect.getKeyframes().map(f => f.computedOffset + ':' + f.opacity).join())
an.onfinish = e => log.push('onfinish ' + (e instanceof AnimationPlaybackEvent) + ' ' + e.currentTime)
an.finished.then(x => log.push('finished ' + (x === an) + ' ' + an.playState + ' ' + document.getAnimations().length + ' ' + a.getAnimations().length))
const bn = b.animate({transform: ['none', 'scale(2)', 'none']}, 50)
bn.pause(); log.push(bn.playState)
bn.finished.catch(e => log.push('rejected ' + e.name))
bn.cancel(); log.push(bn.playState)
const c = b.animate({opacity: [1, 0]}, {duration: 1000, iterations: Infinity})
try { c.finish() } catch (e) { log.push(e.name) }
try { b.animate([{opacity: 1}], -5) } catch (e) { log.push(e.name) }
try { b.animate([{offset: .8}, {offset: .2}], 10) } catch (e) { log.push(e.name) }
log.push(new KeyframeEffect(b, [{opacity: 0}, {opacity: .5, offset: .3}, {}, {opacity: 1}]).getKeyframes().map(f => f.computedOffset).join())
const d = b.animate([{color: 'red'}, {color: 'blue'}], {duration: 20, fill: 'both'})
d.finish(); d.commitStyles(); log.push(b.style.color + ' ' + d.playState)
setTimeout(() => console.log(log.join(' | ')), 100)
</script>"#);
    std::thread::sleep(std::time::Duration::from_millis(150));
    rt.tick();
    assert_eq!(
        console(&mut rt),
        "true | running | x | 5 | 0:0,1:1 | paused | idle | InvalidStateError | TypeError | TypeError | 0,0.3,0.6499999999999999,1 | blue finished | rejected AbortError | finished true finished 3 1 | onfinish true 5"
    );
}

#[test]
fn rotate_scale_and_skew_transforms() {
    // Geometry through the matrix (bounding boxes), about the transform origin; the
    // `rotate` and `scale` properties; children carried round; the computed matrix.
    let mut rt = page(r#"<style>body{margin:0}.b{width:100px;height:50px;margin:40px}</style>
<div class=b id=r style="transform:rotate(90deg)"></div>
<div class=b id=s style="transform:scale(.5);transform-origin:0 0"></div>
<div class=b id=k style="transform:translate(10px,5px) rotate(180deg)"></div>
<div style="position:relative;transform:rotate(90deg);width:100px;height:100px"><div id=a style="position:absolute;width:20px;height:20px"></div></div>
<div class=b id=p style="rotate:90deg;scale:2"></div>
<script>
const g = id => { const b = document.getElementById(id).getBoundingClientRect(); return [b.left, b.top, b.width, b.height].map(Math.round).join(' ') }
console.log(['r', 's', 'k', 'a', 'p'].map(g).join(','), getComputedStyle(document.getElementById('r')).transform)
</script>"#);
    rt.tick();
    assert_eq!(console(&mut rt), "65 15 50 100,40 130 50 25,50 225 100 50,80 310 20 20,40 375 100 200 matrix(0, 1, -1, 0, 0, 0)");
}


#[test]
fn custom_elements_and_shadow_trees() {
    // A custom element upgraded on define and made by createElement, with its callbacks;
    // its shadow tree: options, slots, retargeted events, scoped styles and the flat tree drawn.
    let mut rt = page(r#"<style>p{color:#f00}</style>
<x-card id=c a=1><b slot=title>Title</b><i>body</i></x-card>
<script>
const log = []
customElements.define('x-card', class extends HTMLElement {
  static observedAttributes = ['a']
  constructor() { super(); this.attachShadow({mode: 'open'}).innerHTML = '<style>:host{display:block}p{color:#00f}::slotted(i){color:#0a0}</style><slot name=title></slot><p>inside</p><slot>none</slot>' }
  connectedCallback() { log.push('connected') }
  disconnectedCallback() { log.push('disconnected') }
  attributeChangedCallback(n, o, v) { log.push(n + ':' + o + '>' + v) }
})
const c = document.getElementById('c'), p = c.shadowRoot.querySelector('p')
c.setAttribute('a', '2')
const made = document.createElement('x-card')
document.body.addEventListener('click', e => log.push('click at ' + e.target.id))
p.click()
document.body.append(made); made.remove()
log.push(made.shadowRoot.mode, p.isConnected, p.getRootNode({composed: true}) === document, c.shadowRoot.querySelector('slot').assignedNodes()[0].localName, c.querySelector('i').assignedSlot.name === '')
console.log(log.join(' '))
</script>"#);
    assert_eq!(console(&mut rt), "a:null>1 connected a:1>2 click at c connected disconnected open true true b true");
    let snap = rt.snapshot();
    let page = render_snapshot(&snap, &[], Env { width: 800.0, height: 600.0, dark: false }, &ApproxFonts, &NoImages);
    let svg = crate::svg::to_svg(&page);
    assert!(svg.contains(r##"fill="#0000ff" style="white-space:pre">inside</text>"##), "{svg}");
    assert!(svg.contains(r##"fill="#00aa00" style="white-space:pre">body</text>"##) && svg.contains(">Title</text>") && !svg.contains(">none</text>"), "{svg}");
}

#[test]
fn declarative_shadow_roots() {
    // <template shadowrootmode> in the page and through setHTMLUnsafe; getHTML writes them back;
    // DOMParser leaves them templates; a clonable root comes with its host's copy.
    let mut rt = page(r#"<div id=a><template shadowrootmode=open shadowrootserializable shadowrootclonable><b>in</b><slot></slot></template><i>out</i></div>
<div id=c><template shadowrootmode=closed><p>hidden</p></template></div>
<script>
const a = document.getElementById('a'), log = []
log.push(a.shadowRoot.mode, a.children.length, document.getElementById('c').shadowRoot)
log.push(a.getHTML({serializableShadowRoots: true}))
const w = document.createElement('div')
w.setHTMLUnsafe('<span><template shadowrootmode=open>x</template></span>')
log.push(w.firstChild.shadowRoot.textContent, w.innerHTML)
log.push(new DOMParser().parseFromString('<div><template shadowrootmode=open></template></div>', 'text/html').querySelectorAll('template').length)
log.push(Document.parseHTMLUnsafe('<div><template shadowrootmode=open>y</template></div>').querySelector('div').shadowRoot.textContent)
log.push(a.cloneNode(false).shadowRoot.innerHTML)
try { a.attachShadow({mode: 'closed'}) } catch (e) { log.push(e.name) }
log.push(a.attachShadow({mode: 'open'}) === a.shadowRoot, a.shadowRoot.innerHTML === '')
console.log(log.join(' | '))
</script>"#);
    assert_eq!(
        console(&mut rt),
        r#"open | 1 |  | <template shadowrootmode="open" shadowrootserializable="" shadowrootclonable=""><b>in</b><slot></slot></template><i>out</i> | x | <span></span> | 1 | y | <b>in</b><slot></slot> | NotSupportedError | true | true"#
    );
}

#[test]
fn elements_scroll_and_sticky_boxes_stick_in_them() {
    // scrollTop/scrollLeft (kept within the scroll area: padding past in-flow content only,
    // the <p>'s margin collapsing through its parent),
    // scrollBy, scrollIntoView, one async non-bubbling scroll event; boxes that don't scroll
    // stay at 0. A sticky box sticks to the top of its scroller, within its parent.
    let mut rt = page(r#"<body style="margin:0"><div id=box style="height:100px;width:100px;overflow:auto;border:5px solid;padding:10px">
<div style="height:300px;width:250px"><p id=t style="margin:150px 0 0;height:20px">t</p></div><div id=abs style="position:absolute;top:2000px;height:5px;width:5px"></div></div>
<div id=vis style="height:50px"><div style="height:200px"></div></div><div id=clip style="overflow:clip;height:50px"><div style="height:200px"></div></div>
<div id=sc style="overflow:hidden;height:100px"><div style="height:400px"><div style="height:50px"></div><div id=st style="position:sticky;top:10px;height:20px"></div></div></div>
<script>
const log = []
box.addEventListener('scroll', e => log.push('scroll ' + e.bubbles + ' ' + box.scrollTop))
document.addEventListener('scroll', () => log.push('doc'))
box.scrollTop = 1000
log.push(box.scrollTop, box.scrollHeight, box.clientHeight)
box.scrollBy(0, -50); box.scrollLeft = 30
log.push(box.scrollTop, box.scrollLeft)
box.scrollTo({ top: 0 }); t.scrollIntoView()
log.push('into ' + box.scrollTop)
vis.scrollTop = 20; clip.scrollTop = 20
log.push(vis.scrollTop, clip.scrollTop)
const y0 = st.getBoundingClientRect().top - sc.getBoundingClientRect().top
sc.scrollTop = 200
log.push('sticky ' + y0 + ' ' + (st.getBoundingClientRect().top - sc.getBoundingClientRect().top))
setTimeout(() => console.log(log.join(', ')), 10)
</script>"#);
    rt.tick();
    std::thread::sleep(std::time::Duration::from_millis(30));
    rt.tick();
    assert_eq!(console(&mut rt), "350, 470, 120, 300, 30, into 160, 0, 0, sticky 50 10, scroll false 160");
}

/// A browser that lets its own pages (volant://) post to it, and keeps what they sent.
struct OwnPages(RefCell<Vec<String>>);

impl Host for OwnPages {
    fn request(&self, req: &Request) -> Option<Reply> {
        // Its files, only for its pages.
        (req.url == "volant://app/volant.js" && req.initiator.is_some_and(|p| p.starts_with("volant://")))
            .then(|| Reply::ok(200, "text/javascript", b"window.shared = 'loaded'".to_vec()))
    }
    fn message_handlers(&self, url: &str) -> Vec<String> {
        if url.starts_with("volant://") {
            vec!["volant".into()]
        } else {
            Vec::new()
        }
    }
    fn post_message(&self, handler: &str, message: &str) {
        self.0.borrow_mut().push(format!("{handler}:{message}"));
    }
}

#[test]
fn own_pages_post_to_the_browser() {
    let script = "<p id=o></p><p id=s></p><script src='volant://app/volant.js'></script><script>
        document.getElementById('s').textContent = String(window.shared);
        const live = !!(window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.volant);
        document.getElementById('o').textContent = String(live);
        if (live) window.webkit.messageHandlers.volant.postMessage('set\\nappearance=dark');
    </script>";
    let host = Rc::new(OwnPages(RefCell::new(Vec::new())));
    let mut rt = Runtime::new(script, "volant://settings", Env { width: 800.0, height: 600.0, dark: false }, host.clone());
    rt.run_scripts();
    assert_eq!(text_of(&rt, "o"), "true");
    assert_eq!(text_of(&rt, "s"), "loaded");
    assert_eq!(host.0.borrow().as_slice(), ["volant:set\nappearance=dark"]);
    // A web page has no way to the browser.
    let host = Rc::new(OwnPages(RefCell::new(Vec::new())));
    let mut rt = Runtime::new(script, "https://example.com/", Env { width: 800.0, height: 600.0, dark: false }, host.clone());
    rt.run_scripts();
    assert_eq!(text_of(&rt, "o"), "false");
    assert_eq!(text_of(&rt, "s"), "undefined");
    assert!(host.0.borrow().is_empty());
}

/// Records what each request was for.
struct Dests(RefCell<Vec<(String, Dest)>>);

impl Host for Dests {
    fn request(&self, req: &Request) -> Option<Reply> {
        self.0.borrow_mut().push((req.url.rsplit('/').next().unwrap_or("").to_string(), req.dest));
        let body = if req.url.ends_with(".mjs") { "export const x = 1" } else { "" };
        Some(Reply::ok(200, "text/javascript", body.as_bytes().to_vec()))
    }
}

#[test]
fn requests_say_what_they_are_for() {
    let page = "<script src='a.js'></script><script type=module>import {x} from './m.mjs'</script><script>
        fetch('f.json');
        const x = new XMLHttpRequest(); x.open('GET', 'x.json', false); x.send();
        new FontFace('F', 'url(w.woff2)').load();
    </script>";
    let host = Rc::new(Dests(RefCell::new(Vec::new())));
    let mut rt = Runtime::new(page, "https://example.com/", Env { width: 800.0, height: 600.0, dark: false }, host.clone());
    rt.run_scripts();
    for _ in 0..5 {
        rt.tick();
    }
    let seen = host.0.borrow();
    let dest = |name: &str| seen.iter().find(|(u, _)| u == name).map(|(_, d)| *d);
    assert_eq!(dest("a.js"), Some(Dest::Script));
    assert_eq!(dest("m.mjs"), Some(Dest::Script));
    assert_eq!(dest("f.json"), Some(Dest::Fetch));
    assert_eq!(dest("x.json"), Some(Dest::Fetch));
    assert_eq!(dest("w.woff2"), Some(Dest::Font));
}

#[test]
fn scripting_off() {
    let page = "<p id=a>static</p><noscript><p id=n>no scripts</p></noscript><script>document.getElementById('a').textContent = 'ran'</script>
        <a id=j href='javascript:document.title=\"js\"'>j</a><button id=b onclick='document.title=\"clicked\"'>b</button>";
    let env = Env { width: 800.0, height: 600.0, dark: false };
    let mut rt = Runtime::new_typed_with(page, "https://example.com/", "text/html", env, Rc::new(FakeHost), false);
    rt.run_scripts();
    assert_eq!(text_of(&rt, "a"), "static");
    assert_eq!(text_of(&rt, "n"), "no scripts", "<noscript> holds markup");
    for id in ["j", "b"] {
        let n = {
            let s = rt.state.borrow();
            (0..s.dom.nodes.len() as NodeId).find(|&n| s.dom.attr(n, "id") == Some(id)).unwrap()
        };
        rt.click(n);
    }
    rt.tick();
    assert!(rt.snapshot().title.is_empty());
}

/// A network that takes its time, on other threads.
struct SlowNet(std::sync::Mutex<Vec<String>>);

impl Net for SlowNet {
    fn request(&self, req: &Request) -> Option<Reply> {
        let name = req.url.rsplit('/').next().unwrap_or("");
        std::thread::sleep(std::time::Duration::from_millis(60));
        let body = req.body.map(|b| format!("{b:?}")).unwrap_or_default();
        self.0.lock().unwrap().push(format!("{} {name} {body}", req.method));
        (name != "gone").then(|| Reply::ok(200, "application/json", format!("{{\"n\":\"{name}\"}}").into_bytes()))
    }
    fn stream(&self, req: &Request, sink: &mut dyn FnMut(Part) -> bool) -> bool {
        if req.url.ends_with("/events") {
            let id = req.headers.iter().find(|(k, _)| k == "last-event-id").map(|(_, v)| v.clone()).unwrap_or_default();
            if !sink(Part::Head(Reply::ok(200, "text/event-stream", Vec::new()))) {
                return true;
            }
            for d in ["retry: 5\nid: 7\nda", "ta: one\ndata: two\n\n", ": note\nevent: tick\r\ndata:3\r\n\r\n"] {
                sink(Part::Data(if id.is_empty() { d.into() } else { format!("data: again after {id}\n\n").into_bytes() }));
            }
            return true;
        }
        if req.url.ends_with("/slow") {
            sink(Part::Head(Reply::ok(200, "text/plain", Vec::new())));
            for k in 0..40 {
                std::thread::sleep(std::time::Duration::from_millis(10));
                if !sink(Part::Data(format!("{k};").into_bytes())) {
                    self.0.lock().unwrap().push("stopped".into());
                    return false;
                }
            }
            return true;
        }
        let Some(mut r) = self.request(req) else { return false };
        let b = std::mem::take(&mut r.body);
        sink(Part::Head(r)) && sink(Part::Data(b))
    }
    fn socket(&self, url: &str, page: &str, protocols: &[String], commands: std::sync::mpsc::Receiver<volant_core::ws::Command>, _again: std::sync::mpsc::Sender<volant_core::ws::Command>, tell: &mut dyn FnMut(volant_core::ws::Event) -> bool) {
        use volant_core::ws::{Command, Event};
        tell(Event::Open(protocols[0].clone()));
        tell(Event::Text(format!("{url} from {page}")));
        for c in commands {
            match c {
                Command::Text(t) => tell(Event::Text(t)),
                Command::Binary(b) => tell(Event::Binary(b)),
                Command::Close(code, why) => {
                    tell(Event::Closed(code.unwrap_or(1005), why, true));
                    return;
                }
                _ => true,
            };
        }
    }
}

struct SlowHost(std::sync::Arc<SlowNet>);

impl Host for SlowHost {
    fn request(&self, _: &Request) -> Option<Reply> {
        panic!("nothing should hold the page up");
    }
    fn net(&self) -> Option<std::sync::Arc<dyn Net>> {
        Some(self.0.clone())
    }
}

fn until(rt: &mut Runtime, done: &str) {
    for _ in 0..400 {
        rt.tick();
        if matches!(rt.interp.run(done), Ok(Value::Bool(true))) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("never: {done}\n{:?}\n{:?}", rt.interp.run("JSON.stringify(window.out)").map(|v| format!("{v:?}")), rt.take_console());
}

#[test]
fn the_page_runs_while_its_requests_do() {
    let net = std::sync::Arc::new(SlowNet(Default::default()));
    let env = Env { width: 800.0, height: 600.0, dark: false };
    let mut rt = Runtime::new("<body></body>", "https://example.com/", env, Rc::new(SlowHost(net.clone())));
    rt.run_scripts();
    let get = |rt: &mut Runtime, js: &str| -> String {
        let v = rt.interp.run(js).unwrap();
        rt.interp.to_str(&v).unwrap().to_string()
    };
    // Six requests at once take about as long as one, and the page goes on meanwhile.
    let t = std::time::Instant::now();
    rt.interp.run("window.out = []; for (const n of 'abcdef') fetch('/' + n).then(r => r.json()).then(j => out.push(j.n)); out.push('first')").unwrap();
    assert_eq!(rt.requests_waiting(), 6);
    until(&mut rt, "out.length === 7");
    assert!(t.elapsed().as_millis() < 300, "{:?}", t.elapsed());
    assert_eq!(get(&mut rt, "out[0] + [...out.slice(1)].sort().join('')"), "firstabcdef");
    // Bytes go out as bytes; a failed request rejects.
    rt.interp.run("out = []; fetch('/up', {method: 'POST', body: new Uint8Array([0, 255])}).then(r => r.text()).then(t => out.push(t)); fetch('/gone').catch(e => out.push(e.name))").unwrap();
    until(&mut rt, "out.length === 2");
    assert!(net.0.lock().unwrap().iter().any(|l| l == "POST up [0, 255]"), "{:?}", net.0.lock().unwrap());
    assert_eq!(get(&mut rt, "out.sort().join()"), "TypeError,{\"n\":\"up\"}");
    // A body read as it comes, then stopped.
    rt.interp.run("out = []; const ac = new AbortController(); fetch('/slow', {signal: ac.signal}).then(async r => { const rd = r.body.getReader(); const d = new TextDecoder(); for (let k = 0; k < 2; k++) out.push(d.decode((await rd.read()).value)); ac.abort(); await rd.read() }).catch(e => out.push(e.name))").unwrap();
    until(&mut rt, "out.length === 3");
    assert_eq!(get(&mut rt, "out.join()"), "0;,1;,AbortError");
    // XMLHttpRequest: its states, its response types.
    rt.interp.run("out = []; const x = new XMLHttpRequest(); x.open('GET', '/x'); x.responseType = 'json'; x.onreadystatechange = () => out.push(x.readyState); x.onloadend = () => out.push(x.response.n, x.status, x.statusText); x.send()").unwrap();
    until(&mut rt, "out.length === 6");
    assert_eq!(get(&mut rt, "out.join()"), "2,3,4,x,200,OK");
    // Server-sent events, and connecting again after the end.
    rt.interp.run("out = []; const es = new EventSource('/events'); es.onmessage = e => out.push(e.data + '#' + e.lastEventId); es.addEventListener('tick', e => out.push('tick ' + e.data)); es.onerror = () => out.push('error ' + es.readyState)").unwrap();
    until(&mut rt, "out.length >= 4");
    assert_eq!(get(&mut rt, "es.close(); JSON.stringify(out.slice(0, 4))"), r#"["one\ntwo#7","tick 3","error 0","again after 7#7"]"#);
    // WebSockets.
    rt.interp.run("out = []; const ws = new WebSocket('/live', 'chat'); ws.binaryType = 'arraybuffer'; ws.onopen = () => { out.push('open ' + ws.protocol + ' ' + ws.url); ws.send('hi'); ws.send(new Uint8Array([1, 2])); ws.close(3001, 'done') }; ws.onmessage = e => out.push(typeof e.data === 'string' ? e.data : new Uint8Array(e.data).join()); ws.onclose = e => out.push(e.code + e.reason + e.wasClean + ws.readyState)").unwrap();
    until(&mut rt, "out.length === 2 || out.length === 5");
    until(&mut rt, "ws.readyState === 3");
    assert_eq!(get(&mut rt, "out[0]"), "open chat wss://example.com/live");
    assert_eq!(get(&mut rt, "out[out.length - 1]"), "3001donetrue3");
    assert_eq!(get(&mut rt, "(() => { try { new WebSocket('ws://other.com/') } catch (e) { return e.name } })()"), "SecurityError");
}

#[test]
fn dom_lists_are_live() {
    let mut rt = page("<div id=d><i class=x></i><b class=x></b>t</div><p id=o></p>");
    rt.interp
        .run(
            "const d = document.getElementById('d'), out = [];
             const kids = d.childNodes, els = d.children, xs = document.getElementsByClassName('x'), bs = d.getElementsByTagName('B');
             out.push(kids === d.childNodes, kids.length, els.length, xs.length, bs.length);
             d.appendChild(document.createElement('b'));
             out.push(kids.length, els.length, xs.length, bs.length, bs[1] === d.lastChild);
             bs[1].className = 'x y';
             out.push(xs.length, [...xs].length, Array.from(els).length, [].map.call(kids, n => n.nodeName).join('/'));
             let n = 0; while (xs.length) { xs[0].remove(); n++ }
             const f = document.createDocumentFragment(); while (kids.length) f.appendChild(kids[0]);
             out.push(n, kids.length, f.childNodes.length, document.querySelectorAll('p').length);
             document.getElementById('o').textContent = out.join()",
        )
        .unwrap();
    assert_eq!(text_of(&rt, "o"), "true,3,2,2,1,4,3,2,2,true,3,3,3,I/B/#text/B,3,0,1,1");
}

#[test]
fn scrolling_and_observers() {
    let mut rt = page(
        "<!DOCTYPE html><style>body{margin:0} div{height:500px} #bar{margin:0;position:fixed;top:10px;left:0;width:50px;height:20px} #pad{width:200px;height:40px;padding:5px;border:1px solid}</style>
         <p id=bar></p><div id=a></div><div id=b></div><div id=c></div><div id=pad></div><script>
         const out = [], $ = id => document.getElementById(id), seen = [], sizes = [];
         const io = new IntersectionObserver(l => l.forEach(e => seen.push(e.target.id + (e.isIntersecting ? '+' + e.intersectionRatio.toFixed(1) : '-'))), { threshold: [0, 0.5] });
         for (const k of 'abc') io.observe($(k));
         new ResizeObserver(l => sizes.push(...l.map(e => [e.contentRect.width, e.contentRect.height, e.contentRect.left, e.borderBoxSize[0].inlineSize].join('x')))).observe($('pad'));
         let scrolls = 0; addEventListener('scroll', () => scrolls++); document.addEventListener('scroll', e => { if (e.target === document) scrolls += 10 });
         </script>",
    );
    let get = |rt: &mut Runtime, js: &str| -> String {
        let v = rt.interp.run(js).unwrap();
        rt.interp.to_str(&v).unwrap().to_string()
    };
    rt.tick();
    // The window is 600 tall: a is all in it, b a fifth, c not at all.
    assert_eq!(get(&mut rt, "[innerHeight, scrollY, document.documentElement.scrollHeight].join()"), "600,0,1552");
    assert_eq!(get(&mut rt, "seen.splice(0).join()"), "a+1.0,b+0.2,c-");
    assert_eq!(get(&mut rt, "sizes.splice(0).join()"), "200x40x5x212");
    // The person scrolls.
    rt.scrolled(450.0, 600.0);
    rt.scrolled(500.0, 600.0);
    std::thread::sleep(std::time::Duration::from_millis(30));
    rt.tick();
    assert_eq!(get(&mut rt, "[scrollY, document.documentElement.scrollTop, scrolls, $('b').getBoundingClientRect().top, $('bar').getBoundingClientRect().top, $('b').offsetTop].join()"), "500,500,11,0,10,500");
    assert_eq!(get(&mut rt, "seen.splice(0).join()"), "a+0.0,b+1.0,c+0.2");
    assert_eq!(get(&mut rt, "[document.elementFromPoint(100, 50).id, document.elementFromPoint(100, 550).id, document.elementFromPoint(20, 15).id, document.elementFromPoint(-1, 0)].join()"), "b,c,bar,");
    assert_eq!(rt.take_scroll(), None);
    // A script does: no further than the page goes.
    rt.interp.run("scrollBy(0, 100); scrollTo({ top: 1e9 })").unwrap();
    assert_eq!(rt.take_scroll(), Some(952.0));
    rt.interp.run("$('a').scrollIntoView(); $('pad').style.width = '300px'").unwrap();
    assert_eq!(rt.take_scroll(), Some(0.0));
    std::thread::sleep(std::time::Duration::from_millis(30));
    rt.tick();
    assert_eq!(get(&mut rt, "[scrollY, sizes.join(), seen.join()].join(' ')"), "0 300x40x5x312 a+1.0,b+0.2,c-");
}

/// Keeps what sites store, as the app does.
#[derive(Default)]
struct Keeper(RefCell<HashMap<(String, bool), Site>>);

impl Host for Keeper {
    fn request(&self, _: &Request) -> Option<Reply> {
        None
    }
    fn site_data(&self, origin: &str, session: bool) -> Option<Site> {
        Some(self.0.borrow_mut().entry((origin.into(), session)).or_default().clone())
    }
}

#[test]
fn storage_outlives_the_page() {
    let host = Rc::new(Keeper::default());
    let open = |url: &str| {
        let mut rt = Runtime::new("<body></body>", url, Env { width: 800.0, height: 600.0, dark: false }, host.clone());
        rt.run_scripts();
        rt
    };
    let get = |rt: &mut Runtime, js: &str| -> String {
        let v = rt.interp.run(js).unwrap();
        rt.interp.to_str(&v).unwrap().to_string()
    };
    let mut a = open("https://example.com/a");
    assert_eq!(
        get(&mut a, "localStorage.setItem('b', 2); localStorage.token = 'x'; localStorage['a'] = null; sessionStorage.s = 1; delete localStorage.b; \
             [localStorage.length, Object.keys(localStorage).join(), 'token' in localStorage, localStorage.nope, localStorage.getItem('nope'), localStorage.key(1), localStorage instanceof Storage, JSON.stringify(localStorage)].join(' ')"),
        r#"2 a,token true   token true {"a":"null","token":"x"}"#
    );
    a.interp
        .run("window.out = []; const r = indexedDB.open('d', 2);
             r.onupgradeneeded = e => { out.push('up' + e.oldVersion + e.newVersion); const s = r.result.createObjectStore('s', { keyPath: 'id', autoIncrement: true }); s.createIndex('w', 'w', { multiEntry: true }) };
             r.onsuccess = async () => {
               const db = r.result, p = q => new Promise((y, n) => { q.onsuccess = () => y(q.result); q.onerror = () => n(q.error) });
               let t = db.transaction('s', 'readwrite'), s = t.objectStore('s');
               out.push(await p(s.add({ w: ['x', 'y'], d: new Date(5), f: new File(['hi'], 'n.txt', { type: 'text/plain' }) })), await p(s.put({ id: 7, w: ['y'] })), await p(s.add({ w: 'z' })));
               try { await p(s.add({ id: 7 })) } catch (e) { out.push(e.name) }
             }")
        .unwrap();
    until(&mut a, "out.length === 5");
    assert_eq!(get(&mut a, "out.join()"), "up02,1,7,8,ConstraintError");
    drop(a);
    // Another page of the site, after the browser saved and read it back. (The failed add took its transaction back.)
    {
        let kept = host.0.borrow()[&("https://example.com".to_string(), false)].clone();
        let mut d = kept.lock().unwrap();
        assert!(d.dirty);
        *d = volant_core::sitedata::SiteData::load(&d.save()).unwrap();
    }
    let mut b = open("https://example.com/b");
    assert_eq!(get(&mut b, "localStorage.token + sessionStorage.s"), "x1");
    b.interp
        .run("window.out = []; const r = indexedDB.open('d'); r.onsuccess = () => {
               const s = r.result.transaction('s', 'readwrite').objectStore('s'); out.push(r.result.version);
               s.count().onsuccess = e => out.push(e.target.result);
               s.add({ w: ['x', 'y'], f: new File(['hi'], 'n.txt', { type: 'text/plain' }) }); s.put({ id: 7, w: ['y'] });
               s.transaction.oncomplete = () => {
                 const ix = r.result.transaction('s').objectStore('s').index('w');
                 ix.openCursor(null, 'prev').onsuccess = e => { const c = e.target.result; if (c) { out.push(c.key + c.primaryKey); c.continue() } else ix.get('x').onsuccess = async e => { const f = e.target.result.f; out.push(f instanceof File, f.name, f.type, await f.text()) } } } }")
        .unwrap();
    until(&mut b, "out.length === 9");
    assert_eq!(get(&mut b, "out.join()"), "2,0,y7,y1,x1,true,n.txt,text/plain,hi");
    // Another site sees none of it.
    let mut c = open("https://other.com/");
    assert_eq!(get(&mut c, "localStorage.length + String(localStorage.token)"), "0undefined");
}

#[test]
fn scripts_and_modules_load_from_blobs() {
    let mut rt = page(r#"<body><script>
        const out = [], blob = t => URL.createObjectURL(new Blob([t], { type: 'text/javascript' }))
        const s = document.createElement('script'), u = blob('out.push("classic")')
        s.src = u; s.onload = () => { URL.revokeObjectURL(u); const t = document.createElement('script'); t.src = u; t.onerror = () => out.push('gone'); document.body.append(t) }
        document.body.append(s)
        import(blob('export default 5')).then(m => out.push(m.default))
        import('data:text/javascript,export const q = 6').then(m => out.push(m.q))
        setTimeout(() => console.log(out.sort().join()), 50)
    </script>"#);
    for _ in 0..5 {
        rt.tick();
    }
    assert!(console(&mut rt).starts_with("5,6,classic,gone"));
}

#[test]
fn interfaces_have_their_members() {
    let mut rt = page(r#"<body><form id=f><input id=n required><input id=e type=email value=x></form><svg><path id=p d="M0 0L10 0"/></svg><script>
        const d = k => Object.getOwnPropertyDescriptor(window, k), out = []
        out.push(d('document').get.call(window) === document, d('top').configurable, 'dataset' in SVGElement.prototype)
        out.push(f.checkValidity(), n.validity.valueMissing, e.validity.typeMismatch, p.getTotalLength())
        const entry = Object.assign(Object.create(ResizeObserverEntry.prototype), { target: 1 })
        out.push(entry.target, new Response(new URLSearchParams('a=1')).headers.get('content-type').split(';')[0])
        console.log(out.join())
    </script>"#);
    assert_eq!(console(&mut rt), "true,false,true,false,true,true,10,1,application/x-www-form-urlencoded");
}

#[test]
fn compression_streams_round_trip() {
    let mut rt = page(r#"<body><script>
        const through = (b, s) => new Response(new Blob([b]).stream().pipeThrough(s)).bytes(), out = []
        ;(async () => {
            for (const f of ['gzip', 'deflate', 'deflate-raw']) {
                const text = 'abc '.repeat(50000), packed = await through(text, new CompressionStream(f))
                out.push(packed.length < 2000 && new TextDecoder().decode(await through(packed, new DecompressionStream(f))) === text)
                await through(packed.slice(0, -2), new DecompressionStream(f)).catch(e => out.push(e.name))
            }
            try { new DecompressionStream('zip') } catch (e) { out.push(e.name) }
            console.log(out.join())
        })()
    </script>"#);
    for _ in 0..200 {
        rt.tick();
    }
    assert_eq!(console(&mut rt), "true,TypeError,true,TypeError,true,TypeError,TypeError");
}

#[test]
fn the_cache_api_keeps_responses() {
    let mut rt = page(r#"<body><script>
        const out = []
        ;(async () => {
            const c = await caches.open('v1'), u = 'https://example.com/a?x=1'
            await c.put(u, new Response('one', { headers: { 'x-k': 'v' }, status: 201 }))
            await c.put(u + '#frag', new Response('two', { headers: { 'x-k': 'w' } }))
            await c.put('/b', new Response(new Uint8Array([1, 2, 3])))
            const m = await c.match(u)
            out.push(m.status, m.headers.get('x-k'), await m.text(), (await c.keys()).map(r => new URL(r.url).pathname).join('|'))
            out.push(await c.match('/a'), (await (await c.match('/a', { ignoreSearch: true })).text()), (await (await caches.match('/b')).bytes()).length)
            out.push(await caches.has('v1'), await caches.has('v2'), (await caches.keys()).join('|'), (await (await caches.open('v1')).matchAll()).length)
            await c.put(new Request('/c', { headers: { lang: 'en' } }), new Response('en', { headers: { vary: 'Lang' } }))
            out.push(await c.match('/c'), await (await c.match(new Request('/c', { headers: { lang: 'en' } }))).text())
            await c.put(new Request('/d', { method: 'POST' }), new Response('')).catch(e => out.push(e.name))
            out.push(await c.delete(u), await c.delete(u), await caches.delete('v1'), await caches.delete('v1'), (await caches.keys()).length)
            out.push((await indexedDB.databases()).length, String(caches), c instanceof Cache)
            console.log(out.join())
        })().catch(e => console.log(out.join(), e))
    </script>"#);
    for _ in 0..400 {
        rt.tick();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(console(&mut rt), "200,w,two,/a|/b,,two,3,true,false,v1,2,,en,TypeError,true,false,true,false,0,0,[object CacheStorage],true");
}
