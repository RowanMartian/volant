# Volant

A native browser in Rust for macOS and Linux. The window is made of the system's own parts (AppKit, or GTK and libadwaita), pages are
drawn by **Canard**, an engine built on the one the system already has (WebKit, or WebKitGTK), which makes it load less,
start sooner and use less memory. Ad and tracker blocking is built in, powered by uBlock Origin's filter lists.

[![Build](https://github.com/RowanMartian/volant/actions/workflows/build-macos.yml/badge.svg)](https://github.com/RowanMartian/volant/actions/workflows/build-macos.yml)
&nbsp;[Website](https://rowanmartian.github.io/volant/) · [Mac download](https://github.com/RowanMartian/volant/releases/download/latest/Volant.dmg) (macOS 12+, arm64 and x86_64) · [Linux download](https://github.com/RowanMartian/volant/releases/download/latest/Volant-linux-x86_64.tar.gz) (x86_64, [aarch64](https://github.com/RowanMartian/volant/releases/download/latest/Volant-linux-aarch64.tar.gz) for ARM and Asahi; WebKitGTK 6.0) · MIT

| | Volant | Safari | Chrome | Firefox |
| --- | --- | --- | --- | --- |
| Launch to window | **0.33 s** | 2.66 s | 0.87 s | 1.81 s |
| App size | **7 MB** (4.8 MB download) | 29 MB | 756 MB | 530 MB |
| Memory, 5 pages | 341 MB | **158 MB** | 334 MB | 804 MB |
| Idle CPU, 30 s | 0.09 s | **0.04 s** | 0.12 s | 2.09 s |

<sub>CI benchmark on GitHub's Apple Silicon runners (`scripts/bench/run.sh`): median of 3 launches after a warm-up, memory
footprint summed over every process each browser starts. Medians of the eight builds since December 24. Shared runners vary;
across those builds Volant launched in 0.24–0.91 s.
On Linux the program is 2.8 MB (1.3 MB download).</sub>

## Architecture

```
crates/core    volant-core: the browser's logic. Platform-independent, zero dependencies, tested on any OS
crates/canard  canard: the engine, on top of the system's. Platform-independent, depends only on volant-core
crates/app     volant: a thin shell per system (src/mac, src/linux) over shared parts (src/shared)
crates/tools   volant-tools: website builder, lipo and zip, used by the build (depends only on volant-core)
assets/        Volant's own pages (volant://) and the scripts Canard gives to pages
```

**volant-core** (no dependencies)
- `omnibox`, `search`, `fuzzy`: address/search classification and the command bar's ranking.
- `history`: an append-only log plus an in-memory frecency index; under 1 ms per keystroke at 100k pages.
- `html`, `reader`: an HTML parser and article extraction for Reader.
- `ublock`: the filter compiler described below.
- `tabs`, `store`, `json`: the tab model with spaces, sleep and restore, settings and favourites as plain text, JSON in and out.
- `seal`, `imap`, `mime`, `notes`, `shelf`: sealed files and the pass that opens them, reading mail and what's in it, strokes and
  notes, and photos laid out in rows.
- `bookmarks`: bookmarks as plain text, and readers for the ones Chrome, Firefox and Safari keep or export.
- `http`: an HTTP/1.1 client over a pluggable transport: redirects (never HTTPS→HTTP), chunked, gzip, 1xx, size limits,
  deadlines, conditional requests.
- `deflate`, `hash`, `zip`, `macho`: inflate and deflate (LZ77 with lazy matching, package-merge length-limited
  Huffman), gzip, SHA-256, CRC-32, zip read/write with path-escape checks, and universal Mach-O assembly.
- `favicon`, `scriptlets`: icon discovery for favourites, and uBO's scriptlets assembled per page.

**volant** on both systems
- A single `Browser` state on the main thread. The toolkit's callbacks reach it through a re-entrancy-safe `with()`,
  which runs the closure immediately, or on the next turn if the state is already borrowed.
- Both shells have the same state and the same names for what they do, so pages, suggestions, favicons, weather, the
  palette and the blocker's self-test are written once.
- **Private tabs** (⇧⌘N, Ctrl+Shift+N) and **spaces**: each space has its own cookies, storage and cache, by giving its tabs
  a data store of their own (`WKWebsiteDataStore`, macOS 14 or later; a `WebKitNetworkSession` on Linux). Private tabs get one
  that's never written down, and leave no history or session. A row above the tabs (`mac/switcher.rs`, `linux/switcher.rs`)
  switches between them, as does a two-finger swipe over the sidebar.
- **Passwords** are kept by the system: the Keychain, or the desktop's keyring through libsecret. Volant only offers and asks.
- **Mail, Notes and Vault** (`volant://mail`, `volant://notes`, `volant://vault`; `shared/{mail,notes,stash}.rs`) share one private
  folder (`shared/locker.rs`), which only the user can open. With a pass, every file in it is sealed: AES-256-CTR and HMAC-SHA256
  for each 128 KiB, under a random key that the pass wraps (PBKDF2-HMAC-SHA512, at least 600,000 rounds). It locks when unused, and
  on quitting. Mail is read over IMAP and TLS, straight from the servers, and isn't sent. A message runs no scripts, and loads
  nothing from elsewhere unless asked to. The holder in the middle of the bottom bar has a button for each, and Settings → Look shows or hides each button.
- **Import** (`shared/import.rs`): bookmarks and history from Chrome and its relatives, Firefox and Safari, read from a copy with
  the system's own SQLite.

- **The jet** (`volant-core::jet`, `mac/jet.rs`, `linux/jet.rs`): the same model as on the website, worked out in Rust and drawn as
  flat shapes with the system's own 2D graphics. While the new tab page is in front it flies past every 15 to 60 seconds
  (`shared/flights.rs`), from any side to any other, and it's across in under half a second when you search. Nothing waits
  for it, clicks go through it, and between flights there's nothing to draw.
- **Motion** (`volant-core::water`): what's chosen is marked by a drop of water. All of it goes there as
  one shape, a tail catches up with it, and it lands once: no edge ever goes back. A light goes along with the pointer, under
  the drop where they meet. The same Rust works it out for the
  switcher, tabs, buttons, switches and menus of both systems: on the Mac every frame is worked out ahead and handed to Core Animation
  (`mac/water.rs`), on GNOME a widget draws it while it moves (`linux/water.rs`). Nothing runs once it's still. Volant's own pages
  on the Mac do the same in `assets/pages/water.js`. Settings → Look has a switch, and with the system set to reduce motion everything keeps still.
- **Tabs at the side, or along the top** (`strip.rs` in the core; `mac/bar.rs` and `mac/tabs.rs`; `linux/board.rs`, `linux/tabs.rs`
  and `linux/chrome.rs`): Settings → Look, the menu behind the gear, or ⌥⌘S (Ctrl+Alt+S) chooses. It's the same tabs, buttons and address
  in both, and they fly from where they were to where they are, over the page. Where each tab goes, how they share the room, when
  the row scrolls and whose place a dragged tab takes is worked out in the core, once for both systems. While you close one tab
  after another along the top the others keep their width, so the next close button comes to the pointer.
- **The Mac's own look** (`mac/glass.rs`, `assets/pages/glass.css`; macOS only, off unless it's chosen in Settings → Look or on the
  first start): Apple's Liquid Glass through `NSGlassEffectView`, blur of what's behind the window, rounder corners, Apple's springs
  and your Mac's accent colour. It's only what things are made of: nothing is moved or resized, and a test on a Mac compares the place
  and size of every part of the window with it and without it. Before macOS 26 there's no Liquid Glass, so it's Apple's earlier blur.
  The new tab page has the window's own blur behind it, and its search bar, weather and favourites are panes of the system's glass
  too: WebKit has that for Apple's own apps (`-apple-visual-effect`), Volant turns it on for `volant://` pages only, and where it
  isn't there CSS has something like it. What moves is Apple's as well: its three springs, SF Symbols' own effects on the buttons,
  and symbols from the system on the page. The jet and the wordmark's glitter rest meanwhile.
  On macOS 27 all of it goes by the Liquid Glass slider in System Settings while it's moved. The window's glass does so by itself;
  WebKit's doesn't, so the page makes its panes thinner or more solid to match.
- **The sidebar** (`linux/panel.rs`, `mac/ui.rs`): it and the page are pushed along as one sheet when it's hidden or shown. The
  website's width changes once, not at every step, so it isn't laid out over and over on the way.
- **Menus** (`shared/menus.rs`): what's on each is written once, and drawn by `mac/sheet.rs` and `linux/menu.rs`. A menu pours out
  of what was pressed; lines of lines slide in where it is. The arrow keys, Return, Escape and screen readers work in all of them.

**volant on macOS** (objc2, objc2-app-kit, objc2-web-kit, block2, dispatch2)
- The window's red, yellow and green buttons are held level with Volant's own (`lights.rs`): macOS puts them back in the corner
  whenever the title changes, so Volant looks before each time the window is drawn. The smoke test measures where they are.
- The window is ordered front before WebKit is touched; the first tab's `WKWebView` is created on the next turn.
- Networking for lists and updates (`net.rs`): volant-core's HTTP over TLS connections from the Network framework,
  through hand-written C bindings, so certificate validation and encryption stay the system's.
- In-place updater: reads the `latest` release from GitHub's API, downloads `Volant-mac.zip`, checks it against the
  SHA-256 GitHub publishes for the asset, unpacks it in Rust, then re-runs its own binary as `--finish-update` to swap
  the bundle after quit and relaunch with the session. No `ditto`, `codesign` or shell.

**volant on Linux** (no crates: `ffi.rs` is hand-written bindings to GTK 4, libadwaita, WebKitGTK 6.0, libsoup and cairo)
- A GNOME app through and through: the same layout as on the Mac, made of libadwaita's widgets (split view, header bars,
  preference rows, toasts, dialogs), with GNOME's icons, fonts, accent colour, and light or dark as the desktop has it.
- Volant's own pages (new tab, settings, history, bookmarks, passwords, import, blocker, welcome, errors) are GTK widgets
  as well (`src/linux/pages`), not HTML. Each is still a page in its tab: Back, sleep and sessions work as anywhere.
  Reader is HTML, being a web page's text, in the desktop's colours.
- In a narrow window the sidebar slides over the page. Tabs along the top stay there, and get narrower.
- Pages run in WebKitGTK's sandbox. Video, sound and codecs are GStreamer's, as installed on the system.
- Updates come by installing a newer bundle; Volant doesn't replace itself on Linux.

## Canard

Canard (`crates/canard`) is Volant's engine. It doesn't draw pages or run their scripts itself: the system's engine does, and
Canard decides what that engine gets for each page, does early what would otherwise be waited for, and puts away what isn't
being used. It knows nothing about either system: it answers questions ("what does a page on this
host get?") and hands out work ("get this", "compile these"), and each shell carries that out with its engine's API.

- **Blocking** (`shield.rs`): uBlock Origin's lists compiled ahead of time into rules the engine matches natively, so a
  blocked request costs nothing: no download, no parsing, no script. This is by far the biggest gain.
- **Only what a page needs** (`page()`): rules for all sites are shared; rules, scriptlets and procedural filters for one
  site go only to that site. Hiding rules go in as one constructed style sheet. A page nothing applies to gets nothing.
- **Connecting ahead** (`ahead.rs`, `connect.js`): the likely address is looked up as you type it, and a link's site is
  connected to when you point at the link for a moment or press it.
- **Instant pages** (`instant.rs`): when it's all but certain where what you're typing leads, the page loads out of sight, and
  Return only shows it. One at a time, only places you go often, never an address that could do something by being opened, and
  not in your history until you go there.
- **Tabs that wake as they were** (`sleep.rs`): a tab unused for 20 minutes gives its memory back, and keeps its picture, its
  Back pages, where it was scrolled, session storage and what you typed (never passwords). Clicking it shows the picture at
  once and the page behind it.
- **A memory limit** (`budget.rs`): pages stay within one, a share of the computer's memory or what you choose, by putting the
  tabs you'd miss least to sleep. Never the one in front, one playing sound, or one you're writing in.
- **Embeds wait** (`embeds.rs`): players, maps, music and posts from other sites load when you press them. A YouTube player is
  1.2 MB in 18 requests before it plays anything.
- **Clean links** (`links.rs`): `utm_…`, `fbclid` and the like come off addresses before the page's scripts see them.
- **Sign-in forms** (`logins.rs`) are noticed and filled in from a world of Canard's own, out of the page's reach, only on the
  site a password is for and only when you press the key.
- **Features the engine has but leaves off** (`SWITCHES`), where they're safe, by name and only if this version has them.
- **Scheduling** (`upgrade.js`): `requestIdleCallback` and `scheduler.postTask`/`yield`, which WebKit lacks, so sites
  that know how to stay out of the way can.

Each has its switch in Settings. What it was worth, measured with WebKitGTK 2.52 in a container:

| | Engine alone | With Canard |
| --- | --- | --- |
| 8 news and tech front pages, live: requests | 1,842 | **990** |
| … memory, summed over the pages | 9.5 GB | **6.9 GB** |
| … CPU time | 252 s | **220 s** |
| First response from a new site after pointing at its link, 6 sites | 209–840 ms | **113–458 ms** |
| 6 heavy pages in tabs, 1.5 GB limit: memory | 3.4 GB | **0.9 GB**, 6 of 8 tabs asleep |
| From Return to a painted page made ahead; the server takes 0.2 s | 219–222 ms | **96–121 ms** |
| … on a Mac in CI | 423 ms | **162 ms** |

<sub>Nearly all of the first three is blocking, so pages without ads gain little. The rules cost something too: the first page in
a new process can appear 0.1–0.3 s later while they're read. The live web varies; replaying the same four recorded pages,
blocking came out 5% ahead of the plain engine in load time and level in CPU. The first five are not measured
separately on a Mac.</sub>

Until December 2026 Canard had its own layout and JavaScript. Commit `1dbec37` is the last
with it.

## Blocking

Canard compiles uBlock Origin's lists (the uBO catalogue and default selection) into the content blocker inside
WebKit and WebKitGTK, with no extension runtime.

1. **Preprocess** each list: `!#if` evaluated as uBO on Safari (`env_safari`, `ext_ublock`, `cap_user_stylesheet`).
2. **Network filters** → content-rule JSON: anchors, `$domain`, `$to`, resource types, 1p/3p, `match-case`,
   `$badfilter`, and regexes translated into WebKit's subset. Up to 145k rules go in one list, as each list has a cost of
   its own on every request. Every list gets all `ignore-previous-rules` exceptions, and `$important` blocks are placed
   after the exceptions, so they win as in uBO. `$redirect` becomes a block; `$removeparam`, `$csp`, `$header` and HTML
   filters are skipped.
3. **Cosmetic filters**: generic selectors become `css-display-none` rules, in batches. Everything for particular sites
   goes into a `SiteIndex` keyed by host and entity (`example.*`), together with procedural filters, scriptlets and
   `$generichide`/`$elemhide`/`$specifichide`/`$document` exceptions. It's kept as text and searched in place.
4. **Per navigation**, before the page is asked for, the tab gets its rule lists (none on trusted sites) and that host's
   style sheet, scriptlets and procedural filters.

uBO defaults (9 lists) produce about 132,000 network rules, 30,000 cosmetic filters, 10,500 scriptlets and 1,300
procedural filters, in about a second in Rust and 7 to 13 seconds in the engine, once; compiled lists are then looked up by key at launch.
`assets/canard/` holds the page-side code: a procedural engine
(`:has-text`, `:upward`, `:matches-css`, `:xpath`, `:remove`, `:style`, …), the element picker, and 33 fallback scriptlets.

**Staying current with uBO.** Lists refresh when the soonest `! Expires:` among them passes (clamped to 12 h–4 days),
trying each list's uBO CDN mirrors before its origin. Each refresh first asks jsDelivr for uBO's latest release; when it
changes, a hidden web view (non-persistent store) imports that release's `src/js/resources/scriptlets.js` and
`assets/assets.json` and returns them flattened (`crates/canard/src/ubo.rs`). Volant then runs uBO's own scriptlets,
assembled per page as uBO does (function plus its `.fn` dependencies, `scriptletGlobals`, one `try` per call), with
`ISOLATED` ones in a separate `WKContentWorld` and `trusted-*` ones only from `ublock-*` lists. The list catalogue,
groups and mirrors come from the same release.

uBlock Origin is by Raymond Hill and contributors (GPLv3); Volant is independent and not endorsed by them.

## Build

On a Mac:

```bash
bash scripts/bundle-macos.sh
```

This builds a universal release binary (`lto = "fat"`, `codegen-units = 1`, `panic = "abort"`; joined by
`volant-tools lipo`), compiles the Liquid Glass icon (`macos/AppIcon.icon`) with `actool`, ad-hoc signs, and writes
`dist/Volant.app`, `Volant.dmg` (`hdiutil`) and `Volant-mac.zip` (`volant-tools zip`, then checked with Apple's
`ditto` and `codesign`).

On Linux, with the headers of WebKitGTK and libadwaita (`libwebkitgtk-6.0-dev libadwaita-1-dev` on Debian and Ubuntu,
`webkitgtk6.0-devel libadwaita-devel` on Fedora):

```bash
bash scripts/bundle-linux.sh
```

This writes `dist/Volant-linux-<machine>.tar.gz`: the program, its icons, desktop entry and app description, and the scripts that install, update and remove it (`bash linux/test.sh` tries those).

```bash
cargo test -p volant-core -p canard -p volant-tools
```

```bash
cargo run -p volant-tools -- site
```

```bash
cargo run --release -p volant-core --example compile_lists -- easylist.txt easyprivacy.txt
```

`compile_lists` takes `OUT=dir` to write the rule lists and `LOOKUP=host` to print what a page on that host gets.
`bench` and `fuzz` are the other examples.

## CI

`.github/workflows/build-macos.yml`, on every push to `main`, on a Mac and on Ubuntu:

1. Run the tests and build the app. (On the Mac, also render its icon as macOS draws it.)
2. Smoke test: launch, browse, screenshot the main views, and record memory.
3. uBlock self-test: sync with uBO's latest release, download the default lists, compile them into the engine, then check
   network, generic and site cosmetic, procedural, and uBO scriptlets in the page and isolated worlds on a live page,
   and check that trusting the site disables all of it.
4. Canard self-test: on pages from a small server of its own, check that tabs sleep and wake as they were, that pages keep to
   the memory limit, that a page made ahead is there on Return, that private tabs and spaces share no sign-ins, that a password
   is saved, filled in and deleted in the system's store, and that links and embeds are cleaned and held back.
5. On the Mac, the updater test: install the current release over a copy of this build and verify it relaunches.
6. On the Mac, a benchmark against Safari, Chrome and Firefox.

When both systems pass, the `latest` release is replaced, if this commit is still the tip.

The website is `site/` → `cargo run -p volant-tools -- site` → `docs/`, deployed by `.github/workflows/pages.yml`.

## Install

**Mac.** Open `Volant.dmg` and drag Volant to Applications. Volant isn't notarized, so the first launch needs
**System Settings → Privacy & Security → Open Anyway**, or:

```bash
xattr -cr /Applications/Volant.app
```

Data lives in `~/Library/Application Support/Volant` as plain text.

**Linux.** Needs WebKitGTK 6.0 and libadwaita 1.5 (Debian 13, Ubuntu 24.04, Fedora 40, or anything newer). Unpack the bundle and run
`./install.sh`: it installs for you alone, in `~/.local`. Or let a script get the build for your processor (x86-64 or ARM, Asahi Linux included), check it and install it:

```bash
curl -fsSL https://rowanmartian.github.io/volant/update.sh | sh
```

After that, `volant-update` brings it up to date and `volant-uninstall` takes it away; it asks before it deletes your data, which
lives in `~/.local/share/volant`. For a copy from before those two existed, the line above updates it, and this removes it:

```bash
curl -fsSL https://rowanmartian.github.io/volant/uninstall.sh | sh
```
