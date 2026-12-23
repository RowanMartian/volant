# Volant

A native macOS browser in Rust. AppKit for the interface, **Canard**, Volant's own engine, for the pages it handles
well, the system WebKit for web apps and as the fallback, and everything in between written from scratch. Ad and tracker blocking is built in, powered by uBlock Origin's filter lists.

[![Build](https://github.com/RowanMartian/volant/actions/workflows/build-macos.yml/badge.svg)](https://github.com/RowanMartian/volant/actions/workflows/build-macos.yml)
&nbsp;[Website](https://rowanmartian.github.io/volant/) · [Download](https://github.com/RowanMartian/volant/releases/download/latest/Volant.dmg) · macOS 12+, universal (arm64 + x86_64) · MIT

| | Volant (Canard) | Volant (WebKit only) | Safari | Chrome | Firefox |
| --- | --- | --- | --- | --- | --- |
| Launch to window | 0.54 s | **0.37 s** | 3.10 s | 1.29 s | 2.41 s |
| App size | **11 MB** (6.7 MB download) | 11 MB | 29 MB | 732 MB | 521 MB |
| Memory, 5 pages | 233 MB | 356 MB | **158 MB** | 522 MB | 817 MB |
| Idle CPU, 30 s | 0.05 s | 1.04 s | **0.04 s** | 0.36 s | 2.83 s |

<sub>Latest CI benchmark on GitHub's Apple Silicon runners (`scripts/bench/run.sh`): median of 3 launches after a warm-up,
memory footprint summed over every process each browser starts. Shared runners vary; across runs Volant launched in 0.29–1.04 s.
Volant (Canard) draws the pages it can with its own engine; Volant (WebKit only) hands every page to WebKit.</sub>

## Architecture

```
crates/core   volant-core: platform-independent, zero dependencies, builds and tests on any OS
crates/engine volant-engine: Volant's own web engine (CSS, style, layout, paint), built chunk by chunk
crates/app    volant: the macOS shell (objc2 bindings to AppKit and WebKit)
crates/tools  volant-tools: website builder, lipo and zip, used by the build (depends only on volant-core)
assets/       Volant's own pages (volant://) and the scripts the blocker injects
```

**volant-core** (no dependencies)
- `omnibox`, `search`, `fuzzy`: address/search classification and the command bar's ranking.
- `history`: an append-only log plus an in-memory frecency index; under 1 ms per keystroke at 100k pages.
- `html`, `html5`, `reader`: the HTML Standard's tokenizer and tree builder (every insertion mode, the adoption
  agency, foreign content, templates, fragment parsing; 99.5% of the html5lib tree-construction tests) and article
  extraction.
- `ublock`: the filter compiler described below.
- `tabs`, `store`, `json`: the tab model with sleep and restore, settings and favourites as plain text, JSON in and out.
- `http`: an HTTP/1.1 client over a pluggable transport: redirects (never HTTPS→HTTP), chunked, gzip, 1xx, size limits,
  deadlines, conditional requests.
- `deflate`, `hash`, `zip`, `macho`: inflate and deflate (LZ77 with lazy matching, package-merge length-limited
  Huffman), gzip, SHA-256, CRC-32, zip read/write with path-escape checks, and universal Mach-O assembly.
- `favicon`, `scriptlets`: icon discovery for favourites, and uBO's scriptlets assembled per page.

**volant** (objc2, objc2-app-kit, objc2-web-kit, block2, dispatch2)
- A single `Browser` state on the main thread. AppKit and WebKit callbacks reach it through a re-entrancy-safe
  `with()`, which runs the closure immediately, or on the next run-loop turn if the state is already borrowed.
- The window is ordered front before WebKit is touched; the first tab's `WKWebView` is created on the next turn.
- One `WKWebViewConfiguration` is copied per tab, each tab with its own `WKUserContentController`.
- Background tabs idle past a threshold (20 min by default) drop their web view and keep only URL, title and history.
- Networking (`net.rs`): volant-core's HTTP over TLS connections from the Network framework (`nw_connection`, called
  through hand-written C bindings), so certificate validation and encryption stay the system's.
- In-place updater: reads the `latest` release from GitHub's API, downloads `Volant-mac.zip`, checks it against the
  SHA-256 GitHub publishes for the asset, unpacks it in Rust, then re-runs its own binary as `--finish-update` to swap
  the bundle after quit and relaunch with the session. No `ditto`, `codesign` or shell.

## Volant's own engine

`crates/engine` is a web engine written from scratch, growing in chunks. It draws ordinary web pages by default;
WebKit draws web apps and anything it can't show yet.
Today: CSS parsing (selectors with descendant/child/sibling combinators, attribute operators, `:nth-*`, `:not()`,
`:is()`, `::before`/`::after` with `content`, `!important`, `@media` width/colour-scheme queries, `@supports`), custom
properties and `var()`, `calc()`/`min()`/`max()`/`clamp()`, the cascade with a user-agent sheet and a rule index
(by id, class and tag), inheritance and `em`/`rem`/`%` units; flexbox (direction, wrap, grow/shrink/basis, justify,
align, gaps, auto margins, order) and grid (track lists, `fr`, `repeat()`, auto-fill, areas, spans, explicit columns);
`position` relative/absolute against positioned ancestors, `fixed` and `sticky` boxes drawn as layers that hold
their place as the page scrolls, and the visually-hidden pattern; `@font-face` web fonts (WOFF 1 unpacked by
`woff.rs`, registered with CoreText); block layout
(margins with sibling collapsing, padding, borders, `width`/`max-width`, auto-margin centring) and inline layout
(whitespace collapsing, `pre`/`pre-wrap`/`nowrap`, wrapping with long-word breaking, baselines from font metrics,
`vertical-align`, `text-align`, list markers, links) with real inline boxes (padding, backgrounds, radius); images as
replaced elements (CSS size, attributes, intrinsic ratio, `max-width`); floats with text wrapping around them and
`clear`; tables (row groups, `colspan`, min/max-content column sizing, equal-height rows, captions); a display list
of rectangles, text and images. The app measures and draws with the system fonts, loads pictures over Volant's own
HTTP, searches the laid-out text for Find on page, and selects and copies text (drag, double/triple-click, shift-click,
⌘A, ⌘C, keyboard scrolling) through `select.rs`, which maps points to characters and rebuilds plain text with the right
line and paragraph breaks (`engine_view.rs`). `volant-tools render page.html out.svg
[--reader URL]` draws to SVG anywhere.

Since the latest chunk it also has `opacity`, `overflow` clipping, `transform: translate`, real inline-blocks
(shrink-to-fit, on the text baseline), drawn form controls (text fields, checkboxes, radios, selects, buttons), the
old presentational attributes (`bgcolor`, `width="85%"`, `cellpadding`) and hit boxes for every element.

**Page scripts** (`script.rs`) connect the engine to Volant's JavaScript engine: a live DOM with wrapper objects
(traversal and mutation, attributes, `innerHTML`/`outerHTML`, `querySelector` with the engine's own selector matching,
`classList`, `style`, `dataset`), events with capture, bubbling, `once` and inline handlers, focus, typing, checkboxes,
native `<select>` menus, a text caret with arrow keys, `:hover`/`:focus`/`:focus-within`/`:target`, same-page
`#anchor` scrolling, GET and POST forms (URL-encoded, multipart, text) and link activation, scripts inserted by
scripts, `document.write`, and a `getComputedStyle` backed by the real cascade.

**Canvas 2D** is Canard's own pixels (`canvas/`): a premultiplied RGBA buffer, shared copy-on-write with each frame
it's drawn in, and an anti-aliased scanline rasteriser (16 sub-scanlines, exact horizontal coverage, nonzero and
even-odd). Curves stay curves until they're drawn, then flatten to the transform's scale; strokes have joins, caps,
miter limits and dashes, built in user space so transformed lines stay true; fills take colours, linear, radial and
conic gradients and repeating patterns; clips, every Porter-Duff and blend `globalCompositeOperation`, `globalAlpha`
and blurred, offset shadows all apply per pixel. `drawImage` (PNG decoded in volant-core, other formats by the
system), `get/putImageData`, `toDataURL`, `Path2D` (with SVG path data), `isPointInPath`/`isPointInStroke`,
`createImageBitmap` and `measureText` are there too. Text in a web font Canard has the file for is drawn from the
font's own outlines: `sfnt.rs` reads TrueType, OpenType and WOFF files (character maps, advances, kerning, simple
and compound glyphs), and `FontFace`/`document.fonts` load them. Other text comes from the system's fonts.

**Inline SVG** is drawn with the same rasteriser (`vector.rs`): paths and basic shapes, groups, nested `svg`s,
`<use>` of symbols, transforms, the viewBox with `preserveAspectRatio`, fill and stroke from presentation attributes
and the CSS cascade (`currentColor`, opacities, rules, caps, joins), linear and radial gradients, clip paths and
text with `<tspan>`s and `text-anchor`. SVG files in `<img>` and backgrounds are kept as documents and drawn at
the size they're shown, sized by whatever natural width, height or ratio they have (and `#view` fragments), and
`getBBox`/`getTotalLength` measure geometry for scripts.

**Colours** follow CSS Color 4 and 5 to the letter (`color.rs`): legacy and modern `rgb()`/`hsl()` syntax, `hwb()`,
`lab()`, `lch()`, `oklab()`, `oklch()`, `color()` in nine colour spaces, and `color-mix()` (premultiplied, with hue
interpolation), converted to sRGB. The CSS geometry interfaces (`DOMMatrix` with transform-list parsing,
`DOMPoint`, `DOMRect`, `DOMQuad`) and binary `Blob`s, `fetch().blob()` and `FileReader` are in `prelude.js`. `prelude.js` builds the rest of the platform in JavaScript on a few native hooks: `URL`,
`URLSearchParams`, `fetch`, `XMLHttpRequest`, `Headers`/`Response`, storage, observers, `FormData`, `atob`/`btoa`,
`TextEncoder` and more. jQuery and MediaWiki's module loader run on it.

Underneath, volant-core carries the platform's standards as plain Rust: `url.rs` is the WHATWG URL Standard (the
basic URL parser with its setter state overrides, IPv4/IPv6/opaque hosts, Punycode, origins and form encoding),
behind `URL`, `URLSearchParams`, `<a>`'s URL parts and every link, script and form the engine resolves (with
`<base href>`); `encoding.rs` is the Encoding Standard's labels and decoders (UTF-8, UTF-16 and every single-byte encoding, from the
standard's own indexes), behind `TextDecoder` and the charset sniffing that decodes each page; `xml.rs` parses
XML with namespaces for XML documents, SVG and `DOMParser` (malformed input gives a `<parsererror>` document).
Elements carry namespaces and prefixes (`createElementNS`, `namespaceURI`, XML documents and `XMLDocument`), and
iframes get documents of their own: about:blank, `srcdoc`, or a same-origin `src` loaded before the window's load
event (their scripts don't run yet; cross-origin frames stay empty).

**Canard is the default** for web pages (Settings → Experimental → Open pages in Canard). `sites.rs` in
volant-core picks the engine per site: WebKit for web apps (video, maps, office suites, chat, social apps), for
sites the person switched with **View → Canard (⌥⌘E)** (remembered in `sites.txt`), and for two weeks after
Canard couldn't show a site. A page falls back to WebKit when the fetch fails, when it isn't HTML, when it
redirects to a web app, or when `script::assess` finds it came out empty, framed, plug-in only or broken by script
errors. The two most recent background Canard tabs stay alive, frozen (no timers, no work), and come back as
they were; older ones keep their history and reload when brought to the front. Cookies (`cookies.rs`, with
SameSite) and history are Volant's own, and WebKit doesn't load the page as well. Scripts get the same-origin
policy: `fetch` and `XMLHttpRequest` follow CORS (preflights, credentials modes, opaque `no-cors` replies, exposed
headers). Volant's HTTP keeps connections alive in a pool and has an HTTP cache (`httpcache.rs`: freshness,
revalidation, `Vary`), one for requests with cookies and one without.
It's also used for an opt-in Reader. Canard shows a page with nothing but Volant: a session thread fetches the HTML, scripts and style sheets over Volant's own HTTP,
runs the page's JavaScript, and sends snapshots to be laid out and drawn natively (a first paint before the scripts,
then after them and after every change). Clicks are hit-tested and sent to the page's scripts, typing goes to its
focused field, and links and forms navigate the tab, so history works and the next page opens in the engine too.
`volant-tools render page.html out.svg [--scripts URL] [--eval JS]` does the same anywhere.

## JavaScript engine

`crates/js` (volant-js) is Volant's own JavaScript engine, from scratch with no dependencies beyond volant-core. A
lexer with automatic semicolon insertion, template and regex literals feeds a recursive-descent parser, and a
compiler to bytecode with variables resolved to slots ahead of time. It's an interpreter: there's no JIT.

What makes it quick:

- **Values** are 16 bytes, and objects with the same properties share a **shape** (`object.rs`), so an object holds
  only its values, and code that has read a property once finds it again by comparing one number.
- **Fused instructions** (`fuse.rs`): after a function is compiled, common runs of instructions become one, conditions
  jump straight to where they lead, and parameters stay where the call left them.
- **Calls** run in one loop on one operand stack (`vm.rs`, `env.rs`), and only variables a closure keeps go to the heap.
- **Built-ins** called most have shortcuts that answer straight from the stack (`quick.rs`), and JSON goes between text
  and values without steps between (`json.rs`).
- **Memory** comes from `volant_core::heap`: blocks up to 1 KB from lists each thread keeps, with no lock and no search.

It covers the language pages use (test262's score, below, says how much of the standard that is): classes, destructuring, modules (static and dynamic `import`), generators,
`async`/`await` and async generators (each really suspends), Proxy and Reflect, typed arrays, BigInt, Intl's common
parts. Its own **regular expression engine** (`regex.rs`) does lookaround, named groups and `\p{…}`; Unicode's
properties, normal forms and collation are in small tables made by `scripts/unicode`. **Promises** run on a microtask
queue, and timers on a virtual clock. Scripts run under a step budget and a recursion limit, so a page can't hang the
browser. `volant-tools js file.js` runs a script.

## Blocking engine

Volant compiles uBlock Origin's lists (the uBO catalogue and default selection) into WebKit's native content blocker,
with no extension runtime.

1. **Preprocess** each list: `!#if` evaluated as uBO on Safari (`env_safari`, `ext_ublock`, `cap_user_stylesheet`).
2. **Network filters** → `WKContentRuleList` JSON: anchors, `$domain`, `$to`, resource types, 1p/3p, `match-case`,
   `$badfilter`, and regexes translated into WebKit's subset. Rules are sharded at 60k per list. Every shard gets all
   `ignore-previous-rules` exceptions, and `$important` blocks are placed after the exceptions, so they win as in uBO.
   `$redirect` becomes a block; `$removeparam`, `$csp`, `$header` and HTML filters are skipped.
3. **Cosmetic filters**: selectors WebKit accepts become `css-display-none` rules (generic ones batched, site ones
   grouped per domain). The rest go into a `SiteIndex` keyed by host and entity (`example.*`), together with
   procedural filters, scriptlets and `$generichide`/`$elemhide`/`$specifichide`/`$document` exceptions.
4. **Per navigation**, `webView:decidePolicyForNavigationAction:preferences:` sets the tab's rule lists (none on
   trusted sites), a document-start main-frame `WKUserScript` with that host's scriptlets and procedural filters, and
   `allowsContentJavaScript` for the no-script option.

uBO defaults (9 lists) produce 239,704 network rules, 30,201 cosmetic filters, 10,362 scriptlets and 1,332 procedural
filters across ~26.8k sites. On the CI Mac that takes about 1 s in Rust and about 19 s in WebKit, once; compiled
lists are then looked up by key at launch. `assets/ublock/` holds the page-side code: a procedural engine
(`:has-text`, `:upward`, `:matches-css`, `:xpath`, `:remove`, `:style`, …), the element picker, and 33 fallback scriptlets.

**Staying current with uBO.** Lists refresh when the soonest `! Expires:` among them passes (clamped to 12 h–4 days),
trying each list's uBO CDN mirrors before its origin. Each refresh first asks jsDelivr for uBO's latest release; when it
changes, a hidden `WKWebView` (non-persistent store) imports that release's `src/js/resources/scriptlets.js` and
`assets/assets.json` and returns them flattened (`crates/app/src/mac/ubo.rs`). Volant then runs uBO's own scriptlets,
assembled per page as uBO does (function plus its `.fn` dependencies, `scriptletGlobals`, one `try` per call), with
`ISOLATED` ones in a separate `WKContentWorld` and `trusted-*` ones only from `ublock-*` lists. The list catalogue,
groups and mirrors come from the same release.

uBlock Origin is by Raymond Hill and contributors (GPLv3); Volant is independent and not endorsed by them.

## Build

```bash
bash scripts/bundle-macos.sh
```

This builds a universal release binary (`lto = "fat"`, `codegen-units = 1`, `panic = "abort"`; joined by
`volant-tools lipo`), compiles the Liquid Glass icon (`macos/AppIcon.icon`) with `actool`, ad-hoc signs, and writes
`dist/Volant.app`, `Volant.dmg` (`hdiutil`) and `Volant-mac.zip` (`volant-tools zip`, then checked with Apple's
`ditto` and `codesign`).

```bash
cargo test -p volant-core -p volant-tools
```

```bash
cargo run -p volant-tools -- site
```

```bash
cargo run --release -p volant-core --example compile_lists -- easylist.txt easyprivacy.txt
```

`compile_lists` takes `OUT=dir` to write the rule lists and `LOOKUP=host` to print what a page on that host gets.
`bench` and `fuzz` are the other examples.

## Conformance

`volant-tools wpt WPT_DIR scripts/wpt/tests.txt OUT` runs a slice of the
[web-platform-tests](https://github.com/web-platform-tests/wpt) (DOM, events, ranges, traversal, encoding, URL and
HTML's DOM interfaces, canvas 2D and geometry, at the commit in `scripts/wpt/WPT_COMMIT`) through the engine with no browser: each file
in its own process, the tests served from the checkout, and testharness.js reporting back. It writes a table by
folder and the most common failures; `--baseline scripts/wpt/baseline.tsv` fails when a file passes fewer subtests
than before. In the latest run 160,866 of 175,916 subtests pass (91.4%), and 1,703 of
the 3,610 files pass completely (the first run passed 53.2%).

`volant-tools reftest WPT_DIR scripts/wpt/reftests.txt OUT` runs the CSS reftests (CSS 2, backgrounds, box,
colour, display, flexbox, position, sizing, text): each test page and its reference go through the whole engine,
scripts included, then `raster.rs`, a software rasterizer, draws both 800 × 600 px and the pixels are compared,
allowing what the test's `<meta name=fuzzy>` allows. Text is drawn as a mark per character (Ahem, the CSS tests'
box font, exactly), so what's compared is layout. In the latest run 7,020 of the 10,894 reftests pass (64.4%; the first run passed 26.7%);
`scripts/wpt/reftest-baseline.tsv` holds which, and CI fails when one of them stops passing.

`volant-tools test262 TEST262_DIR OUT.tsv --jobs 4` runs [test262](https://github.com/tc39/test262), the JavaScript
language's own suite (`intl402` and `staging` apart, at the commit in `scripts/test262/COMMIT`). In the latest run
30,702 of 49,069 tests pass (62.6%); `scripts/test262/failing.txt` lists the rest, and CI fails when others join them.

`volant-tools survey scripts/compat/sites.txt OUT` loads a list of popular sites through Canard and reports what
it showed, how long each phase took and the most common script errors. Sites that turn automated clients away are
counted apart, not worked around. In the latest survey Canard showed 108 of the 129 sites that answered (84%).

## CI

`.github/workflows/conformance.yml` runs the web-platform-tests slice, the CSS reftests and test262 on every change to the engines and checks
them against their baselines; the site survey runs weekly or by hand.

`.github/workflows/build-macos.yml`, on every push to `main`:

1. Run core tests, build the app, and render its icon as macOS draws it.
2. Smoke test: launch, browse, screenshot seventeen views, and record memory; Canard opens Wikipedia, searches
   it, goes Back, then a local page (`scripts/smoke`) checks canvas, cookies, typing, same-origin and CORS fetches, a
   web font, sticky and fixed boxes, and a background tab kept alive.
3. uBlock self-test: sync with uBO's latest release, download the default lists, compile them into WebKit, then check
   network, generic and site cosmetic, procedural, and uBO scriptlets in the page and isolated worlds on a live page,
   and check that trusting the site disables all of it.
4. Updater test: install the current release over a copy of this build and verify it relaunches.
5. Benchmark (Volant with WebKit, Volant with Canard) against Safari, Chrome and Firefox, then publish the `latest` release if this commit is still the tip.

The website is `site/` → `cargo run -p volant-tools -- site` → `docs/`, deployed by `.github/workflows/pages.yml`.

## Install

Open `Volant.dmg` and drag Volant to Applications. Volant isn't notarized, so the first launch needs
**System Settings → Privacy & Security → Open Anyway**, or:

```bash
xattr -cr /Applications/Volant.app
```

Data lives in `~/Library/Application Support/Volant` as plain text.
