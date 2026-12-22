//! volant-engine: Volant's own web engine, written from scratch in Rust and
//! built up chunk by chunk.
//!
//! The pipeline is the classic one:
//!
//! 1. **Parse** HTML into a DOM (volant-core's `html`) and CSS into rules ([`css`]).
//! 2. **Style**: match selectors, run the cascade, inherit ([`style`]).
//! 3. **Layout**: blocks and lines ([`layout`]), measuring text through [`fonts::Fonts`].
//! 4. **Paint**: a display list of rectangles and text that the app draws
//!    natively (or [`svg`] draws anywhere).
//!
//! 5. **Script** ([`script`]): the page's JavaScript, run by volant-js against
//!    a live DOM, with events, forms and the web platform's APIs.
//!
//! What it does today is listed in each module. Volant uses it for an opt-in
//! Reader and for Canard, which loads, runs and draws pages with nothing
//! but Volant; ordinary browsing stays on WebKit for now.

pub mod canvas;
mod color;
pub mod css;
pub mod cssmath;
pub mod fonts;
pub mod forms;
pub mod layout;
mod punct;
pub mod raster;
pub mod reader;
pub mod script;
pub mod select;
pub mod sfnt;
pub mod style;
pub mod svg;
pub mod vector;

pub use fonts::{ApproxFonts, Font, Fonts};
pub use layout::{After, Hit, Images, Item, Link, NoImages, Page};
pub use css::Env;
pub use style::{Color, Family};

/// The `<style>` sheets in a document, in order.
pub fn style_sheets(dom: &volant_core::html::Dom) -> Vec<String> {
    ordered_sheets(dom, &[])
}

/// Whether a node is a `<link>` to a style sheet that applies.
pub fn is_stylesheet_link(dom: &volant_core::html::Dom, n: u32) -> bool {
    dom.tag(n) == Some("link")
        && dom.attr(n, "rel").is_some_and(|r| r.split_ascii_whitespace().any(|w| w.eq_ignore_ascii_case("stylesheet")))
        && dom.attr(n, "disabled").is_none()
        && dom.attr(n, "href").is_some()
}

/// A document's style sheets in cascade order: its `<style>` sheets and, each in
/// its place, its linked ones, whose texts `linked` holds in the order of the
/// document's stylesheet links (any more go last). Only sheets in the document
/// count, and not one a script turned off (`style.disabled = true`).
pub fn ordered_sheets(dom: &volant_core::html::Dom, linked: &[String]) -> Vec<String> {
    ordered_sheets_in(dom, 0, linked)
}

/// [`ordered_sheets`] of the document (or other tree) whose root is `root`.
pub fn ordered_sheets_in(dom: &volant_core::html::Dom, root: u32, linked: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut k = 0;
    let mut stack: Vec<u32> = dom.children(root).iter().rev().copied().collect();
    while let Some(n) = stack.pop() {
        match dom.tag(n) {
            // (A shadow tree's sheets are its own.)
            Some("style" | "link") if dom.shadow.scope_of(n) != 0 => continue,
            Some("style") => {
                if dom.attr(n, "disabled").is_none() {
                    out.push(dom.text(n));
                }
                continue;
            }
            Some("link") if is_stylesheet_link(dom, n) => {
                if let Some(t) = linked.get(k).filter(|t| !t.is_empty()) {
                    out.push(t.clone());
                }
                k += 1;
            }
            Some("template") => continue,
            _ => {}
        }
        stack.extend(dom.children(n).iter().rev());
    }
    out.extend(linked.iter().skip(k).filter(|t| !t.is_empty()).cloned());
    out
}

/// Parses `html`, styles it with its own `<style>` sheets plus `extra_css`
/// (applied last, like a user stylesheet), and lays it out `width` px wide,
/// sizing images from `images` where they're known.
pub fn render(html: &str, extra_css: &str, width: f32, fonts: &dyn Fonts, images: &dyn Images) -> Page {
    render_in(html, &[extra_css.to_string()], css::Env { width, height: 768.0, dark: false }, fonts, images)
}

/// Like [`render`], with any number of extra style sheets (a page's linked
/// sheets, in order) and the viewport's `@media` facts (width, dark mode).
pub fn render_in(html: &str, sheets: &[String], env: css::Env, fonts: &dyn Fonts, images: &dyn Images) -> Page {
    let mut dom = volant_core::html::parse(html);
    forms::prepare(&mut dom);
    let mut all = style_sheets(&dom);
    all.extend(sheets.iter().filter(|s| !s.is_empty()).cloned());
    let styled = style::compute(&dom, &all, &env);
    layout::layout(&dom, &styled, env.width, env.height, fonts, images)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_a_document() {
        let html = "<!doctype html><html><head><title>t</title><style>h1 { color: #c00 }</style></head>\
                    <body><h1>Hello</h1><p>From <a href='https://volant.app/'>Volant</a>'s engine.</p></body></html>";
        let page = render(html, "body { font-family: Georgia, serif }", 600.0, &ApproxFonts, &NoImages);
        let svg = svg::to_svg(&page);
        assert!(svg.contains(r##"fill="#cc0000" style="white-space:pre">Hello</text>"##), "{svg}");
        assert!(svg.contains("Liberation Serif"));
        assert!(!svg.contains(">t</text>"), "the title isn't drawn");
        assert_eq!(page.links[0].href, "https://volant.app/");
        assert!(page.height > 60.0);
    }
}
