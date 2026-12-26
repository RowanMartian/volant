//! volant-core: the parts of Volant that don't depend on the system it runs on.
//!
//! Everything here is written from scratch with zero dependencies, so it compiles
//! in a blink and stays tiny in the final binary:
//!
//! * [`omnibox`]: turns whatever you type into a URL or a search.
//! * [`history`]: an append-only visit log with frecency ranking (no SQLite).
//! * [`favicon`]: finds a sharp icon for a site (apple-touch-icon, sized icons, SVG).
//! * [`fuzzy`]: the matcher that ranks suggestions as you type.
//! * [`ublock`]: the content blocker, powered by uBlock Origin: its filter
//!   lists and syntax, compiled to WebKit content rules plus per-site
//!   scriptlets and cosmetic filters.
//! * [`scriptlets`]: uBlock Origin's own scriptlets, from its latest release, assembled per page.
//! * [`html`]: an HTML tokenizer and tree builder for reading pages, not running them.
//! * [`reader`]: Reader mode, which finds the article in a page and rewrites it as clean HTML.
//! * [`store`]: settings and session files in a plain line format.
//! * [`tabs`]: tab order, pinning, closed-tab memory and sleeping tabs.
//! * [`json`]: the JSON writer and parser the app needs.
//! * [`http`]: a small HTTP/1.1 client (redirects, chunked, gzip, limits) over any transport.
//! * [`deflate`], [`hash`], [`zip`]: DEFLATE both ways, gzip, SHA-256, CRC-32 and
//!   zip archives, for updates, downloads and packaging.
//! * [`jet`]: the 3D jet over the new tab page, and how it flies off when you search.
//! * [`water`]: how the drop behind what's chosen flows, and how menus pour.
//! * [`seal`]: how the private folder's files are encrypted, with the system's ciphers.
//! * [`imap`], [`mime`]: reading mail: the servers' protocol, and messages.
//! * [`notes`], [`shelf`]: notes with drawings, and what's in the vault.
//! * [`macho`]: universal (fat) Mach-O binaries, as `lipo -create` makes them.


pub mod bookmarks;
pub mod deflate;
pub mod favicon;
pub mod hash;
pub mod fuzzy;
pub mod history;
pub mod jet;
pub mod json;
pub mod imap;
pub mod macho;
pub mod mime;
pub mod notes;
pub mod html;
pub mod http;
pub mod omnibox;
pub mod reader;
pub mod scriptlets;
pub mod seal;
pub mod search;
pub mod shelf;
pub mod store;
pub mod strip;
pub mod tabs;
pub mod zip;
pub mod ublock;
pub mod water;

/// Seconds since the Unix epoch.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}
